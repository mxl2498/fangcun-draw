//! Requests and cancellation (B07).
//!
//! A model request is bound to the drawing instance, session, page and
//! revision it was sent for. Pressing stop cancels it; switching or
//! closing the document cancels every pending request. When an answer
//! arrives late it is accepted only if its request is still pending and
//! the drawing has not changed since it was sent; otherwise it is
//! refused and the canvas is left exactly as it was.

use crate::app::App;
use crate::assistant::batch::{self, BatchError};
use crate::assistant::protocol::{self, PlanContext, PlanError};
use crate::assistant::snapshot::SelectionSnapshot;

/// How many finished request ids the tracker remembers, so a duplicate
/// late answer is told apart from an unknown one.
const SETTLED_KEEP: usize = 64;

/// One request's identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RequestId(pub u64);

/// Why a late answer was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RejectReason {
    /// No request with this id was issued, or it is long forgotten.
    Unknown,
    /// The request was stopped, or the document changed, before the
    /// answer came.
    Cancelled,
    /// The answer is for another drawing.
    WrongDocument,
    /// The answer is for another session.
    WrongSession,
    /// The answer is for another page.
    WrongPage,
    /// The drawing changed since the request was sent.
    StaleRevision,
    /// The answer was already accepted once.
    AlreadySettled,
}

/// A request waiting for its answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingRequest {
    pub id: RequestId,
    pub instance: u64,
    pub session: String,
    pub page: String,
    pub revision: u64,
}

/// Tracks pending model requests and their cancellation (B07).
#[derive(Debug, Clone, Default)]
pub struct RequestTracker {
    next: u64,
    pending: Vec<PendingRequest>,
    cancelled: Vec<RequestId>,
    settled: Vec<RequestId>,
}

impl RequestTracker {
    /// Start a request bound to the drawing and plan context it is sent
    /// for.
    pub fn begin(&mut self, ctx: &PlanContext, instance: u64) -> RequestId {
        self.next += 1;
        let id = RequestId(self.next);
        self.pending.push(PendingRequest {
            id,
            instance,
            session: ctx.session.clone(),
            page: ctx.page.clone(),
            revision: ctx.revision,
        });
        id
    }

    /// Stop one request (the Stop button). Returns whether it was still
    /// pending.
    pub fn cancel(&mut self, id: RequestId) -> bool {
        let Some(pos) = self.pending.iter().position(|r| r.id == id) else {
            return false;
        };
        self.pending.remove(pos);
        remember(&mut self.cancelled, id);
        true
    }

    /// Stop every pending request (switching or closing the document).
    pub fn cancel_all(&mut self) {
        for request in self.pending.drain(..) {
            remember(&mut self.cancelled, request.id);
        }
    }

    /// Whether `id` is still waiting for its answer.
    pub fn is_pending(&self, id: RequestId) -> bool {
        self.pending.iter().any(|r| r.id == id)
    }

    /// The requests still waiting for an answer.
    pub fn pending(&self) -> &[PendingRequest] {
        &self.pending
    }

    /// Accept the answer for `id` if it still belongs to this drawing
    /// state; a refused answer leaves the tracker unchanged.
    pub fn accept(
        &mut self,
        id: RequestId,
        ctx: &PlanContext,
        instance: u64,
    ) -> Result<(), RejectReason> {
        let Some(pos) = self.pending.iter().position(|r| r.id == id) else {
            if self.settled.contains(&id) {
                return Err(RejectReason::AlreadySettled);
            }
            if self.cancelled.contains(&id) {
                return Err(RejectReason::Cancelled);
            }
            return Err(RejectReason::Unknown);
        };
        let request = &self.pending[pos];
        if request.instance != instance {
            return Err(RejectReason::WrongDocument);
        }
        if request.session != ctx.session {
            return Err(RejectReason::WrongSession);
        }
        if request.page != ctx.page {
            return Err(RejectReason::WrongPage);
        }
        if request.revision != ctx.revision {
            return Err(RejectReason::StaleRevision);
        }
        self.pending.remove(pos);
        remember(&mut self.settled, id);
        Ok(())
    }
}

fn remember(list: &mut Vec<RequestId>, id: RequestId) {
    list.push(id);
    if list.len() > SETTLED_KEEP {
        list.remove(0);
    }
}

/// What happened to a late model answer.
#[derive(Debug, Clone, PartialEq)]
pub enum AnswerOutcome {
    /// The answer was still live and its plan ran as one batch.
    Applied { steps: usize },
    /// The answer was late, stopped or for another drawing state; the
    /// canvas was not touched.
    Rejected(RejectReason),
    /// The answer was live but its plan did not pass the protocol checks.
    InvalidPlan(PlanError),
    /// The answer was live but the batch refused to run.
    BatchFailed(BatchError),
}

/// Apply a model answer only when its request is still live and the
/// drawing has not changed since it was sent; otherwise the canvas is
/// left exactly as it was.
pub fn apply_answer(
    app: &mut App,
    id: RequestId,
    session: &str,
    plan_id: u64,
    plan_json: &str,
) -> AnswerOutcome {
    let ctx = PlanContext::take(app, session);
    let instance = app.engine.instance();
    if let Err(reason) = app.assistant_requests.accept(id, &ctx, instance) {
        return AnswerOutcome::Rejected(reason);
    }
    let bound = match protocol::validate(plan_json, &ctx) {
        Ok(bound) => bound,
        Err(error) => return AnswerOutcome::InvalidPlan(error),
    };
    let snapshot = SelectionSnapshot::take(app);
    let plan = match bound.into_plan(plan_id, snapshot) {
        Ok(plan) => plan,
        Err(error) => return AnswerOutcome::BatchFailed(error),
    };
    match batch::execute(app, &plan) {
        Ok(steps) => AnswerOutcome::Applied { steps },
        Err(error) => AnswerOutcome::BatchFailed(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Vec2;
    use tracedraw_core::{Rect, ShapeId, ShapeKind};

    fn rect(app: &mut App) -> ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(10.0, 10.0, 40.0, 30.0),
            radius: 0.0,
            corners: None,
        })
        .expect("a shape")
    }

    fn plan_json(ctx: &PlanContext, selection: &str) -> String {
        format!(
            r#"{{"schema":1,"plan":"p1","session":"{}","page":"{}","revision":{},"selection":{},"scope":"selection","steps":[{{"op":"move","ids":{},"dx_mm":2,"dy_mm":0}}]}}"#,
            ctx.session, ctx.page, ctx.revision, selection, selection
        )
    }

    fn bounds(app: &App, id: ShapeId) -> Rect {
        app.doc().shape_on_page(id).expect("shape").bounds()
    }

    fn begin(app: &mut App, session: &str) -> (RequestId, PlanContext) {
        let ctx = PlanContext::take(app, session);
        let instance = app.engine.instance();
        let id = app.assistant_requests.begin(&ctx, instance);
        (id, ctx)
    }

    /// A live answer applies once; a duplicate late answer is refused and
    /// changes nothing.
    #[test]
    fn a_live_answer_applies_once_and_a_duplicate_is_refused() {
        let mut app = App::headless();
        let shape = rect(&mut app);
        app.select(vec![shape]);
        let (id, ctx) = begin(&mut app, "d2");
        let before = bounds(&app, shape);
        let json = plan_json(&ctx, r#"["r1"]"#);
        assert_eq!(
            apply_answer(&mut app, id, "d2", 1, &json),
            AnswerOutcome::Applied { steps: 1 }
        );
        let after = bounds(&app, shape);
        assert!((after.x0 - before.x0 - 2.0).abs() < 0.01, "moved by 2 mm");
        let revision = app.engine.revision();
        assert_eq!(
            apply_answer(&mut app, id, "d2", 1, &json),
            AnswerOutcome::Rejected(RejectReason::AlreadySettled)
        );
        assert_eq!(app.engine.revision(), revision);
        assert!((bounds(&app, shape).x0 - after.x0).abs() < 0.01);
    }

    /// Pressing stop cancels the request: its late answer cannot change
    /// the canvas.
    #[test]
    fn stop_cancels_the_request_and_its_late_answer_changes_nothing() {
        let mut app = App::headless();
        let shape = rect(&mut app);
        app.select(vec![shape]);
        let (id, ctx) = begin(&mut app, "d2");
        assert!(app.assistant_requests.cancel(id));
        let before = bounds(&app, shape);
        let revision = app.engine.revision();
        let json = plan_json(&ctx, r#"["r1"]"#);
        assert_eq!(
            apply_answer(&mut app, id, "d2", 1, &json),
            AnswerOutcome::Rejected(RejectReason::Cancelled)
        );
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(bounds(&app, shape), before);
    }

    /// Switching to another document cancels every pending request; the
    /// late answer for the old drawing cannot touch the new one.
    #[test]
    fn switching_documents_cancels_pending_requests() {
        let mut app = App::headless();
        let shape = rect(&mut app);
        app.select(vec![shape]);
        let (id, ctx) = begin(&mut app, "d2");
        app.new_document();
        assert!(!app.assistant_requests.is_pending(id));
        let json = plan_json(&ctx, r#"["r1"]"#);
        assert_eq!(
            apply_answer(&mut app, id, "d2", 1, &json),
            AnswerOutcome::Rejected(RejectReason::Cancelled)
        );
        assert_eq!(app.engine.revision(), 0, "the new document is untouched");
    }

    /// Editing after the request was sent makes the late answer stale.
    #[test]
    fn an_edit_after_sending_makes_the_late_answer_stale() {
        let mut app = App::headless();
        let shape = rect(&mut app);
        app.select(vec![shape]);
        let (id, ctx) = begin(&mut app, "d2");
        let json = plan_json(&ctx, r#"["r1"]"#);
        app.nudge(Vec2::new(2.0, 0.0));
        let moved = bounds(&app, shape);
        let revision = app.engine.revision();
        assert_eq!(
            apply_answer(&mut app, id, "d2", 1, &json),
            AnswerOutcome::Rejected(RejectReason::StaleRevision)
        );
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(bounds(&app, shape), moved);
    }

    /// Answers for another session, page, drawing or an unknown request
    /// are refused and the request stays pending.
    #[test]
    fn answers_for_another_session_page_or_drawing_are_refused() {
        let mut app = App::headless();
        let shape = rect(&mut app);
        app.select(vec![shape]);
        let ctx = PlanContext::take(&app, "d2");
        let instance = app.engine.instance();
        let id = app.assistant_requests.begin(&ctx, instance);

        let mut other = ctx.clone();
        other.session = "d9".to_string();
        assert_eq!(
            app.assistant_requests.accept(id, &other, instance),
            Err(RejectReason::WrongSession)
        );
        let mut other = ctx.clone();
        other.page = "pg2".to_string();
        assert_eq!(
            app.assistant_requests.accept(id, &other, instance),
            Err(RejectReason::WrongPage)
        );
        let mut other = ctx.clone();
        other.revision += 1;
        assert_eq!(
            app.assistant_requests.accept(id, &other, instance),
            Err(RejectReason::StaleRevision)
        );
        assert_eq!(
            app.assistant_requests.accept(id, &ctx, instance.wrapping_add(1)),
            Err(RejectReason::WrongDocument)
        );
        assert!(app.assistant_requests.is_pending(id));
        assert_eq!(
            app.assistant_requests.accept(RequestId(999), &ctx, instance),
            Err(RejectReason::Unknown)
        );
    }

    /// Stopping everything (closing the document) cancels each pending
    /// request.
    #[test]
    fn cancel_all_stops_every_pending_request() {
        let mut app = App::headless();
        let shape = rect(&mut app);
        app.select(vec![shape]);
        let ctx = PlanContext::take(&app, "d2");
        let instance = app.engine.instance();
        let first = app.assistant_requests.begin(&ctx, instance);
        let second = app.assistant_requests.begin(&ctx, instance);
        assert_eq!(app.assistant_requests.pending().len(), 2);
        app.assistant_requests.cancel_all();
        assert!(app.assistant_requests.pending().is_empty());
        assert_eq!(
            app.assistant_requests.accept(first, &ctx, instance),
            Err(RejectReason::Cancelled)
        );
        assert_eq!(
            app.assistant_requests.accept(second, &ctx, instance),
            Err(RejectReason::Cancelled)
        );
    }

    /// A live but invalid answer is refused and the canvas is untouched.
    #[test]
    fn a_live_but_invalid_answer_leaves_the_canvas_untouched() {
        let mut app = App::headless();
        let shape = rect(&mut app);
        app.select(vec![shape]);
        let (id, ctx) = begin(&mut app, "d2");
        let before = bounds(&app, shape);
        let revision = app.engine.revision();
        let empty = format!(
            r#"{{"schema":1,"plan":"p1","session":"{}","page":"{}","revision":{},"selection":["r1"],"scope":"selection","steps":[]}}"#,
            ctx.session, ctx.page, ctx.revision
        );
        assert!(matches!(
            apply_answer(&mut app, id, "d2", 1, &empty),
            AnswerOutcome::InvalidPlan(_)
        ));
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(bounds(&app, shape), before);
    }
}
