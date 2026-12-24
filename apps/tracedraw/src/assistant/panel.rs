// Prefer the panel job over unrelated pending work. Do not cancel other pending work.
fn request_controls(
    current: Option<RequestId>,
    requests: &mut crate::assistant::request::RequestTracker,
    ui: &mut Ui,
) {
    if let Some(id) = current {
        if ui.add(Ib::new("docker.stop")).clicked() {
            requests.cancel(id);
        }
    }
}

use super::{
    batch,
    follow_up::{self, Decision, Previous},
    input::{Action, FrameInput},
    intent::{self, Intent, ParseError},
    protocol::PlanContext,
    request::RequestId,
    sequence::{self, SequencePreview},
    snapshot::SelectionSnapshot,
};
use crate::{app::App, i18n::tr, ui::btn_icons::Ib};
use egui::{Key, KeyboardShortcut, Modifiers, Popup, TextEdit, Ui};
use std::sync::mpsc::{self, Receiver, TryRecvError};

struct Job {
    id: RequestId,
    target: SelectionSnapshot,
    continuing: bool,
    result: Receiver<Result<Vec<Intent>, ParseError>>,
}

#[derive(Default)]
pub struct Panel {
    text: String,
    keys: FrameInput,
    job: Option<Job>,
    preview: Option<(RequestId, SequencePreview)>,
    applied: Option<SelectionSnapshot>,
    clarify: bool,
    notice: Option<&'static str>,
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let mut panel = std::mem::take(&mut app.assistant_panel_state);
    let response = ui.collapsing(tr("assistant.local_hint"), |ui| panel.draw(app, ui));
    if response.body_returned.is_none() {
        panel.poll(app);
    }
    app.assistant_panel_state = panel;
}

impl Panel {
    pub fn cancel(&mut self, requests: &mut super::request::RequestTracker) {
        if let Some(job) = self.job.take() {
            requests.cancel(job.id);
        }
        *self = Self::default();
    }
    fn start(&mut self, app: &mut App, ctx: &egui::Context) {
        if self.job.is_some() || self.text.trim().is_empty() {
            return;
        }
        self.notice = None;
        self.clarify = follow_up::clarification(&self.text).is_some();
        if self.clarify {
            self.preview = None;
            self.applied = None;
            return;
        }
        let target = SelectionSnapshot::take(app);
        if target.is_empty() {
            self.notice = Some("assistant.nothing_selected");
            return;
        }
        let context = PlanContext::take(app, "offline-panel");
        let id = app
            .assistant_requests
            .begin(&context, app.engine.instance());
        let (tx, result) = mpsc::channel();
        let text = self.text.trim().to_owned();
        self.job = Some(Job {
            id,
            target,
            continuing: text.starts_with('再'),
            result,
        });
        let ctx = ctx.clone();
        let parse = move || {
            let _ = tx.send(intent::parse_all(&text));
            ctx.request_repaint();
        };
        #[cfg(not(target_arch = "wasm32"))]
        if std::thread::Builder::new().spawn(parse).is_err() {
            app.assistant_requests.cancel(id);
            self.job = None;
            self.notice = Some("assistant.check_instruction");
        }
        #[cfg(target_arch = "wasm32")]
        parse();
    }

    fn poll(&mut self, app: &mut App) {
        let Some(job) = self.job.take() else { return };
        if !app.assistant_requests.is_pending(job.id) {
            self.preview = None;
            self.applied = None;
            return;
        }
        let result = match job.result.try_recv() {
            Err(TryRecvError::Empty) => {
                self.job = Some(job);
                return;
            }
            result => result,
        };
        let context = PlanContext::take(app, "offline-panel");
        let old = self.preview.take();
        let applied = self.applied.take();
        if !job.target.still_holds(app)
            || app
                .assistant_requests
                .accept(job.id, &context, app.engine.instance())
                .is_err()
        {
            app.assistant_requests.cancel(job.id);
            self.notice = Some("assistant.stale_changed");
            return;
        }
        self.notice = Some("assistant.check_instruction");
        let Ok(Ok(mut steps)) = result else { return };
        if job.continuing {
            let [next] = steps.as_slice() else { return };
            let intents: Vec<_> = old
                .as_ref()
                .map(|(_, p)| p.steps.iter().map(|s| s.intent).collect())
                .unwrap_or_default();
            let previous = old
                .as_ref()
                .map(|(_, p)| Previous::Pending(&p.snapshot, &intents))
                .or_else(|| applied.as_ref().map(Previous::Applied));
            match follow_up::continue_edit(previous, &job.target, *next) {
                Decision::Preview(v) => steps = v,
                Decision::Stale => {
                    self.notice = Some("assistant.stale_changed");
                    return;
                }
                _ => return,
            }
        }
        if let Ok(preview) = sequence::build(app, &steps) {
            self.preview = Some((job.id, preview));
            self.notice = None;
            self.text.clear();
        }
    }

    fn draw(&mut self, app: &mut App, ui: &mut Ui) {
        let id = ui.make_persistent_id("offline-instruction");
        let focused = ui.memory(|m| m.has_focus(id));
        let popup = Popup::is_any_open(ui.ctx());
        let running = self.job.is_some();
        let action = ui.input(|i| {
            self.keys
                .handle(&i.events, focused, popup || self.clarify, running)
                .action
        });
        let field = TextEdit::multiline(&mut self.text)
            .id(id)
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .hint_text(tr("assistant.local_hint"))
            .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter));
        let response = ui.add_enabled(!running, field);
        if response.changed() {
            self.notice = None;
            self.clarify = false;
        }
        if action == Some(Action::DismissPopup) {
            if popup {
                Popup::close_all(ui.ctx())
            } else {
                self.clarify = false;
            }
        }
        if running {
            if action == Some(Action::CancelRequest)
                || (!focused
                    && ui.input(|i| i.key_pressed(Key::Escape))
                    && !popup
                    && !ui.ctx().egui_wants_keyboard_input())
            {
                if let Some(job) = &self.job {
                    app.assistant_requests.cancel(job.id);
                }
            }
            ui.label(tr("assistant.parsing"));
        }
        request_controls(
            self.job.as_ref().map(|job| job.id),
            &mut app.assistant_requests,
            ui,
        );
        if running {
            self.poll(app);
            if self.job.is_none() {
                ui.ctx().request_repaint();
            }
        } else if ui
            .add_enabled(
                !self.text.trim().is_empty() && !app.selection.is_empty(),
                Ib::new("assistant.preview_btn"),
            )
            .clicked()
            || (action == Some(Action::Submit) && !popup)
        {
            self.start(app, ui.ctx());
            ui.ctx().request_repaint();
        }
        if self.clarify {
            ui.label(tr("assistant.clarify"));
            if ui
                .add(Ib::with_text(
                    "font_gallery.open",
                    tr("assistant.font_choice"),
                ))
                .clicked()
            {
                self.text = if self.text.contains("缩小") {
                    "字号减少 ".into()
                } else {
                    "字号增加 ".into()
                };
                self.clarify = false;
                self.notice = Some("assistant.percent");
                response.request_focus();
            }
            ui.add_enabled(
                false,
                Ib::with_text("toolbar.ft_scale", tr("assistant.object_unavailable")),
            );
        }
        if let Some(key) = self.notice {
            ui.label(tr(key));
        }
        if self.job.is_some() || self.clarify || !self.text.trim().is_empty() {
            return;
        }
        if let Some((_, preview)) = &self.preview {
            let valid = preview.is_valid(app);
            if !valid {
                ui.label(tr("assistant.stale_changed"));
            }
            for step in &preview.steps {
                match step.intent {
                    Intent::Move { .. } => {
                        ui.label(format!("Δx {:.2} mm   Δy {:.2} mm", step.dx, step.dy))
                    }
                    Intent::ScaleFont { .. } => ui.label(format!(
                        "{:.2} -> {:.2} pt",
                        step.font_before.unwrap_or_default(),
                        step.font_after.unwrap_or_default()
                    )),
                };
            }
            let n = batch::targets_of(&preview.plan_steps).len();
            if ui
                .add_enabled(
                    valid,
                    Ib::with_text(
                        "assistant.preview_apply",
                        tr("assistant.preview_apply").replace("{n}", &n.to_string()),
                    ),
                )
                .clicked()
            {
                if let Some((id, p)) = self.preview.take() {
                    self.notice = Some(if sequence::apply(app, p, id.0).is_ok() {
                        self.applied = Some(SelectionSnapshot::take(app));
                        "assistant.applied"
                    } else {
                        "assistant.check_instruction"
                    });
                }
            } else if ui.add(Ib::new("assistant.preview_cancel")).clicked() {
                self.preview = None;
                self.applied = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::{geometry::Rect, ShapeKind};

    #[test]
    fn queued_preview_requires_a_live_request_and_unchanged_selection() {
        for mode in 0..3 {
            let mut app = App::headless();
            let shape = app
                .new_shape(ShapeKind::Rect {
                    rect: Rect::new(10.0, 10.0, 40.0, 30.0),
                    radius: 0.0,
                    corners: None,
                })
                .expect("rectangle");
            app.select(vec![shape]);
            let revision = app.engine.revision();
            let undo = app.engine.undo_len();
            let mut panel = Panel::default();
            let context = PlanContext::take(&app, "offline-panel");
            let id = app
                .assistant_requests
                .begin(&context, app.engine.instance());
            let (tx, result) = mpsc::channel();
            panel.job = Some(Job {
                id,
                target: SelectionSnapshot::take(&app),
                continuing: false,
                result,
            });
            match mode {
                1 => {
                    assert!(app.assistant_requests.cancel(id));
                }
                2 => app.selection.clear(),
                _ => {}
            }
            tx.send(intent::parse_all("上移 3 毫米")).unwrap();
            panel.poll(&mut app);
            assert_eq!(panel.preview.is_some(), mode == 0);
            assert!(!app.assistant_requests.is_pending(id));
            assert_eq!(app.engine.revision(), revision);
            assert_eq!(app.engine.undo_len(), undo);
            if let Some((id, preview)) = panel.preview.take() {
                assert_eq!(sequence::apply(&mut app, preview, id.0).unwrap(), 1);
                assert_eq!(app.engine.undo_len(), undo + 1);
            }
        }
    }
}
