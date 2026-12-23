//! #4925: Options > Draw long curves simplified while moving.

use crate::app::App;
use tracedraw_core::geometry::BezPath;
use tracedraw_core::{Color, Fill, ShapeKind, Stroke};
use tracedraw_render::{RenderOptions, ViewTransform};

/// A page of `n` long wavy curves, each of 80 cubic segments, outlined.
fn app_with_waves(n: usize) -> App {
    let mut app = App::headless();
    let mut ids = Vec::new();
    for k in 0..n {
        let y0 = 10.0 + (k as f64 * 280.0 / n.max(1) as f64);
        let mut p = BezPath::new();
        p.move_to((10.0, y0));
        let step = 190.0 / 80.0;
        for i in 0..80 {
            let x = 10.0 + i as f64 * step;
            let up = if i % 2 == 0 { 3.0 } else { -3.0 };
            p.curve_to((x + step / 3.0, y0 + up), (x + 2.0 * step / 3.0, y0 + up), (x + step, y0));
        }
        let id = app.new_shape(ShapeKind::Path { path: p, closed: false }).expect("curve");
        ids.push(id);
    }
    let _ = app.engine.run_batch(
        "style",
        &[
            tracedraw_core::Command::SetFill { shapes: ids.clone(), fill: Fill::None },
            tracedraw_core::Command::SetStroke {
                shapes: ids,
                stroke: Some(Stroke { color: Color::rgb8(0, 0, 0), width: 0.5, ..Default::default() }),
            },
        ],
    );
    app
}

fn render(app: &App, zoom: f64, draft: bool, quick: bool) -> Vec<u8> {
    let opts = RenderOptions {
        width: (220.0 * zoom) as u32,
        height: (300.0 * zoom) as u32,
        view: ViewTransform { zoom, origin_x: 0.0, origin_y: 300.0 * zoom, stretch_y: 1.0 },
        draft,
        ..Default::default()
    };
    let go = || {
        tracedraw_render::render_page_on_one_thread(app.doc(), app.page, &opts)
            .expect("picture")
            .data()
            .to_vec()
    };
    if quick {
        tracedraw_render::with_quick_curves_here(go)
    } else {
        go()
    }
}

#[test]
fn long_curves_are_simplified_only_in_quick_pictures_and_only_when_asked() {
    let app = app_with_waves(20);
    assert!(!tracedraw_render::quick_curves(), "off at first");
    let zoom = 3.0;
    let full = render(&app, zoom, true, false);
    let quick = render(&app, zoom, true, true);
    assert_ne!(quick, full, "drawn simplified");
    // The same lines: about as much ink, and no dark pixel more than a
    // pixel from where the full picture puts ink.
    let (w, h) = ((220.0 * zoom) as usize, (300.0 * zoom) as usize);
    let ink = |px: &[u8], i: usize| px[i * 4 + 3] > 0 && px[i * 4] < 160;
    // Ink as the darkness of every pixel, so smoothed edges count for
    // what they cover.
    let count = |px: &[u8]| -> u64 {
        (0..w * h).map(|i| if px[i * 4 + 3] > 0 { 255 - px[i * 4] as u64 } else { 0 }).sum()
    };
    let (a, b) = (count(&full), count(&quick));
    // Hard edges cover a thin line's pixels whole or not at all, so the
    // quick lines may look a little lighter, never missing.
    assert!(a > 0 && b * 2 > a && b * 10 < a * 13, "ink {a} vs {b}");
    for i in (0..w * h).filter(|&i| ink(&quick, i)) {
        let (x, y) = ((i % w) as i64, (i / w) as i64);
        let near = (-1..=1).any(|dy| {
            (-1..=1).any(|dx| {
                let (nx, ny) = (x + dx, y + dy);
                nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h && full[(ny as usize * w + nx as usize) * 4 + 3] > 0
            })
        });
        assert!(near, "ink at {x},{y} away from the curve");
    }
    // No gap: every dark pixel of the full lines has quick ink beside it.
    for i in (0..w * h).filter(|&i| full[i * 4 + 3] > 0 && full[i * 4] < 60) {
        let (x, y) = ((i % w) as i64, (i / w) as i64);
        let near = (-1..=1).any(|dy| {
            (-1..=1).any(|dx| {
                let (nx, ny) = (x + dx, y + dy);
                nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h && ink(&quick, ny as usize * w + nx as usize)
            })
        });
        assert!(near, "gap at {x},{y}");
    }
    // Exports and the rested picture keep the curves whole.
    assert_eq!(render(&app, zoom, false, true), render(&app, zoom, false, false));
    // The rested picture is drawn again once the view stops.
    assert!(!tracedraw_render::page_has_draft_fills(app.doc(), app.page));
    assert!(tracedraw_render::with_quick_curves_here(|| tracedraw_render::page_has_draft_fills(
        app.doc(),
        app.page
    )));
}

/// Times quick pictures of hundreds of long curves with the option off
/// and on (`cargo test -- --ignored quick_curves_timing --nocapture`).
#[test]
#[ignore]
fn quick_curves_timing() {
    let app = app_with_waves(400);
    let zoom = 4.0;
    let time = |quick: bool| {
        let _ = render(&app, zoom, true, quick);
        let t = std::time::Instant::now();
        for _ in 0..5 {
            let _ = render(&app, zoom, true, quick);
        }
        t.elapsed().as_secs_f64() / 5.0
    };
    let (off, on) = (time(false), time(true));
    eprintln!("400 curves x 80 segments, 880x1200 px: off {:.1} ms, on {:.1} ms", off * 1e3, on * 1e3);
}
