//! #4949: Options > Draw tiny text as lines while moving.

use crate::app::App;
use tracedraw_core::geometry::{Affine, Point};
use tracedraw_core::{Color, Fill, ShapeKind, TextSpan};
use tracedraw_render::{RenderOptions, ViewTransform};

fn app_with_label(transform: Affine) -> App {
    tracedraw_text::install();
    let mut app = App::headless();
    let family = tracedraw_text::fonts().families().first().cloned().unwrap_or_default();
    let id = app
        .new_shape(ShapeKind::Text {
            spans: vec![TextSpan::new("Label one two", family, 8.0)],
            origin: Point::new(20.0, 100.0),
            frame: None,
            align: Default::default(),
            para: Default::default(),
            on_path: None,
        })
        .expect("text");
    let _ = app.engine.run_batch(
        "style",
        &[
            tracedraw_core::Command::SetFill {
                shapes: vec![id],
                fill: Fill::Solid(Color::rgb8(0, 0, 0)),
            },
            tracedraw_core::Command::TransformShapes { shapes: vec![id], transform },
        ],
    );
    app
}

fn render(app: &App, zoom: f64, draft: bool, strips: bool) -> Vec<u8> {
    let opts = RenderOptions {
        width: (220.0 * zoom) as u32,
        height: (300.0 * zoom) as u32,
        view: ViewTransform {
            zoom,
            origin_x: 0.0,
            origin_y: 300.0 * zoom,
            stretch_y: 1.0,
        },
        draft,
        ..Default::default()
    };
    let go = || {
        tracedraw_render::render_page_on_one_thread(app.doc(), app.page, &opts)
            .expect("picture")
            .data()
            .to_vec()
    };
    if strips {
        tracedraw_render::with_tiny_text_strips_here(go)
    } else {
        go()
    }
}

fn inked(px: &[u8]) -> usize {
    px.chunks(4).filter(|p| p[3] > 0 && p[0] < 250).count()
}

#[test]
fn tiny_text_is_drawn_as_lines_only_on_screen_and_only_when_asked() {
    let app = app_with_label(Affine::IDENTITY);
    if tracedraw_text::fonts().families().is_empty() {
        return;
    }
    let zoom = 0.5;
    let glyphs = render(&app, zoom, true, false);
    assert!(inked(&glyphs) > 0, "the label shows");
    assert!(!tracedraw_render::tiny_text_strips(), "off at first");
    let strips = render(&app, zoom, true, true);
    assert_ne!(strips, glyphs, "drawn as lines");
    assert!(inked(&strips) > 0, "the lines show");
    // Exports keep the letters.
    assert_eq!(render(&app, zoom, false, true), render(&app, zoom, false, false));
    // Large enough to read: the letters.
    assert_eq!(render(&app, 4.0, true, true), render(&app, 4.0, true, false));
    // Turned text: the letters.
    let turned = app_with_label(Affine::rotate_about(0.3, Point::new(20.0, 100.0)));
    assert_eq!(render(&turned, zoom, true, true), render(&turned, zoom, true, false));
}
