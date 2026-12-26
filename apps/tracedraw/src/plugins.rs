//! Plugins (#1802): scripts that add commands to Tools > Plugins. A
//! plugin is a JavaScript file that defines `TraceDrawPlugin` (see
//! `docs/behavior/plugins.md`), written against the same object model as
//! the Scripts panel. Plugins are installed from a file or from the
//! Scripts panel, kept in the preferences, and turned on or off, edited
//! or removed in the Plugin Manager.

use crate::ui::btn_icons::IconUi;
use crate::app::App;
use crate::i18n::{tr, trf};
use crate::scripting::{self, Plugin};

mod catalog;

/// What Tools > Plugins > New Plugin puts in the Scripts panel.
pub const TEMPLATE: &str = r#"// A plugin adds its commands to Tools > Plugins.
// Edit it, then click "Install as Plugin".
const TraceDrawPlugin = {
  name: 'My Plugin',
  description: 'What the plugin does.',
  version: '1.0',
  commands: [
    {
      name: 'Box with a lid',
      run() {
        // Lengths in millimetres, y upwards (see Help > Scripts).
        const box = ActiveLayer.CreateRectangle(40, 40, 80, 60);
        const lid = ActiveLayer.CreateRectangle(40, 100, 80, 20, 4);
        lid.Fill.ApplyUniformFill(Color.RGB(230, 120, 40));
        print('Made a box and its lid');
      },
    },
    {
      name: 'Count objects',
      run() {
        print('Objects on the page: ' + ActivePage.Shapes.Count);
      },
    },
  ],
};
"#;

/// The command key of a plugin's command, for its menu row and the
/// keyboard shortcuts of Options > Customization (#3519). Dots would end
/// the key's last part early (see `i18n::tr`).
pub fn command_key(plugin: &str, command: &str) -> String {
    format!(
        "menu.plugin_command.{}|{}",
        plugin.replace('.', " "),
        command.replace('.', " ")
    )
}

/// A plugin command's name and plugin, from its key.
pub fn command_name(key: &str) -> Option<(String, String)> {
    let rest = key.strip_prefix("menu.plugin_command.")?;
    let (plugin, command) = rest.split_once('|')?;
    Some((command.to_string(), plugin.to_string()))
}

/// Session-only state. Points stay in page millimeters; the painter
/// projects them again every frame so pan and zoom never move the anchors.
pub(crate) struct CanvasTool {
    plugin: String,
    index: usize,
    drawing: Option<u64>,
    page: tracedraw_core::PageId,
    pointer_label: String,
    points: Vec<tracedraw_core::Point>,
    markers: Vec<(tracedraw_core::Point, String)>,
}

const MAX_TOOL_CLICKS: usize = 64;

impl App {
    /// Install `src` as a plugin, replacing one of the same name (which
    /// keeps whether it was on). Says so on the status line.
    pub fn install_plugin(&mut self, src: &str) -> bool {
        self.install_plugin_source(src, None, None)
    }

    fn install_plugin_source(&mut self, src: &str, path: Option<std::path::PathBuf>, expected: Option<&str>) -> bool {
        match scripting::plugin_info(src) {
            Ok(mut p) => {
                if expected.is_some_and(|name| name != p.name) {
                    self.status = "Reload failed: the plugin name has changed".into();
                    return false;
                }
                p.source_path = path;
                let name = p.name.clone();
                self.stop_canvas_tool_for(&name);
                let plugins = &mut self.settings.plugins;
                match plugins.iter_mut().find(|q| q.name == p.name) {
                    Some(q) => {
                        p.enabled = q.enabled;
                        *q = p;
                    }
                    None => plugins.push(p),
                }
                self.settings.save();
                self.status = trf("status.plugin_installed", &[("name", &name)]);
                true
            }
            Err(e) => {
                self.status = trf("status.plugin_failed", &[("e", &e)]);
                false
            }
        }
    }

    /// Tools > Plugins > Install Plugin: a `.js` file chosen.
    pub fn install_plugin_file(&mut self) {
        crate::files::Dialog::new()
            .add_filter("JavaScript (*.js)", &["js"])
            .pick_file(self, |app, path| {
                match crate::files::read_to_string(&path) {
                    Ok(src) => {
                        app.install_plugin_source(&src, (!crate::files::WEB).then(|| path.to_path_buf()), None);
                    }
                    Err(e) => app.status = format!("{}: {e}", path.display()),
                }
            });
    }

    pub fn remove_plugin(&mut self, name: &str) {
        self.stop_canvas_tool_for(name);
        self.settings.plugins.retain(|p| p.name != name);
        self.settings.save();
    }

    pub fn set_plugin_enabled(&mut self, name: &str, on: bool) {
        if !on {
            self.stop_canvas_tool_for(name);
        }
        if let Some(p) = self.settings.plugins.iter_mut().find(|p| p.name == name) {
            p.enabled = on;
            self.settings.save();
        }
    }

    fn stop_canvas_tool_for(&mut self, name: &str) {
        if self.plugin_canvas_tool.as_ref().is_some_and(|tool| tool.plugin == name) {
            self.plugin_canvas_tool = None;
        }
    }

    pub(crate) fn activate_plugin_canvas_tool(&mut self, name: &str, index: usize) {
        let Some(tool) = self.settings.plugins.iter()
            .find(|p| p.enabled && p.name == name)
            .and_then(|p| p.canvas_tools.get(index))
            .cloned()
        else {
            return;
        };
        self.set_tool(crate::tools::Tool::Pick);
        self.finish_text();
        self.status = tool.name;
        self.plugin_canvas_tool = Some(CanvasTool {
            plugin: name.to_string(),
            index,
            drawing: self.docs.get(self.active_doc).map(|doc| doc.drawing),
            page: self.page,
            pointer_label: tool.pointer_label,
            points: Vec::new(),
            markers: Vec::new(),
        });
    }

    pub(crate) fn active_plugin_canvas_tool(&self) -> Option<&CanvasTool> {
        self.plugin_canvas_tool.as_ref().filter(|tool| {
            tool.drawing == self.docs.get(self.active_doc).map(|doc| doc.drawing)
                && tool.page == self.page
        })
    }

    pub(crate) fn plugin_canvas_click(&mut self, point: tracedraw_core::Point) {
        let Some(tool) = self.plugin_canvas_tool.as_mut() else { return };
        if tool.points.len() >= MAX_TOOL_CLICKS || !point.x.is_finite() || !point.y.is_finite() {
            return;
        }
        let Some(plugin) = self.settings.plugins.iter().find(|p| p.enabled && p.name == tool.plugin)
        else {
            return;
        };
        let trace = log::log_enabled!(target: "tracedraw::plugin_input", log::Level::Debug);
        if trace {
            let line = format!("{} {}: dispatch click {} to tool {} on page {:?}", plugin.name, plugin.version, tool.points.len() + 1, tool.index, tool.page);
            log::debug!(target: "tracedraw::plugin_input", "{line}");
            self.scripts_output.push(line);
        }
        match scripting::plugin_canvas_click(plugin, tool.index, point, &tool.points) {
            Ok(mark) => {
                if trace {
                    let line = format!("{}: click accepted, marker={}", plugin.name, mark.is_some());
                    log::debug!(target: "tracedraw::plugin_input", "{line}");
                    self.scripts_output.push(line);
                }
                tool.points.push(point);
                if let Some(mark) = mark {
                    tool.markers.push((point, mark));
                }
            }
            Err(e) => {
                self.status = trf("status.plugin_error", &[("name", &plugin.name), ("e", &e)]);
                if trace { log::debug!(target: "tracedraw::plugin_input", "{}", self.status); self.scripts_output.push(self.status.clone()); }
                self.plugin_canvas_tool = None;
            }
        }
    }

    /// A plugin's source in the Scripts panel, to change and install
    /// again (New Plugin: the template).
    pub fn edit_plugin(&mut self, src: &str) {
        self.macros.scripts_vba = false;
        self.script_source = src.to_string();
        self.show_dockers = true;
        self.docker_tab = crate::app::DockerTab::Scripts;
    }

    /// Run a command of an installed plugin: one undo step; what it
    /// prints goes to the Scripts panel's output.
    pub fn run_plugin_command(&mut self, name: &str, index: usize) {
        self.run_plugin_action(name, index, None);
    }

    pub(crate) fn run_plugin_layer_command(
        &mut self,
        name: &str,
        index: usize,
        layer: tracedraw_core::LayerId,
    ) {
        if self.doc().layer(layer).is_ok() {
            self.run_plugin_action(name, index, Some(layer));
        }
    }

    fn run_plugin_action(
        &mut self,
        name: &str,
        index: usize,
        layer: Option<tracedraw_core::LayerId>,
    ) {
        let Some(plugin) = self
            .settings
            .plugins
            .iter()
            .find(|p| p.enabled && p.name == name)
            .cloned()
        else {
            return;
        };
        let labels = if layer.is_some() { &plugin.layer_commands } else { &plugin.commands };
        let Some(label) = labels.get(index) else { return };
        let call = layer.map_or_else(scripting::plugin_call, scripting::plugin_layer_call);
        self.finish_text();
        // A plugin that asks the user for a value runs on a thread of its
        // own, which waits for the input box (#4139).
        if !crate::files::WEB && scripting::vba_run::asks_user(&plugin.source) {
            if self.macros.run.is_some() {
                self.status = tr("macros.already_running");
                return;
            }
            match scripting::vba_run::start_script(
                self,
                &plugin.source,
                Some(call.clone()),
                Some(index.to_string()),
                "Scripts".into(),
            ) {
                Ok(run) => {
                    self.macros.run = Some(run);
                    self.macros.applied = None;
                }
                Err(e) => self.scripts_output.push(format!("Error: {e}")),
            }
            return;
        }
        let result = if layer.is_some() {
            scripting::run_plugin_action(self, &plugin, index, &call)
        } else {
            scripting::run_plugin(self, &plugin, index)
        };
        match result {
            Ok(out) => {
                self.scripts_output.extend(out);
                if self.status.is_empty() {
                    self.status = trf(
                        "status.plugin_done",
                        &[(
                            "name",
                            label.as_str(),
                        )],
                    );
                }
            }
            Err(e) => {
                self.scripts_output.push(format!("Error: {e}"));
                self.status = trf("status.plugin_error", &[("name", &plugin.name), ("e", &e)]);
            }
        }
    }
}

/// Disabled plugins are absent from the layer submenu and cannot run.
fn with_layer_commands(plugins: &[Plugin]) -> impl Iterator<Item = &Plugin> {
    plugins.iter().filter(|p| p.enabled && !p.layer_commands.is_empty())
}

/// Layer context menu: use the same menu rows as Tools > Plugins.
pub(crate) fn layer_menu_items(app: &App, ui: &mut egui::Ui) -> Option<(String, usize)> {
    if with_layer_commands(&app.settings.plugins).next().is_none() {
        return None;
    }
    let mut action = None;
    crate::ui::menus::sub_dynamic(
        ui,
        "menu.tools.plugins",
        true,
        |ui| {
            for p in with_layer_commands(&app.settings.plugins) {
                for (index, name) in p.layer_commands.iter().enumerate() {
                    let label = format!("{}: {name}", p.name);
                    let key = format!("plugin.layer.{}.{index}", p.name);
                    if crate::ui::menus::item_text(ui, &label, "", true, None, &key) {
                        action = Some((p.name.clone(), index));
                    }
                }
            }
        },
    );
    action
}

/// Paint outside the document renderer: the marks are never exported or saved.
pub(crate) fn draw_canvas_tool(app: &App, painter: &egui::Painter, response: &egui::Response) {
    let Some(tool) = app.active_plugin_canvas_tool() else { return };
    let painter = painter.with_clip_rect(response.rect);
    let color = crate::theme::Tokens::SELECTION;
    let font = egui::FontId::proportional(12.0);
    for (point, label) in &tool.markers {
        let at = app.view.to_screen(*point);
        if response.rect.contains(at) {
            painter.circle_stroke(at, 5.0, egui::Stroke::new(1.5, color));
            painter.text(at + egui::vec2(8.0, -8.0), egui::Align2::LEFT_BOTTOM,
                label, font.clone(), color);
        }
    }
    if !tool.pointer_label.is_empty() {
        if let Some(at) = response.hover_pos().filter(|p| response.rect.contains(*p)) {
            let point = app.view.to_page(at);
            let label = tool.pointer_label
                .replace("{x}", &format!("{:.2}", point.x))
                .replace("{y}", &format!("{:.2}", point.y));
            let ink = crate::theme::Tokens::text();
            let galley = painter.layout_no_wrap(label, font, ink);
            let size = galley.size() + egui::vec2(8.0, 6.0);
            let pos = (at + egui::vec2(13.0, 16.0)).min(response.rect.max - size).max(response.rect.min);
            painter.rect_filled(egui::Rect::from_min_size(pos, size), 3.0, response.ctx.global_style().visuals.panel_fill);
            painter.galley(pos + egui::vec2(4.0, 3.0), galley, ink);
        }
    }
}

/// Tools > Plugins: each plugin that is on (its command, or a submenu of
/// its commands), then the Plugin Manager, New Plugin and Install Plugin.
pub fn menu_items(app: &mut App, ui: &mut egui::Ui) {
    use crate::ui::menus::{item, item_text, sep, sub};
    let plugins: Vec<Plugin> = app
        .settings
        .plugins
        .iter()
        .filter(|p| p.enabled && !p.commands.is_empty())
        .cloned()
        .collect();
    for p in &plugins {
        if let [only] = p.commands.as_slice() {
            if item_text(ui, only, "", true, None, &command_key(&p.name, only)) {
                app.run_plugin_command(&p.name, 0);
            }
        } else if !p.commands.is_empty() {
            // Shown as its name: the part of the key after the last dot.
            let key = format!("menu.plugin.{}", p.name.replace('.', "\u{b7}"));
            sub(ui, &key, |ui| {
                for (i, c) in p.commands.iter().enumerate() {
                    if item_text(ui, c, "", true, None, &command_key(&p.name, c)) {
                        app.run_plugin_command(&p.name, i);
                    }
                }
            });
        }
    }
    for p in &plugins {
        for (index, tool) in p.canvas_tools.iter().enumerate() {
            let key = format!("plugin.canvas.{}.{index}", p.name);
            if item_text(ui, &tool.name, "", true, None, &key) {
                app.activate_plugin_canvas_tool(&p.name, index);
            }
        }
    }
    if !plugins.is_empty() {
        sep(ui);
    }
    if item(ui, "menu.tools.plugin_manager", "", true) {
        app.dialog = crate::ui::dialogs::Dialog::Plugins;
    }
    if item(ui, "menu.tools.plugin_new", "", true) {
        app.edit_plugin(TEMPLATE);
    }
    if item(ui, "menu.tools.plugin_install", "", true) {
        app.install_plugin_file();
    }
}

/// The Plugin Manager: every installed plugin with its description and
/// commands, a switch to turn it on or off, Edit and Remove; Install
/// Plugin and New Plugin below.
pub fn manager(app: &mut App, ctx: &egui::Context, close: &mut bool) {
    use crate::ui::tips::RichTip as _;
    let mut toggle: Option<(String, bool)> = None;
    let mut reload = None;
    let mut edit: Option<String> = None;
    let mut remove: Option<String> = None;
    let mut install = false;
    let mut new = false;
    crate::ui::dialogs::window(ctx, tr("dialog.plugins")).show(ctx, |ui| {
        ui.set_width((ctx.content_rect().width() - 72.0).clamp(242.0, 440.0));
        if catalog::show(ui) {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(tr("dialog.close"))
                        .rich_tip(crate::ui::tips::keyed("dialog.close"))
                        .clicked()
                    {
                        *close = true;
                    }
                });
            });
            return;
        }
        ui.label(
            egui::RichText::new(tr("dialog.plugins_hint")).color(crate::theme::Tokens::text_dim()),
        );
        ui.add_space(6.0);
        if app.settings.plugins.is_empty() {
            ui.label(tr("dialog.plugins_none"));
        }
        egui::ScrollArea::vertical()
            .max_height(320.0)
            .show(ui, |ui| {
                for p in &app.settings.plugins {
                    ui.group(|ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let mut on = p.enabled;
                            let title = if p.version.is_empty() {
                                p.name.clone()
                            } else {
                                format!("{} {}", p.name, p.version)
                            };
                            if ui
                                .checkbox(&mut on, egui::RichText::new(title).strong())
                                .rich_tip(crate::ui::tips::keyed("dialog.plugins_on"))
                                .changed()
                            {
                                toggle = Some((p.name.clone(), on));
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .small_button(tr("docker.remove"))
                                        .rich_tip(crate::ui::tips::keyed("dialog.plugins_remove"))
                                        .clicked()
                                    {
                                        remove = Some(p.name.clone());
                                    }
                                    if let Some(path) = &p.source_path {
                                        if ui.small_button("Reload from file").clicked() {
                                            reload = Some((p.name.clone(), path.clone()));
                                        }
                                    }
                                    if ui
                                        .small_button(tr("docker.edit"))
                                        .rich_tip(crate::ui::tips::keyed("dialog.plugins_edit"))
                                        .clicked()
                                    {
                                        edit = Some(p.source.clone());
                                    }
                                },
                            );
                        });
                        if !p.description.is_empty() {
                            ui.label(&p.description);
                        }
                        ui.label(
                            egui::RichText::new(trf(
                                "dialog.plugins_commands",
                                &[("list", &p.commands.iter().chain(&p.layer_commands).cloned().collect::<Vec<_>>().join(", "))],
                            ))
                            .color(crate::theme::Tokens::text_dim()),
                        );
                    });
                }
            });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            install = ui
                .ibutton("menu.tools.plugin_install")
                .rich_tip(crate::ui::tips::keyed("menu.tools.plugin_install"))
                .clicked();
            new = ui
                .ibutton("menu.tools.plugin_new")
                .rich_tip(crate::ui::tips::keyed("menu.tools.plugin_new"))
                .clicked();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(tr("dialog.close"))
                    .rich_tip(crate::ui::tips::keyed("dialog.close"))
                    .clicked()
                {
                    *close = true;
                }
            });
        });
    });
    if let Some((name, on)) = toggle {
        app.set_plugin_enabled(&name, on);
    }
    if let Some(name) = remove {
        app.remove_plugin(&name);
    }
    if let Some((name, path)) = reload {
        match crate::files::read_to_string(&path) {
            Ok(src) => { app.install_plugin_source(&src, Some(path), Some(&name)); }
            Err(err) => app.status = format!("{}: {err}", path.display()),
        }
    }
    if let Some(src) = edit {
        app.edit_plugin(&src);
        *close = true;
    }
    if new {
        app.edit_plugin(TEMPLATE);
        *close = true;
    }
    if install {
        app.install_plugin_file();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shapes(app: &App) -> usize {
        app.doc().pages[0]
            .layers
            .iter()
            .map(|l| l.shapes.len())
            .sum()
    }

    #[test]
    fn offline_examples_install_from_their_declared_entries() {
        use crate::assistant::plugin_manifest::PluginManifest;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins");
        let mut app = App::headless();
        for name in ["grid-layout", "qr-place", "batch-export"] {
            let dir = root.join(name);
            let json = std::fs::read_to_string(dir.join("manifest.json")).unwrap();
            let manifest = PluginManifest::parse(&json).unwrap();
            assert_eq!(manifest.name, name);
            let src = std::fs::read_to_string(dir.join(manifest.entry)).unwrap();
            assert!(app.install_plugin(&src), "{}", app.status);
            let installed = |app: &App| {
                app.settings.plugins.iter().any(|p| p.name == name && p.enabled)
            };
            assert!(installed(&app));
            app.set_plugin_enabled(name, false);
            assert!(!installed(&app));
            app.set_plugin_enabled(name, true);
            assert!(installed(&app));
        }
    }

    #[test]
    fn the_template_installs_and_its_commands_run_as_one_step() {
        let mut app = App::headless();
        assert!(app.install_plugin(TEMPLATE), "{}", app.status);
        let p = &app.settings.plugins[0];
        assert_eq!(p.name, "My Plugin");
        assert_eq!(p.version, "1.0");
        assert_eq!(p.commands, ["Box with a lid", "Count objects"]);
        assert!(p.enabled);
        app.run_plugin_command("My Plugin", 0);
        assert_eq!(shapes(&app), 2, "{}", app.status);
        assert!(app.scripts_output.iter().any(|l| l.contains("box")));
        app.run_plugin_command("My Plugin", 1);
        assert!(app
            .scripts_output
            .iter()
            .any(|l| l.contains("Objects on the page: 2")));
        // The box and its lid came in one undo step.
        app.undo();
        assert_eq!(shapes(&app), 0);
    }

    #[test]
    fn a_plugin_of_one_run_is_one_command_and_reinstalling_keeps_it_off() {
        let mut app = App::headless();
        let src = "const TraceDrawPlugin = { name: 'Dot', run() { ActiveLayer.CreateEllipse(10, 10, 5, 5); } };";
        assert!(app.install_plugin(src));
        assert_eq!(app.settings.plugins[0].commands, ["Dot"]);
        app.set_plugin_enabled("Dot", false);
        assert!(app.install_plugin(src));
        assert_eq!(app.settings.plugins.len(), 1);
        assert!(!app.settings.plugins[0].enabled);
        app.remove_plugin("Dot");
        assert!(app.settings.plugins.is_empty());
    }

    #[test]
    fn a_layer_only_plugin_acts_on_the_clicked_layer_without_activating_it() {
        let mut app = App::headless();
        let _ = scripting::run(&mut app, "ActivePage.CreateLayer('Clicked');").unwrap();
        let _ = scripting::run(&mut app, "ActivePage.CreateLayer('Other').Activate();").unwrap();
        let layer = app.doc().pages[0].layers.iter().find(|l| l.name == "Clicked").unwrap().id;
        let src = r#"const TraceDrawPlugin = {
            name: 'Layer action',
            layerCommands: [{ name: 'Mark', run(layer) {
                print(ActiveLayer.Name);
                layer.CreateRectangle(0, 0, 10, 10);
            } }]
        };"#;
        assert!(app.install_plugin(src));
        assert!(app.settings.plugins.last().unwrap().commands.is_empty());
        assert_eq!(with_layer_commands(&app.settings.plugins).count(), 1);
        app.run_plugin_layer_command("Layer action", 0, layer);
        assert_eq!(app.doc().layer(layer).unwrap().shapes.len(), 1);
        assert_eq!(app.scripts_output.last().map(String::as_str), Some("Other"));
        app.undo();
        assert!(app.doc().layer(layer).unwrap().shapes.is_empty());
        app.set_plugin_enabled("Layer action", false);
        assert_eq!(with_layer_commands(&app.settings.plugins).count(), 0);
        app.run_plugin_layer_command("Layer action", 0, layer);
        assert!(app.doc().layer(layer).unwrap().shapes.is_empty());
    }

    #[test]
    fn canvas_tool_clicks_keep_page_coordinates_and_do_not_edit_the_document() {
        let mut app = App::headless();
        let src = r#"const TraceDrawPlugin = {
            name: 'Points',
            canvasTools: [{ name: 'Pick points', pointerLabel: '{x}, {y}',
                onClick(event) {
                    ActiveLayer.CreateRectangle(0, 0, 2, 2);
                    return String(event.points.length + 1) + ': ' + event.x;
                }
            }]
        };"#;
        assert!(app.install_plugin(src));
        app.activate_plugin_canvas_tool("Points", 0);
        let point = tracedraw_core::Point::new(16.0, 24.0);
        for zoom in [2.0, 8.0] {
            app.view.zoom = zoom;
            let at = app.view.to_screen(point);
            app.plugin_canvas_click(app.view.to_page(at));
        }
        let tool = app.active_plugin_canvas_tool().unwrap();
        assert_eq!(tool.points, [point, point]);
        assert_eq!(tool.markers[0].1, "1: 16");
        assert_eq!(tool.markers[1].1, "2: 16");
        assert_eq!(shapes(&app), 0);
        app.set_tool(crate::tools::Tool::Pick);
        assert!(app.active_plugin_canvas_tool().is_none());
        app.activate_plugin_canvas_tool("Points", 0);
        app.set_plugin_enabled("Points", false);
        assert!(app.active_plugin_canvas_tool().is_none());
    }

    #[test]
    fn a_canvas_click_reaches_the_plugin_once_and_escape_releases_it() {
        let mut app = App::headless();
        assert!(app.install_plugin("const TraceDrawPlugin = { name: 'Tap', canvasTools: [{ name: 'Tap', onClick() { return 'picked'; } }] };"));
        app.activate_plugin_canvas_tool("Tap", 0);
        let ctx = egui::Context::default();
        let pos = egui::pos2(42.0, 45.0);
        let frame = |app: &mut App, events| {
            let input = egui::RawInput { events, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                app.keyboard(&ctx);
                let response = ui.allocate_rect(ui.max_rect(), egui::Sense::click_and_drag());
                app.canvas_input(&response, egui::Modifiers::NONE);
            });
            output.textures_delta.clear();
        };
        let click = |app: &mut App| {
            for pressed in [true, false] {
                frame(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                    pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
                }]);
            }
        };
        frame(&mut app, vec![]);
        click(&mut app);
        assert_eq!(app.active_plugin_canvas_tool().unwrap().markers.len(), 1);
        frame(&mut app, vec![egui::Event::Key {
            key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE,
        }]);
        click(&mut app);
        assert!(app.active_plugin_canvas_tool().is_none());
    }

    #[test]
    fn scripts_that_are_not_plugins_are_refused() {
        for src in [
            "const x = 1;",
            "const TraceDrawPlugin = { run() {} };",
            "const TraceDrawPlugin = { name: 'Empty', commands: [{ name: 'x' }] };",
            "const TraceDrawPlugin = { name: 'Broken', run() {} ",
        ] {
            assert!(scripting::plugin_info(src).is_err(), "{src}");
        }
        // Installing checks the plugin without changing the drawing.
        let mut app = App::headless();
        let src = "ActiveLayer.CreateRectangle(0, 0, 10, 10);\nconst TraceDrawPlugin = { name: 'Side', run() {} };";
        assert!(app.install_plugin(src));
        assert_eq!(shapes(&app), 0);
    }

    #[test]
    fn an_error_keeps_what_ran_before_it_and_says_so() {
        let mut app = App::headless();
        let src = "const TraceDrawPlugin = { name: 'Oops', run() { ActiveLayer.CreateRectangle(0, 0, 10, 10); throw new Error('stop here'); } };";
        assert!(app.install_plugin(src));
        app.run_plugin_command("Oops", 0);
        assert_eq!(shapes(&app), 1);
        assert!(app.status.contains("stop here"), "{}", app.status);
    }
}
