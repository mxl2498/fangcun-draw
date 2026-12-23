//! Text > Curves to Text (#4712): a row of capitals and figures drawn as
//! curves (a logo's lettering converted or traced) read back as editable
//! text in the font that draws it, compared with the letters of the free
//! fonts that come with TraceDraw and the fonts installed (see
//! `trace_text::read_curves`). No text recognition model, no network.
//!
//! The reading compares the letters with every font, which takes from a
//! moment to many seconds, so it runs off the interface thread behind a
//! window that says what is going on (drawing the curves as a picture,
//! comparing them with the fonts, fitting the closest ones, placing the
//! text), with a bar, the time taken and Cancel. When it ends a message
//! says whether the curves became text, in which font, or why not. In
//! the browser, which has no threads here, it runs in the frame and only
//! the message is shown.

use crate::app::App;
use crate::i18n::{tr, trf};
use crate::trace::Cancel;
use crate::trace_text::{CurvesMiss, CurvesRead, ReadProgress};
use crate::ui::dialogs::Dialog;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use tracedraw_core::{
    document::{Shape, ShapeKind},
    geometry::{BezPath, Point, Rect, Shape as _},
    Command, ShapeId, TextSpan,
};
use web_time::Instant;

/// The size the text is first laid out at, before it is fitted to the
/// curves.
const FIRST_SIZE: f64 = 24.0;

/// A reading of curves running off the interface thread.
pub(crate) struct CurvesJob {
    shape: ShapeId,
    path: BezPath,
    pub cancel: Arc<Cancel>,
    pub progress: Arc<ReadProgress>,
    pub started: Instant,
    rx: Receiver<Result<CurvesRead, CurvesMiss>>,
}

impl Drop for CurvesJob {
    /// A job dropped before it ends stops its reading.
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl App {
    /// The one curve selected, which Curves to Text reads.
    fn curve_to_read(&self) -> Option<Shape> {
        let sel = self.selected_shapes();
        match sel.as_slice() {
            [s] if matches!(s.kind, ShapeKind::Path { .. }) && !s.locked => Some(s.clone()),
            _ => None,
        }
    }

    /// Whether Text > Curves to Text can run: one curve selected.
    pub fn curves_to_text_ready(&self) -> bool {
        self.curve_to_read().is_some()
    }

    /// Text > Curves to Text: the selected curve, read as a row of
    /// capitals and figures, becomes artistic text in the font that
    /// draws it, at its place and size with its fill and outline, in one
    /// undo step. The reading runs behind a progress window; a message
    /// then says whether it worked and, when not, why (the curve stays).
    pub fn curves_to_text(&mut self) {
        let Some(s) = self.curve_to_read() else {
            self.curves_to_text_said(false, tr("text.curves_need_one"));
            return;
        };
        let ShapeKind::Path { path, .. } = &s.kind else {
            return;
        };
        let path = path.clone();
        if cfg!(target_arch = "wasm32") {
            let read = crate::trace_text::read_curves(&path, None, None);
            self.curves_read(s.id, &path, read);
            return;
        }
        // One reading at a time.
        self.curves_job = None;
        let cancel = Arc::new(Cancel::new(false));
        let progress = Arc::new(ReadProgress::default());
        let (tx, rx) = mpsc::channel();
        {
            let (path, cancel, progress) = (path.clone(), cancel.clone(), progress.clone());
            std::thread::spawn(move || {
                let read = crate::trace_text::read_curves(&path, Some(&cancel), Some(&progress));
                let _ = tx.send(read);
            });
        }
        self.curves_job = Some(CurvesJob {
            shape: s.id,
            path,
            cancel,
            progress,
            started: Instant::now(),
            rx,
        });
        self.status = tr("text.curves_reading");
        self.dialog = Dialog::CurvesToText;
    }

    /// Take the result of a reading that has ended; true when the job is
    /// over (done, cancelled or lost). The message is then the dialog.
    pub fn poll_curves_job(&mut self) -> bool {
        let Some(job) = &self.curves_job else {
            return true;
        };
        let got = match job.rx.try_recv() {
            Ok(got) => got,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err(CurvesMiss::NoMatch),
        };
        let Some(job) = self.curves_job.take() else {
            return true;
        };
        self.curves_read(job.shape, &job.path, got);
        true
    }

    /// Stop the reading running; the curve stays.
    pub fn cancel_curves_job(&mut self) {
        if self.curves_job.take().is_some() {
            self.status = tr("text.curves_cancelled");
        }
    }

    /// Wait for the reading running and take its result (the tests,
    /// which have no frames).
    #[cfg(test)]
    pub fn wait_for_curves(&mut self) {
        while !self.poll_curves_job() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// The message that ends Curves to Text: on the status line and in
    /// the window that says whether it worked.
    fn curves_to_text_said(&mut self, ok: bool, message: String) {
        self.status = message.replace("\n\n", " ");
        let message = if ok {
            message
        } else {
            trf("text.curves_failed", &[("why", &message)])
        };
        self.dialog = Dialog::CurvesToTextResult { ok, message };
    }

    /// Place what the reading of shape `id` (whose curve was `path`)
    /// found, or say why it found nothing.
    fn curves_read(&mut self, id: ShapeId, path: &BezPath, read: Result<CurvesRead, CurvesMiss>) {
        let read = match read {
            Ok(r) => r,
            Err(CurvesMiss::Cancelled) => {
                self.status = tr("text.curves_cancelled");
                return;
            }
            Err(miss) => {
                let hint = tr("text.curves_why_hint");
                let why = match miss {
                    CurvesMiss::Empty => tr("text.curves_why_empty"),
                    CurvesMiss::TooLong => tr("text.curves_why_long"),
                    CurvesMiss::TooFew => format!("{} {hint}", tr("text.curves_why_few")),
                    CurvesMiss::NoFonts => tr("text.curves_why_no_fonts"),
                    CurvesMiss::NoMatch | CurvesMiss::Cancelled => {
                        format!("{} {hint}", tr("text.curves_why_no_match"))
                    }
                    CurvesMiss::TooFar { face, text } => format!(
                        "{} {hint}",
                        trf("text.curves_why_far", &[("text", &text), ("font", &face)])
                    ),
                };
                self.curves_to_text_said(false, why);
                return;
            }
        };
        // The curve must still be the one read (it cannot change behind
        // the window, but it may be gone).
        let Some(s) = self.doc().find_shape(id).cloned() else {
            self.curves_to_text_said(false, tr("text.curves_why_changed"));
            return;
        };
        if !matches!(&s.kind, ShapeKind::Path { path: p, .. } if p == path) {
            self.curves_to_text_said(false, tr("text.curves_why_changed"));
            return;
        }
        let bold = read.weight >= 600;
        let shown = format!("{} {}", read.family, read.weight);
        let installed = tracedraw_text::fonts()
            .families()
            .iter()
            .any(|f| f.eq_ignore_ascii_case(&read.family));
        if !installed {
            self.curves_to_text_said(
                false,
                trf(
                    "text.curves_font_missing",
                    &[("text", &read.text), ("font", &shown)],
                ),
            );
            return;
        }
        let target = path.bounding_box();
        let kind = |size: f64, origin: Point| {
            let mut span = TextSpan::new(read.text.clone(), read.family.clone(), size);
            span.bold = bold;
            ShapeKind::Text {
                spans: vec![span],
                origin,
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            }
        };
        let bounds = |k: ShapeKind| -> Option<Rect> {
            let b = Shape { kind: k, ..s.clone() }.local_path().bounding_box();
            (b.is_finite() && b.height() > 0.0).then_some(b)
        };
        // Laid out once, then sized so its letters are as tall as the
        // curves and moved onto them.
        let laid = bounds(kind(FIRST_SIZE, Point::ZERO)).and_then(|first| {
            let size = FIRST_SIZE * target.height() / first.height();
            bounds(kind(size, Point::ZERO)).map(|laid| (size, laid))
        });
        let Some((size, laid)) = laid else {
            self.curves_to_text_said(
                false,
                trf("text.curves_why_layout", &[("font", &shown)]),
            );
            return;
        };
        let origin = Point::new(target.x0 - laid.x0, target.y0 - laid.y0);
        let cmds = vec![Command::SetShapeKind {
            shape: s.id,
            kind: kind(size, origin),
        }];
        if let Err(e) = self.engine.run_batch("Curves to Text", &cmds) {
            self.curves_to_text_said(false, e.to_string());
            return;
        }
        self.select(vec![s.id]);
        self.curves_to_text_said(
            true,
            trf(
                "text.curves_read",
                &[("text", &read.text), ("font", &shown)],
            ),
        );
    }
}

/// How often the window is redrawn while the reading runs.
const FRAME: std::time::Duration = std::time::Duration::from_millis(100);

/// The bar's width.
const BAR_W: f32 = 340.0;

/// Draw the window of the reading running; when it ends, the message
/// that says how it went takes its place. `close` is set once it ended
/// or was cancelled.
pub fn progress_window(app: &mut App, ctx: &egui::Context, close: &mut bool) {
    use crate::theme::Tokens;
    use egui::{RichText, Sense, Vec2};
    if app.poll_curves_job() {
        *close = true;
        return;
    }
    let Some(job) = &app.curves_job else {
        *close = true;
        return;
    };
    ctx.request_repaint_after(FRAME);
    let step = match job.progress.stage() {
        ReadProgress::PICTURE => tr("text.curves_step_picture"),
        ReadProgress::FONTS => trf(
            "text.curves_step_fonts",
            &[("n", &job.progress.fonts().to_string())],
        ),
        ReadProgress::CLOSEST => tr("text.curves_step_closest"),
        _ => tr("text.curves_step_placing"),
    };
    let done = job.progress.fraction();
    let pct = (done * 100.0).floor().clamp(0.0, 99.0) as u32;
    let secs = job.started.elapsed().as_secs();
    let mut cancel = false;
    let before = crate::ui::chrome::take_close_request(ctx);
    crate::ui::chrome::window(tr("menu.text.curves_to_text"))
        .id_salt("curves_to_text_progress")
        .show(ctx, |ui| {
            ui.set_min_width(BAR_W + 60.0);
            ui.horizontal(|ui| {
                ui.add_space(4.0);
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
                crate::ui::chrome::paint_message_icon(
                    ui,
                    rect,
                    crate::ui::chrome::MessageIcon::Busy,
                );
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.add_space(2.0);
                    ui.label(RichText::new(tr("text.curves_reading")).size(13.5).strong());
                    ui.label(
                        RichText::new(format!("{step}..."))
                            .size(12.5)
                            .color(Tokens::text_dim()),
                    );
                    ui.add_space(4.0);
                    ui.add(
                        egui::ProgressBar::new(done)
                            .desired_width(BAR_W)
                            .desired_height(10.0)
                            .corner_radius(5.0)
                            .fill(Tokens::ACCENT),
                    );
                    let time = format!("{}:{:02}", secs / 60, secs % 60);
                    ui.label(
                        RichText::new(format!("{pct} %   {time}"))
                            .size(12.5)
                            .color(Tokens::text_dim()),
                    );
                });
            });
            ui.add_space(10.0);
            if crate::ui::chrome::button_row(ui, &[&tr("dialog.cancel")], true).is_some() {
                cancel = true;
            }
        });
    if cancel || before || crate::ui::chrome::take_close_request(ctx) {
        app.cancel_curves_job();
        *close = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready() -> App {
        tracedraw_text::install();
        App::headless()
    }

    /// Letters of `family` drawn as one curve, capitals 20 units tall.
    fn lettering(text: &str, family: &str, bold: bool) -> Option<BezPath> {
        let mut span = TextSpan::new(text, family, 28.0);
        span.bold = bold;
        let s = Shape::new(tracedraw_core::ShapeId(u64::MAX), ShapeKind::Text {
            spans: vec![span],
            origin: Point::new(40.0, 300.0),
            frame: None,
            align: Default::default(),
            para: Default::default(),
            on_path: None,
        });
        let p = s.local_path();
        (!p.elements().is_empty()).then_some(p)
    }

    #[test]
    fn a_curve_of_capitals_becomes_text_in_its_font() {
        let mut app = ready();
        let families = tracedraw_text::fonts().families();
        // A family installed for the tests that a bundled face also draws
        // is not guaranteed; use whichever installed family reads back.
        let mut done = false;
        for family in families.iter().take(12) {
            let Some(path) = lettering("SALE 2026", family, false) else {
                continue;
            };
            let target = path.bounding_box();
            let id = app
                .new_shape(ShapeKind::Path { path, closed: true })
                .expect("curve");
            app.select(vec![id]);
            assert!(app.curves_to_text_ready());
            app.curves_to_text();
            assert!(matches!(app.dialog, Dialog::CurvesToText), "{:?}", app.dialog);
            app.wait_for_curves();
            let s = app.doc().find_shape(id).expect("shape").clone();
            let ShapeKind::Text { spans, .. } = &s.kind else {
                // Not read in this family: the curve stays as it was,
                // and the message says so.
                assert!(matches!(s.kind, ShapeKind::Path { .. }));
                assert!(matches!(app.dialog, Dialog::CurvesToTextResult { ok: false, .. }));
                continue;
            };
            // The space between the words is kept.
            assert_eq!(spans[0].text, "SALE 2026");
            let Dialog::CurvesToTextResult { ok, message } = &app.dialog else {
                panic!("{:?}", app.dialog);
            };
            assert!(ok, "{message}");
            assert!(message.contains("SALE 2026"), "{message}");
            let b = s.local_path().bounding_box();
            assert!((b.height() - target.height()).abs() < 0.08 * target.height(), "{b:?} {target:?}");
            assert!((b.x0 - target.x0).abs() < 0.08 * target.height());
            app.undo();
            assert!(matches!(
                app.doc().find_shape(id).expect("shape").kind,
                ShapeKind::Path { .. }
            ));
            done = true;
            break;
        }
        if families.is_empty() {
            return;
        }
        assert!(done, "no installed family read back: {families:?}");
    }

    #[test]
    fn what_is_no_lettering_stays_a_curve() {
        let mut app = ready();
        let mut blob = BezPath::new();
        blob.move_to((0.0, 0.0));
        blob.curve_to((40.0, 30.0), (10.0, 60.0), (70.0, 20.0));
        blob.close_path();
        let id = app
            .new_shape(ShapeKind::Path { path: blob, closed: true })
            .expect("curve");
        app.select(vec![id]);
        app.curves_to_text();
        app.wait_for_curves();
        assert!(matches!(
            app.doc().find_shape(id).expect("shape").kind,
            ShapeKind::Path { .. }
        ));
        // The message says it was not possible, and why.
        let Dialog::CurvesToTextResult { ok, message } = &app.dialog else {
            panic!("{:?}", app.dialog);
        };
        assert!(!ok);
        assert!(message.contains(&tr("text.curves_why_hint")), "{message}");
        app.dialog = Dialog::None;
        app.select(vec![]);
        assert!(!app.curves_to_text_ready());
        app.curves_to_text();
        assert_eq!(app.status, tr("text.curves_need_one"));
        assert!(matches!(app.dialog, Dialog::CurvesToTextResult { ok: false, .. }));
    }

    /// Cancel stops the reading; the curve stays and no message follows.
    #[test]
    fn a_cancelled_reading_leaves_the_curve() {
        let mut app = ready();
        let mut blob = BezPath::new();
        blob.move_to((0.0, 0.0));
        blob.line_to((10.0, 0.0));
        blob.line_to((10.0, 20.0));
        blob.close_path();
        blob.move_to((20.0, 0.0));
        blob.line_to((30.0, 0.0));
        blob.line_to((30.0, 20.0));
        blob.close_path();
        let id = app
            .new_shape(ShapeKind::Path { path: blob, closed: true })
            .expect("curve");
        app.select(vec![id]);
        app.curves_to_text();
        let cancel = app.curves_job.as_ref().expect("running").cancel.clone();
        app.cancel_curves_job();
        assert!(cancel.load(std::sync::atomic::Ordering::Relaxed), "told to stop");
        assert!(app.poll_curves_job());
        assert_eq!(app.status, tr("text.curves_cancelled"));
        assert!(matches!(
            app.doc().find_shape(id).expect("shape").kind,
            ShapeKind::Path { .. }
        ));
    }

    /// #5167: text in an installed font, small letters and marks too,
    /// converted to curves comes back as the same text in that font.
    #[test]
    fn converted_text_comes_back_with_small_letters() {
        let mut app = ready();
        let families = tracedraw_text::fonts().families();
        let mut done = 0;
        for family in families.iter().take(6) {
            let span = TextSpan::new("Hello, World! fit 2026", family.clone(), 36.0);
            let id = app
                .new_shape(ShapeKind::Text {
                    spans: vec![span],
                    origin: Point::new(40.0, 300.0),
                    frame: None,
                    align: Default::default(),
                    para: Default::default(),
                    on_path: None,
                })
                .expect("text");
            app.select(vec![id]);
            app.convert_to_curves();
            if !matches!(app.doc().find_shape(id).expect("shape").kind, ShapeKind::Path { .. }) {
                continue;
            }
            app.curves_to_text();
            app.wait_for_curves();
            if let ShapeKind::Text { spans, .. } = &app.doc().find_shape(id).expect("shape").kind {
                assert_eq!(spans[0].text, "Hello, World! fit 2026", "{family}");
                done += 1;
            }
            app.dialog = Dialog::None;
        }
        if !families.is_empty() {
            assert!(done > 0, "no installed family read back: {families:?}");
        }
    }
}

