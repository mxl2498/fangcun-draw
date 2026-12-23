//! `tracedraw --mcp`: a Model Context Protocol server on stdin/stdout.
//!
//! The editor runs headless and answers JSON-RPC 2.0 messages (one per
//! line) with the MCP methods `initialize`, `ping`, `tools/list` and
//! `tools/call`. The tools open and save files in every format the
//! editor knows, export pages, run automation scripts (the same
//! JavaScript object model as Tools > Scripts), describe the document
//! and undo or redo. An agent connected to this server edits documents
//! the way a user does: every change is a command with undo.

use crate::app::App;
use crate::describe::document as describe;
use serde_json::{json, Value};
use std::io::{BufRead, Write};

const PROTOCOL_VERSION: &str = "2024-11-05";

/// Run the server until stdin closes.
pub fn serve() {
    let mut app = App::headless();
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some(reply) = handle_line(&mut app, line) else {
            continue;
        };
        let mut out = stdout.lock();
        if writeln!(out, "{reply}").and_then(|_| out.flush()).is_err() {
            break;
        }
    }
}

/// One request line to one response line (`None` for notifications).
pub fn handle_line(app: &mut App, line: &str) -> Option<String> {
    let msg: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => {
            return Some(
                json!({"jsonrpc": "2.0", "id": Value::Null,
                       "error": {"code": -32700, "message": format!("parse error: {e}")}})
                .to_string(),
            )
        }
    };
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    // Notifications carry no id and get no reply.
    let id = id?;
    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "tracedraw", "version": env!("CARGO_PKG_VERSION")},
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tool_list()})),
        "tools/call" => {
            let name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            match call_tool(app, name, &args) {
                Ok(text) => {
                    Ok(json!({"content": [{"type": "text", "text": text}], "isError": false}))
                }
                Err(e) => Ok(json!({"content": [{"type": "text", "text": e}], "isError": true})),
            }
        }
        other => Err((-32601, format!("method not found: {other}"))),
    };
    Some(match result {
        Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}).to_string(),
        Err((code, message)) => {
            json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
                .to_string()
        }
    })
}

fn tool(name: &str, description: &str, props: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {"type": "object", "properties": props, "required": required},
    })
}

pub fn tool_list() -> Vec<Value> {
    vec![
        tool(
            "open",
            "Open a file as the current document: .cdr, .tdraw, .svg, .svgz, .pdf, .ai, .eps, .ps, .dxf, .psd, .psb, .emf, .wmf, .plt, .txt, .rtf, .docx, or an image.",
            json!({"path": {"type": "string"}}),
            &["path"],
        ),
        tool(
            "new_document",
            "Start a new document with a page of the given size in millimetres (default A4).",
            json!({"width_mm": {"type": "number"}, "height_mm": {"type": "number"}, "title": {"type": "string"}}),
            &[],
        ),
        tool(
            "save",
            "Save the document to a path: .tdraw (native) or .cdr. For .cdr, version picks the file version (7 to 27; default: the version of the .cdr file the document came from, else the one set in the options).",
            json!({"path": {"type": "string"}, "version": {"type": "integer"}}),
            &["path"],
        ),
        tool(
            "export",
            "Export to a path; the extension picks the format: svg, pdf, eps, ps, prn, dxf, emf, wmf, plt, psd, html, png. dpi applies to png and psd (default 96). page_index picks the page. With selection true, exports only the selected objects, on a page the size of what they cover, as File > Export does.",
            json!({"path": {"type": "string"}, "page_index": {"type": "integer"}, "dpi": {"type": "number"}, "selection": {"type": "boolean"}}),
            &["path"],
        ),
        tool(
            "run_script",
            "Run a JavaScript automation script against the document (Application.ActiveDocument, ActivePage, ActiveLayer, Shapes, CreateRectangle, CreateEllipse, CreateArtisticText, CreateCurve, Fill, Outline, Move, Rotate, ...). Returns what the script printed. The script's changes are one undo step.",
            json!({"source": {"type": "string"}}),
            &["source"],
        ),
        tool(
            "document_info",
            "Describe the document: title, pages, layers and every object with its id, type, name, bounds in millimetres, fill and outline.",
            json!({}),
            &[],
        ),
        tool("undo", "Undo the last change.", json!({}), &[]),
        tool("redo", "Redo the last undone change.", json!({}), &[]),
        tool(
            "dock_window",
            "Windows, the open window only: show a top-level window of another program (hwnd, its handle as a number) docked as a panel named title. It replaces the one docked before. When the panel closes, or TraceDraw does, the window is handed back hidden and sent WM_CLOSE.",
            json!({"hwnd": {"type": "integer"}, "title": {"type": "string"}}),
            &["hwnd", "title"],
        ),
        tool("undock_window", "Close the docked external panel.", json!({}), &[]),
    ]
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("missing argument: {key}"))
}

/// Wait for a drawing read in the background (every .cdr and .cmx, and
/// large files of other kinds) to come in: the window picks it up on its
/// next frame, but a tool call answers at once, so without this it
/// described the empty document it replaced (#6850).
fn finish_opening(app: &mut App) {
    while app.poll_opening() {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

pub fn call_tool(app: &mut App, name: &str, args: &Value) -> Result<String, String> {
    match name {
        "open" => {
            let path = std::path::PathBuf::from(str_arg(args, "path")?);
            if !path.exists() {
                return Err(format!("no such file: {}", path.display()));
            }
            app.open_for_mcp(path)?;
            finish_opening(app);
            Ok(describe(app).to_string())
        }
        "new_document" => {
            let w = args
                .get("width_mm")
                .and_then(|v| v.as_f64())
                .unwrap_or(210.0);
            let h = args
                .get("height_mm")
                .and_then(|v| v.as_f64())
                .unwrap_or(297.0);
            if !(w > 0.0 && h > 0.0 && w < 10_000.0 && h < 10_000.0) {
                return Err("page size out of range".into());
            }
            let title = args
                .get("title")
                .and_then(|v| v.as_str())
                .map(String::from)
                .unwrap_or_else(|| app.next_untitled_name());
            let doc = App::localized_document(title, tracedraw_core::geometry::Size::new(w, h));
            app.open_document(doc, None);
            Ok(describe(app).to_string())
        }
        "save" => {
            let path = std::path::PathBuf::from(str_arg(args, "path")?);
            let is_cdr = crate::app::is_cdr_path(&path);
            let version = match args.get("version") {
                None | Some(Value::Null) => app.cdr_save_version(),
                Some(v) => v
                    .as_u64()
                    .and_then(|v| u16::try_from(v).ok())
                    .filter(|v| tracedraw_cdr::write::checked_versions().contains(v))
                    .ok_or_else(|| {
                        format!(
                            "version must be {} to {}",
                            tracedraw_cdr::write::CHECKED_SINCE,
                            tracedraw_cdr::write::CHECKED_UNTIL
                        )
                    })?,
            };
            let r = if is_cdr {
                let output = tracedraw_cdr::write::document_to_cdr_with_report(
                    app.engine.document(),
                    version,
                    &crate::app::cdr_previews(app.engine.document()),
                );
                if output.text_replaced {
                    return Err(crate::i18n::tr("dialog.cdr_text_loss"));
                }
                std::fs::write(&path, output.bytes).map_err(|e| e.to_string())
            } else {
                tracedraw_io::save_native(
                    &tracedraw_text::fonts().with_carried_fonts(app.engine.document()),
                    &path,
                )
                .map_err(|e| e.to_string())
            };
            r?;
            app.engine.mark_saved();
            app.file = Some(path.clone());
            if is_cdr {
                app.cdr_version = Some(version);
                app.cdr_unsaved_version = None;
                return Ok(format!("saved {} (version {version})", path.display()));
            }
            Ok(format!("saved {}", path.display()))
        }
        "export" => {
            let path = std::path::PathBuf::from(str_arg(args, "path")?);
            let page_index = args.get("page_index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let dpi = args.get("dpi").and_then(|v| v.as_f64()).unwrap_or(96.0);
            let selection = args
                .get("selection")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if selection {
                if app.selection.is_empty() {
                    return Err("selection is empty: nothing to export".to_string());
                }
                let (doc, _) = crate::export::selection_document(app);
                export_document_to(&doc, &path, 0, dpi)?;
            } else {
                export_to(app, &path, page_index, dpi)?;
            }
            Ok(format!("exported {}", path.display()))
        }
        "run_script" => {
            let src = str_arg(args, "source")?;
            let out = crate::scripting::run(app, src)?;
            Ok(if out.is_empty() {
                "ok".to_string()
            } else {
                out.join("\n")
            })
        }
        "document_info" => Ok(describe(app).to_string()),
        "undo" => {
            app.undo();
            Ok(describe(app).to_string())
        }
        "redo" => {
            app.redo();
            Ok(describe(app).to_string())
        }
        "dock_window" => {
            let hwnd = args
                .get("hwnd")
                .and_then(|v| v.as_i64())
                .ok_or("missing argument: hwnd")?;
            crate::external_panel::dock(app, hwnd, str_arg(args, "title")?)
        }
        "undock_window" => Ok(crate::external_panel::undock(app)),
        other => Err(format!("unknown tool: {other}")),
    }
}

fn export_to(app: &App, path: &std::path::Path, page_index: usize, dpi: f64) -> Result<(), String> {
    export_document_to(app.engine.document(), path, page_index, dpi)
}

/// Write `doc` to `path`; the extension picks the format. The document is
/// whatever is to be written: the drawing, or the selection as its own
/// document (`export::selection_document`).
fn export_document_to(
    doc: &tracedraw_core::Document,
    path: &std::path::Path,
    page_index: usize,
    dpi: f64,
) -> Result<(), String> {
    let output = tracedraw_io::for_output(doc);
    let doc = output.as_ref();
    if page_index >= doc.pages.len() {
        return Err(format!("page_index {page_index} out of range"));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let e = |r: tracedraw_io::Result<()>| r.map_err(|e| e.to_string());
    match ext.as_str() {
        "svg" => e(tracedraw_io::save_svg(doc, page_index, path)),
        "pdf" => e(tracedraw_io::save_pdf(doc, path)),
        "eps" => std::fs::write(path, tracedraw_io::eps::page_to_eps(doc, page_index))
            .map_err(|e| e.to_string()),
        "ps" | "prn" => {
            std::fs::write(path, tracedraw_io::eps::document_to_ps(doc)).map_err(|e| e.to_string())
        }
        "dxf" => e(tracedraw_io::save_dxf(doc, page_index, path)),
        "emf" => e(tracedraw_io::save_emf(doc, page_index, path)),
        "wmf" => e(tracedraw_io::save_wmf(doc, page_index, path)),
        "plt" => e(tracedraw_io::save_plt(doc, page_index, path)),
        "psd" => e(tracedraw_io::save_psd(
            doc,
            page_index,
            dpi.clamp(1.0, 2400.0),
            path,
        )),
        "html" => std::fs::write(path, tracedraw_io::html::document_to_html(doc))
            .map_err(|e| e.to_string()),
        "png" => {
            let page = doc.pages[page_index].id;
            let pm = tracedraw_render::render_page_image(doc, page, dpi.clamp(1.0, 2400.0))
                .ok_or("render failed")?;
            pm.save_png(path).map_err(|e| e.to_string())
        }
        other => Err(format!("unsupported export format: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(app: &mut App, id: u64, method: &str, params: Value) -> Value {
        let line =
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string();
        let reply = handle_line(app, &line).expect("reply");
        serde_json::from_str(&reply).expect("json")
    }

    /// The `export` tool's description names every format `export_to`
    /// writes: an agent reads the description to choose the extension, so
    /// a format the server takes and the description leaves out is one no
    /// agent will ask for. The comparison is of whole words, so `ps`
    /// does not pass on `psd`.
    #[test]
    fn the_export_description_names_every_format_it_writes() {
        let formats = [
            "svg", "pdf", "eps", "ps", "prn", "dxf", "emf", "wmf", "plt", "psd", "html", "png",
        ];
        let tools = tool_list();
        let export = tools
            .iter()
            .find(|t| t["name"] == "export")
            .expect("the export tool");
        let description = export["description"].as_str().unwrap_or("");
        let named: Vec<&str> = description
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        for f in formats {
            assert!(
                named.contains(&f),
                "{f} is written by export_to but not named in: {description}"
            );
        }
    }

    /// #6850: a drawing read in the background (every .cdr outside the
    /// tests) is waited for, so `open` describes it and not the empty
    /// document it replaces.
    #[test]
    fn open_waits_for_a_drawing_read_in_the_background() {
        let dir = std::env::temp_dir().join(format!("td-mcp-open-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("read later.tdraw");
        let doc = tracedraw_core::Document::new(
            "read later",
            tracedraw_core::geometry::Size::new(123.0, 45.0),
        );
        let mut out = Vec::new();
        doc.write_tdraw_version(&mut out, 2).expect("write");
        std::fs::write(&path, &out).expect("write");
        let mut app = App::headless();
        app.opening = Some(crate::opening::Opening::start(
            path.clone(),
            String::new(),
            out.len() as u64,
        ));
        finish_opening(&mut app);
        assert!(app.opening.is_none());
        let d: Value = serde_json::from_str(&describe(&app).to_string()).expect("json");
        assert_eq!(d["pages"][0]["size_mm"]["width"], 123.0, "{d}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn initialize_list_and_call_tools() {
        let mut app = App::headless();
        let init = call(&mut app, 1, "initialize", json!({}));
        assert_eq!(init["result"]["protocolVersion"], PROTOCOL_VERSION);
        assert_eq!(init["result"]["serverInfo"]["name"], "tracedraw");
        // A notification gets no reply.
        assert!(handle_line(
            &mut app,
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string()
        )
        .is_none());
        let list = call(&mut app, 2, "tools/list", json!({}));
        let names: Vec<&str> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"run_script") && names.contains(&"export"));
        // New document, draw through a script, inspect, undo.
        let nd = call(
            &mut app,
            3,
            "tools/call",
            json!({"name": "new_document", "arguments": {"width_mm": 100, "height_mm": 50}}),
        );
        assert_eq!(nd["result"]["isError"], false);
        let run = call(
            &mut app,
            4,
            "tools/call",
            json!({"name": "run_script", "arguments": {"source":
                "var s = ActiveLayer.CreateRectangle(10, 10, 40, 30); s.Fill.ApplyUniformFill(Color.RGB(255, 0, 0)); print(ActivePage.Shapes.Count);"}}),
        );
        assert_eq!(run["result"]["isError"], false, "{run}");
        assert_eq!(run["result"]["content"][0]["text"], "1");
        let info = call(
            &mut app,
            5,
            "tools/call",
            json!({"name": "document_info", "arguments": {}}),
        );
        let text = info["result"]["content"][0]["text"].as_str().unwrap();
        let d: Value = serde_json::from_str(text).unwrap();
        assert_eq!(d["pages"][0]["size_mm"]["width"], 100.0);
        let objs = &d["pages"][0]["layers"][0]["objects"];
        assert_eq!(objs.as_array().unwrap().len(), 1);
        assert_eq!(objs[0]["type"], "rectangle");
        assert_eq!(objs[0]["fill"]["solid"], "R:255 G:0 B:0");
        let undo = call(
            &mut app,
            6,
            "tools/call",
            json!({"name": "undo", "arguments": {}}),
        );
        let d: Value =
            serde_json::from_str(undo["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(
            d["pages"][0]["layers"][0]["objects"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
        // Unknown tool and unknown method.
        let bad = call(
            &mut app,
            7,
            "tools/call",
            json!({"name": "nope", "arguments": {}}),
        );
        assert_eq!(bad["result"]["isError"], true);
        let nm = call(&mut app, 8, "resources/list", json!({}));
        assert_eq!(nm["error"]["code"], -32601);
    }

    /// `export` with `selection` writes only the selected objects, on a
    /// page the size of what they cover; the drawing itself is untouched.
    #[test]
    fn export_with_selection_writes_only_the_selection() {
        let mut app = App::headless();
        let dir = std::env::temp_dir().join(format!("tracedraw-mcp-sel-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Two objects far apart, so a whole-page export is much bigger than
        // a selection of one of them.
        call(
            &mut app,
            1,
            "tools/call",
            json!({"name": "run_script", "arguments": {"source":
                "ActiveLayer.CreateRectangle(10, 10, 20, 20);\n\
                 const b = ActiveLayer.CreateRectangle(150, 250, 20, 20);\n\
                 b.CreateSelection();"}}),
        );
        let whole = dir.join("whole.svg");
        let one = dir.join("one.svg");
        let r = call(
            &mut app,
            2,
            "tools/call",
            json!({"name": "export", "arguments": {"path": whole.display().to_string()}}),
        );
        assert_eq!(r["result"]["isError"], false, "{r}");
        let r = call(
            &mut app,
            3,
            "tools/call",
            json!({"name": "export", "arguments": {
                "path": one.display().to_string(), "selection": true}}),
        );
        assert_eq!(r["result"]["isError"], false, "selection export: {r}");

        let whole = std::fs::read_to_string(&whole).unwrap_or_default();
        let one = std::fs::read_to_string(&one).unwrap_or_default();
        assert!(whole.contains("<svg") && one.contains("<svg"));
        // The page's size is the drawing's; the selection's is its own box
        // (20 by 20 mm), so the two files differ and the small one is the
        // smaller.
        assert_ne!(whole, one, "the selection does not write the whole page");
        assert!(
            one.len() < whole.len(),
            "the selection's file is the smaller: {} vs {}",
            one.len(),
            whole.len()
        );
        // Nothing selected: an error, not a whole-page export by accident.
        call(
            &mut app,
            4,
            "tools/call",
            json!({"name": "run_script", "arguments": {"source": "ActiveDocument.ClearSelection();"}}),
        );
        let r = call(
            &mut app,
            5,
            "tools/call",
            json!({"name": "export", "arguments": {
                "path": dir.join("none.svg").display().to_string(), "selection": true}}),
        );
        assert_eq!(r["result"]["isError"], true, "nothing selected: {r}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_open_does_not_report_the_previous_document_as_success() {
        let mut app = App::headless();
        let before = app.engine.instance();
        let path = std::env::temp_dir().join(format!("invalid-mcp-{}.cdr", std::process::id()));
        std::fs::write(&path, b"not a drawing").unwrap();
        let result = call_tool(&mut app, "open", &json!({"path": path}));
        std::fs::remove_file(&path).unwrap();
        assert!(result.is_err());
        assert_eq!(app.engine.instance(), before);
        assert!(app.opening.is_none());
    }

    #[test]
    fn export_and_save_write_files() {
        let mut app = App::headless();
        let dir = std::env::temp_dir().join(format!("tracedraw-mcp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        call(
            &mut app,
            1,
            "tools/call",
            json!({"name": "run_script", "arguments": {"source": "ActiveLayer.CreateEllipse(10, 10, 60, 40);"}}),
        );
        for ext in ["svg", "pdf", "png", "emf", "cdr", "tdraw"] {
            let path = dir.join(format!("out.{ext}"));
            let tool = if ext == "cdr" || ext == "tdraw" {
                "save"
            } else {
                "export"
            };
            let r = call(
                &mut app,
                2,
                "tools/call",
                json!({"name": tool, "arguments": {"path": path.display().to_string()}}),
            );
            assert_eq!(r["result"]["isError"], false, "{ext}: {r}");
            assert!(
                std::fs::metadata(&path)
                    .map(|m| m.len() > 0)
                    .unwrap_or(false),
                "{ext}"
            );
        }
        // The saved .cdr opens again.
        let r = call(
            &mut app,
            3,
            "tools/call",
            json!({"name": "open", "arguments": {"path": dir.join("out.cdr").display().to_string()}}),
        );
        assert_eq!(r["result"]["isError"], false, "{r}");
        let d: Value =
            serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(d["pages"][0]["layers"][0]["objects"][0]["type"], "ellipse");
        // A version of choice, and one that cannot be written.
        let v21 = dir.join("v21.cdr");
        let r = call(
            &mut app,
            4,
            "tools/call",
            json!({"name": "save", "arguments": {"path": v21.display().to_string(), "version": 21}}),
        );
        assert_eq!(r["result"]["isError"], false, "{r}");
        let bytes = std::fs::read(&v21).unwrap_or_default();
        let (_, report) = tracedraw_cdr::open_bytes(&bytes, "v21").expect("opens");
        assert_eq!(report.version.map(|v| v.0), Some(21));
        assert_eq!(app.cdr_save_version(), 21);
        for bad in [json!(3), json!(6), json!(28), json!("x"), json!(-1)] {
            let r = call(
                &mut app,
                5,
                "tools/call",
                json!({"name": "save", "arguments": {"path": dir.join("bad.cdr").display().to_string(), "version": bad}}),
            );
            assert_eq!(r["result"]["isError"], true, "{bad}: {r}");
        }
        assert!(!dir.join("bad.cdr").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
