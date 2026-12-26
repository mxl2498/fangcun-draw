//! The Fangcun Assistant's own modules.
//!
//! `snapshot` is the picture of what a plan acts on (A05): the drawing,
//! its revision, the page and the objects, with what was true about
//! them. `guard` is the target guard (A06): why a selected object cannot
//! be edited (empty selection, object or layer lock, hidden, read-only
//! source, group or clip-frame membership). `movement` is the exact move
//! form (A07): four directions and signed distances in mm through
//! `App::nudge`. `preview` is the isolated preview (A08): simulate the
//! move on a copy, switch before and after, never touching the original
//! document, history or save state. `batch` is the atomic plan executor
//! (A09) and its one-success-only, stale-refusing ledger (A10). `intent`
//! parses Chinese instructions and units (B01). `style` is the font-size
//! and solid-fill operations (B02). `protocol` is the plan protocol
//! validator (B03): strict JSON parsing, alias binding, scope checks and
//! conversion into executable batch steps. `provider` is the model
//! provider adapter (B04): connection settings, base URL rules, request
//! building for Chat Completions and Responses, reply parsing, status
//! classification, secret redaction and offline replay of recorded
//! answers. `outbound` is the outbound data control (B05): what may leave
//! the machine, the preview of every sent and omitted field, the send
//! gate and a log line without keys or values. `sequence` is the
//! multi-step instruction preview (B06): a sentence parsed into several
//! intents, simulated in order on an isolated copy with each step's
//! difference, then applied as one batch plan. `request` is the request and
//! cancellation tracker (B07): a request is bound to the drawing instance,
//! session, page and revision it was sent for; stop or a document switch
//! cancels it, and a late answer that no longer matches is refused without
//! touching the canvas. `proof` is the proof copy (B09): the current page
//! exported as a new PDF without touching the drawing's own file.
//! `capability_check` is the per-capability connection check (R02): text,
//! vision, image generation and upscaling are checked one by one, and a
//! capability that fails closes itself alone. `capability_panel` is its
//! state in the connection manager: one check at a time, off the
//! interface thread. `nondestruct_edit` is the non-destructive bitmap
//! editor (H07): crop, mask and color adjustment on a working copy
//! cloned from a read-only original, with undo and cancel restoring it.
//! `nondestruct_manifest` is its exchange manifest: the edit result
//! returned to the vector side with H04 fields, checksums and reasons.
//! `planner` is the model planning loop (Q07): the model reads the
//! allowlisted summary, answers with a multi-step plan, and the host
//! checks it against the protocol, the allowed scope and the guard
//! within six rounds, stopping on the same no-progress answer twice;
//! nothing is applied before the host confirms it. `upscale_job`
//! is the async upscale job store (R03): the remote task id and status
//! are kept locally without the key, a repeated request is refused with
//! no second POST, and after a restart active jobs can be queried and
//! resumed while stale or foreign task answers are refused.
//! `plugin_manifest` is the plugin manifest (E23): the schema 1 fields,
//! the permission names mapped onto the tool contract's grants, and the
//! offline digest check that refuses a changed manifest. `presets` is the
//! quick instruction presets (E11): built-in common instructions, saved
//! presets with a category kept on this computer, field validation and
//! JSON import and export; choosing one only fills the instruction box.

pub mod batch;
pub mod batch_edit;
pub mod egress;
pub mod bitmap_return_guard;
pub mod capability_check;
pub mod capability_panel;
pub mod command_search;
pub mod follow_up;
pub mod guard;
pub(crate) mod history;
pub mod idempotency;
pub mod input;
pub mod intent;
pub mod movement;
pub mod nondestruct_edit;
pub mod nondestruct_manifest;
pub mod outbound;
pub mod upscale_cache;
pub mod panel;
pub mod panel_input;
pub mod planner;
pub mod plugin_audit;
pub mod plugin_gate;
pub mod plugin_host_api;
pub mod plugin_install;
pub mod plugin_manifest;
pub mod plugin_sandbox;
pub mod presets;
pub mod preview;
pub mod upscale_compare;
pub mod reminder;
pub mod proof;
mod protected_qr;
pub mod protected_regions;
pub mod protocol;
pub mod content_hint;
pub mod provider;
pub mod provider_profiles;
pub mod request;
pub mod request_budget;
pub(crate) mod scale_recommendation;
pub mod sequence;
pub mod smart_select;
pub mod snapshot;
pub mod style;
pub mod teaching;
pub mod tool_registry;
pub mod upscale_budget;
pub mod upscale_job;
pub mod upscale_replace;
pub mod variables;
pub mod workflow_cards;

#[cfg(test)]
mod tests {
    use crate::app::{App, DockerTab};
    use tracedraw_core::geometry::{Rect, Vec2};
    use tracedraw_core::{ShapeId, ShapeKind};

    fn rect_bounds(app: &App, id: ShapeId) -> Rect {
        app.doc().find_shape(id).expect("the rectangle").bounds()
    }

    fn text_size(app: &App, id: ShapeId) -> f64 {
        let shape = app.doc().find_shape(id).expect("the title");
        let ShapeKind::Text { spans, .. } = &shape.kind else {
            panic!("text expected");
        };
        spans.iter().map(|s| s.size_pt).fold(f64::MIN, f64::max)
    }

    fn text_anchor(app: &App, id: ShapeId) -> tracedraw_core::Point {
        let shape = app.doc().shape_on_page(id).expect("the title");
        let ShapeKind::Text { origin, .. } = &shape.kind else {
            panic!("text expected");
        };
        shape.transform * *origin
    }

    fn title(app: &mut App) -> ShapeId {
        app.new_shape(ShapeKind::Text {
            spans: vec![tracedraw_core::TextSpan::new("标题", "Arial", 24.0)],
            origin: tracedraw_core::Point::new(30.0, 40.0),
            frame: None,
            align: Default::default(),
            para: Default::default(),
            on_path: None,
        })
        .expect("a title")
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    fn app_with_panel_and_mcp_off() -> App {
        let mut app = App::headless();
        let mut settings = app.settings.clone();
        settings.assistant_panel = false;
        settings.mcp_window = false;
        app.apply_settings(settings);
        assert!(!app.settings.assistant_panel);
        assert!(!app.settings.mcp_window);
        assert!(
            !app.docker_open(DockerTab::Assistant),
            "the assistant panel stays out of the layout"
        );
        app
    }

    /// T10: with the assistant panel and the MCP window switched off, an
    /// old drawing still opens, edits, saves, reopens and undoes.
    #[test]
    fn an_old_drawing_still_edits_saves_and_undoes_with_the_panel_and_mcp_off() {
        let dir = std::env::temp_dir().join(format!("tracedraw-b10-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // A drawing made before the assistant existed: one rectangle.
        let mut old = App::headless();
        let id = old
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a rectangle");
        let path = dir.join("old-drawing.tdraw");
        old.save_to(path.clone());
        assert!(path.exists(), "the old drawing was written");

        let mut app = app_with_panel_and_mcp_off();
        app.open_path(path.clone());
        app.select(vec![id]);
        let before = rect_bounds(&app, id);

        // Baseline edit: move the rectangle 3 mm up.
        app.nudge(Vec2::new(0.0, -3.0));
        let moved = rect_bounds(&app, id);
        assert!(
            close(moved.y0, before.y0 - 3.0) && close(moved.y1, before.y1 - 3.0),
            "{before:?} -> {moved:?}"
        );

        // Undo restores it; redo moves it again.
        app.undo();
        assert!(close(rect_bounds(&app, id).y0, before.y0), "undo restores");
        app.redo();
        assert!(
            close(rect_bounds(&app, id).y0, before.y0 - 3.0),
            "redo moves again"
        );

        // Save and reopen with the same settings off: the move persisted
        // and the reopened drawing can still be edited and undone.
        app.save_to(path.clone());
        let mut back = app_with_panel_and_mcp_off();
        back.open_path(path.clone());
        assert!(
            close(rect_bounds(&back, id).y0, before.y0 - 3.0),
            "the saved move came back"
        );
        back.select(vec![id]);
        back.nudge(Vec2::new(0.0, -2.0));
        assert!(close(rect_bounds(&back, id).y0, before.y0 - 5.0));
        back.undo();
        assert!(close(rect_bounds(&back, id).y0, before.y0 - 3.0));

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// T10: exercise files from before the assistant, without first
    /// passing them through the current writer.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn historical_drawings_round_trip_with_the_assistant_and_mcp_off() {
        use std::fs;

        let dir = std::env::temp_dir().join(format!("fangcun-t10-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        for (name, bytes) in [
            (
                "plain",
                include_bytes!("../../../../sample.tdraw").as_slice(),
            ),
            (
                "packed",
                include_bytes!("../../../../docs/examples/layer-drag/layer-drag.tdraw").as_slice(),
            ),
        ] {
            let source = dir.join(format!("{name}.tdraw"));
            let copy = dir.join(format!("{name}-copy.tdraw"));
            fs::write(&source, bytes).unwrap();
            let mut app = app_with_panel_and_mcp_off();
            app.open_path(source.clone());
            let original = app.doc().pages.clone();
            let master = app.doc().master.clone();
            if name == "plain" {
                let shapes = &original[0].layers[0].shapes;
                assert_eq!(shapes.len(), 7);
                assert!(shapes
                    .iter()
                    .any(|s| matches!(s.kind, ShapeKind::Text { .. })));
                assert!(shapes
                    .iter()
                    .any(|s| matches!(s.kind, ShapeKind::Bitmap { .. })));
            } else {
                assert_eq!(original.len(), 2);
                assert_eq!(original[0].layers.len(), 3);
                assert_eq!(master.len(), 5);
            }
            let mut moved = original.clone();
            let rect = &mut moved[0].layers[0].shapes[0];
            assert!(matches!(rect.kind, ShapeKind::Rect { .. }));
            let id = rect.id;
            let offset = Vec2::new(0.0, -3.0);
            rect.transform = tracedraw_core::Affine::translate(offset) * rect.transform;

            app.select(vec![id]);
            app.nudge(offset);
            assert_eq!(
                app.doc().pages,
                moved,
                "{name}: only the selected rectangle"
            );
            app.undo();
            assert_eq!(app.doc().pages, original);
            app.redo();
            assert_eq!(app.doc().pages, moved);
            app.save_to(copy.clone());

            let mut back = app_with_panel_and_mcp_off();
            back.open_path(copy);
            assert_eq!(back.doc().pages, moved, "{name}: saved pages and layers");
            assert_eq!(back.doc().master, master);
            back.select(vec![id]);
            back.nudge(-offset);
            assert_eq!(back.doc().pages, original);
            back.undo();
            assert_eq!(back.doc().pages, moved);
            for editor in [&app, &back] {
                assert!(!editor.settings.assistant_panel && !editor.settings.mcp_window);
                assert!(!editor.docker_open(DockerTab::Assistant));
                assert!(editor.mcp_link.is_none());
            }
            assert_eq!(fs::read(source).unwrap(), bytes);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    /// T01: the 24 pt title moves 3 mm up and grows 20% (28.8 pt), its
    /// anchor goes from (30, 40) to (30, 37), and the same-named title on
    /// page two is left alone.
    #[test]
    fn the_spec_title_edit_lands_on_its_anchor_and_leaves_page_two_alone() {
        use crate::assistant::batch::{execute, Plan, PlanStep};
        use crate::assistant::snapshot::SelectionSnapshot;
        use tracedraw_core::Point;

        let mut app = App::headless();
        let first = title(&mut app);
        app.add_page();
        let second = title(&mut app);
        app.goto_page(0);
        assert_eq!(app.page_index(), 0);
        app.select(vec![first]);

        let plan = Plan::new(
            21,
            SelectionSnapshot::take(&app),
            vec![
                PlanStep::Move {
                    ids: vec![first],
                    dx_mm: 0.0,
                    dy_mm: -3.0,
                },
                PlanStep::ScaleFont {
                    ids: vec![first],
                    factor: 1.2,
                },
            ],
        )
        .expect("a valid plan");
        assert_eq!(execute(&mut app, &plan), Ok(1));

        let anchor = text_anchor(&app, first);
        assert!(
            close(anchor.x, 30.0) && close(anchor.y, 37.0),
            "the anchor should be (30, 37), not {anchor:?}"
        );
        assert!(
            close(text_size(&app, first), 28.8),
            "the title should be 28.8 pt, not {}",
            text_size(&app, first)
        );

        // Page two still holds its title at 24 pt and its own anchor.
        app.goto_page(1);
        let anchor = text_anchor(&app, second);
        assert!(
            close(anchor.x, 30.0) && close(anchor.y, 40.0),
            "page two moved: {anchor:?}"
        );
        assert!(
            close(text_size(&app, second), 24.0),
            "page two changed size: {}",
            text_size(&app, second)
        );
    }
}
