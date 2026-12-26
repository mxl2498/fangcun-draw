//! Model planning execution (Q07).
//!
//! The model reads a minimal, allowlisted summary of the drawing and
//! answers with a bounded multi-step plan, which the host checks before
//! anything may run (spec: 模型可多轮读取工具结果并补全计划；每轮最多 20 步、
//! 每单最多 6 轮推理，重复相同无进展动作两次即停；默认只改选区，绝不因空
//! 选区自动扩大范围):
//! - [`run`] builds the summary and prompts through `outbound`
//!   ([`preview_outbound`](crate::assistant::outbound::preview_outbound)),
//!   sends it only when the B05 send gate allows it
//!   ([`may_send`](crate::assistant::outbound::may_send)), and asks the
//!   provider for a plan ([`ProviderClient::request_plan`](crate::assistant::provider::ProviderClient::request_plan),
//!   Q04): tool calls when the connection offers tools, a plain JSON
//!   answer otherwise;
//! - every proposed plan goes through the B03 validator
//!   ([`PlanSpec::bind`]) and the A06 guard ([`guard::check_ids`]): an
//!   alias outside the allowed scope or not offered by the host, a
//!   changed revision or selection, an unsupported operation, a
//!   non-text font scale, more than [`MAX_STEPS_PER_ROUND`] steps or
//!   more than [`MAX_PLAN_TARGETS`] targets, a locked, hidden or
//!   read-only target, or a page-scoped plan without permission are all
//!   refused — never truncated and never widened;
//! - a refused plan goes no further: the reason (without document text,
//!   names or the key) is sent back to the model so it can correct the
//!   plan, up to [`MAX_ROUNDS`] rounds in one order; the same refused
//!   plan twice in a row, or the same unusable answer twice, stops at
//!   once ([`StopReason::RepeatedNoProgress`]);
//! - the loop never applies anything. A plan that passes is returned as
//!   a [`BoundPlan`] ready for the existing `batch` confirmation and
//!   single-undo execution.

use crate::app::App;
use crate::assistant::batch::{MAX_STEPS, MAX_TARGETS};
use crate::assistant::guard::{self, GuardPolicy};
use crate::assistant::outbound::{
    may_send, preview_outbound, OutboundError, SendPolicy, SendRefusal,
};
use crate::assistant::protocol::{BoundPlan, PlanContext, PlanError, PlanScope, PlanSpec};
use crate::assistant::provider::{
    PlanReply, Prompt, ProviderClient, ProviderConfig, ProviderError, Secret, Transport,
};
use tracedraw_core::ShapeId;

/// The most reasoning rounds one order may spend (spec: 每单最多 6 轮推理).
pub const MAX_ROUNDS: usize = 6;
/// The most steps a plan proposed in one round may hold (spec: 每轮最多 20 步).
pub const MAX_STEPS_PER_ROUND: usize = MAX_STEPS;
/// The most distinct targets a plan may touch (spec: 最多 200 个目标).
pub const MAX_PLAN_TARGETS: usize = MAX_TARGETS;
/// The same no-progress action this many times in a row stops the loop
/// (spec: 重复相同无进展动作两次即停).
pub const MAX_REPEATED_NO_PROGRESS: usize = 2;

/// Why a proposed plan was refused before anything could run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefusalReason {
    /// The answer was not a usable plan: malformed reply, unknown field
    /// or operation, a non-finite or out-of-range number, or over the
    /// step or target limit.
    UnusableAnswer,
    /// The plan parsed but the host refused it (binding, scope, revision,
    /// selection, unsupported target, ...).
    InvalidPlan(PlanError),
    /// The plan asked for the page scope while only the selection was
    /// allowed.
    ScopeNotAllowed(PlanScope),
    /// The A06 guard blocks one of the plan's targets (locked, hidden,
    /// locked layer, read-only source, ...).
    Blocked,
}

impl RefusalReason {
    /// A short instruction back to the model, and a stable label for
    /// tests. It never carries document text, object names or the key.
    pub fn hint(&self) -> String {
        match self {
            RefusalReason::UnusableAnswer => {
                "回答无法解析为有效的 schema 1 计划（可能包含不支持的操作、未知字段或超出步数/目标上限）"
                    .to_string()
            }
            RefusalReason::InvalidPlan(error) => plan_error_hint(error),
            RefusalReason::ScopeNotAllowed(_) => {
                "未授权整页范围时只能提交 selection 范围的计划".to_string()
            }
            RefusalReason::Blocked => {
                "计划目标中有不可编辑的对象（锁定、隐藏、锁定图层或只读文件）".to_string()
            }
        }
    }
}

/// One plan attempt the host refused, for the panel and for tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// 1-based round the refusal belongs to.
    pub round: usize,
    pub reason: RefusalReason,
}

/// Why the loop stopped without a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// The [`MAX_ROUNDS`] budget ran out before a plan passed.
    MaxRounds,
    /// The model repeated the same no-progress answer twice in a row.
    RepeatedNoProgress,
}

/// What a planner run produced. Nothing has been applied in any case.
#[derive(Debug, Clone, PartialEq)]
pub enum PlanOutcome {
    /// A plan passed the protocol and host checks; the host may show it
    /// for confirmation and then hand it to `batch::execute`.
    Ready(Box<BoundPlan>),
    /// The model answered with text instead of a plan (for example a
    /// question for the user).
    Advice(String),
    /// The loop stopped without a usable plan.
    Stopped(StopReason),
}

/// The result of asking the model for a plan.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanRun {
    pub outcome: PlanOutcome,
    /// How many model rounds were used.
    pub rounds: usize,
    /// Every refused attempt, in order.
    pub refusals: Vec<Refusal>,
}

/// Why the planner could not ask for a plan at all.
#[derive(Debug)]
pub enum PlanRunError {
    /// Nothing to describe (empty instruction or nothing to describe).
    Outbound(OutboundError),
    /// The B05 send gate refused the request (offline, or this preview
    /// still needs the user's confirmation).
    SendRefused(SendRefusal),
    /// The A06 guard blocks the current selection.
    Blocked,
    /// The provider failed (transport, status, timeout, ...). A timeout
    /// is never retried automatically.
    Provider(ProviderError),
}

/// Ask the model for a plan for `instruction` on the current selection,
/// reading the drawing summary through the B05 outbound preview.
///
/// `confirmed` is true only after the user has seen what would be sent
/// and agreed to the extra fields the preview lists. The loop is bounded
/// by [`MAX_ROUNDS`], [`MAX_STEPS_PER_ROUND`] and [`MAX_PLAN_TARGETS`];
/// nothing is applied here.
pub fn run<T: Transport>(
    app: &App,
    client: &ProviderClient<T>,
    config: &ProviderConfig,
    secret: &Secret,
    session: &str,
    instruction: &str,
    policy: &SendPolicy,
    confirmed: bool,
) -> Result<PlanRun, PlanRunError> {
    let preview = preview_outbound(app, session, instruction, policy)
        .map_err(PlanRunError::Outbound)?;
    may_send(policy, &preview, confirmed).map_err(PlanRunError::SendRefused)?;
    if !guard::check_app(app, &GuardPolicy::default()).can_apply() {
        return Err(PlanRunError::Blocked);
    }
    let ctx = PlanContext::take(app, session);

    let mut refusals: Vec<Refusal> = Vec::new();
    let mut last_signature: Option<String> = None;
    let mut repeated = 0usize;

    for round in 1..=MAX_ROUNDS {
        let prompt = prompt_for_round(&preview.prompt, refusals.last());
        let (signature, refusal) = match client.request_plan(config, secret, &prompt) {
            Ok(PlanReply::Plan(spec)) => {
                let signature = format!("plan:{:?}", spec);
                match check_plan(&spec, &ctx, app, policy) {
                    Ok(bound) => {
                        return Ok(PlanRun {
                            outcome: PlanOutcome::Ready(Box::new(bound)),
                            rounds: round,
                            refusals,
                        });
                    }
                    Err(reason) => (format!("{signature}=>{reason:?}"), reason),
                }
            }
            Ok(PlanReply::Advice(text)) => {
                if looks_like_plan_json(&text) {
                    ("unusable".to_string(), RefusalReason::UnusableAnswer)
                } else {
                    return Ok(PlanRun {
                        outcome: PlanOutcome::Advice(text),
                        rounds: round,
                        refusals,
                    });
                }
            }
            Err(ProviderError::BadResponse) => {
                ("unusable".to_string(), RefusalReason::UnusableAnswer)
            }
            Err(error) => return Err(PlanRunError::Provider(error)),
        };

        if last_signature.as_deref() == Some(signature.as_str()) {
            repeated += 1;
        } else {
            last_signature = Some(signature);
            repeated = 1;
        }
        refusals.push(Refusal { round, reason: refusal });
        if repeated >= MAX_REPEATED_NO_PROGRESS {
            return Ok(PlanRun {
                outcome: PlanOutcome::Stopped(StopReason::RepeatedNoProgress),
                rounds: round,
                refusals,
            });
        }
        if round == MAX_ROUNDS {
            return Ok(PlanRun {
                outcome: PlanOutcome::Stopped(StopReason::MaxRounds),
                rounds: round,
                refusals,
            });
        }
    }
    Ok(PlanRun {
        outcome: PlanOutcome::Stopped(StopReason::MaxRounds),
        rounds: MAX_ROUNDS,
        refusals,
    })
}

/// Check one proposed plan against the protocol, the scope policy and
/// the A06 guard; nothing is applied.
fn check_plan(
    spec: &PlanSpec,
    ctx: &PlanContext,
    app: &App,
    policy: &SendPolicy,
) -> Result<BoundPlan, RefusalReason> {
    if spec.scope == PlanScope::Page && !policy.include_page {
        return Err(RefusalReason::ScopeNotAllowed(spec.scope));
    }
    let bound = spec.bind(ctx).map_err(RefusalReason::InvalidPlan)?;
    let targets: Vec<ShapeId> = bound.target_ids().into_iter().collect();
    let report = guard::check_ids(app, &targets, &GuardPolicy::default());
    if !report.can_apply() {
        return Err(RefusalReason::Blocked);
    }
    Ok(bound)
}

/// The prompt for one round: the same summary, with the last refusal
/// appended to the system text so the model can correct its plan. The
/// refusal text holds no document content or key.
fn prompt_for_round(base: &Prompt, last: Option<&Refusal>) -> Prompt {
    let mut prompt = base.clone();
    if let Some(refusal) = last {
        let system = prompt.system.get_or_insert_with(String::new);
        system.push_str("\n\n上一次提交的计划被拒绝：");
        system.push_str(&refusal.reason.hint());
        system.push_str("。请修正后重新提交一个完整计划。");
    }
    prompt
}

/// Whether answer text is a plan attempt (JSON or a fenced JSON block)
/// rather than prose advice. With tools off, a plan that fails the
/// protocol comes back as text; it is a refused plan, not advice.
fn looks_like_plan_json(text: &str) -> bool {
    let head = text.trim_start();
    head.starts_with('{') || head.starts_with('[') || head.starts_with("```")
}

fn plan_error_hint(error: &PlanError) -> String {
    match error {
        PlanError::TargetOutOfScope(alias) => format!("目标 {alias} 不在允许范围内"),
        PlanError::UnknownTarget(alias) => format!("目标 {alias} 不存在"),
        PlanError::UnsupportedTarget(alias) => {
            format!("目标 {alias} 不支持该操作（只有文字可以改字号）")
        }
        PlanError::UnsupportedOp(op) => format!("不支持的操作：{op}"),
        PlanError::TooManySteps => format!("步骤超过 {MAX_STEPS_PER_ROUND} 步上限"),
        PlanError::TooManyTargets => format!("目标超过 {MAX_PLAN_TARGETS} 个上限"),
        PlanError::NoSteps => "计划没有步骤".to_string(),
        PlanError::WrongSession => "会话号不匹配".to_string(),
        PlanError::WrongPage => "页码不匹配".to_string(),
        PlanError::StaleRevision => "修订号已变化".to_string(),
        PlanError::SelectionMismatch => "选区与当前选区不一致".to_string(),
        PlanError::UnsupportedSchema => "schema 版本不支持".to_string(),
        PlanError::EmptyTargets => "某一步没有目标".to_string(),
        PlanError::DuplicateTarget(alias) => format!("目标重复：{alias}"),
        PlanError::ZeroMove => "移动距离不能为 0".to_string(),
        PlanError::InvalidFactor => "字号倍率无效".to_string(),
        _ => "计划不符合协议".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::batch;
    use crate::assistant::provider::ProviderProtocol::{self, ChatCompletions, Responses};
    use crate::assistant::provider::{RecordedResponse, ReplayTransport};
    use crate::assistant::snapshot::SelectionSnapshot;
    use serde_json::{json, Value};
    use tracedraw_core::document::ShapeKind;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::{Command, Point, TextSpan};

    const KEY: &str = "offline-planner-key";

    fn app_with_title_and_rect() -> (App, ShapeId, ShapeId) {
        let mut app = App::headless();
        let title = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("标题", "Arial", 24.0)],
                origin: Point::new(30.0, 40.0),
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            })
            .expect("a title");
        let rect = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a rectangle");
        app.select(vec![title]);
        (app, title, rect)
    }

    fn config(protocol: ProviderProtocol, tools: bool) -> ProviderConfig {
        let mut cfg = ProviderConfig {
            name: "offline".into(),
            base_url: "https://api.example.com/v1".into(),
            protocol,
            model: "gpt-test".into(),
            key_ref: "env:FANGCUN_TEST_KEY".into(),
            timeout_secs: 30,
            max_concurrency: 1,
            cost_limit: None,
            capabilities: Default::default(),
        };
        cfg.capabilities.tools = tools;
        cfg
    }

    fn online() -> SendPolicy {
        SendPolicy {
            online: true,
            include_text: false,
            include_page: false,
        }
    }

    fn ok(body: Value) -> RecordedResponse {
        RecordedResponse {
            status: 200,
            body: body.to_string(),
            retry_after: None,
        }
    }

    fn text_frame(protocol: ProviderProtocol, content: &str) -> RecordedResponse {
        ok(match protocol {
            ChatCompletions => json!({"choices":[{"message":{"role":"assistant","content":content}}]}),
            Responses => json!({"output":[{"type":"message","role":"assistant",
                "content":[{"type":"output_text","text":content}]}]}),
        })
    }

    fn call_frame(protocol: ProviderProtocol, plan: &str) -> RecordedResponse {
        ok(match protocol {
            ChatCompletions => json!({"choices":[{"message":{"role":"assistant","tool_calls":[{
                "id":"call_A","type":"function","function":{"name":"submit_plan","arguments":plan}
            }]}}]}),
            Responses => json!({"id":"resp_B","output":[{"type":"function_call","id":"fc_C",
                "call_id":"call_A","name":"submit_plan","arguments":plan}]}),
        })
    }

    fn plan_json(
        session: &str,
        page: &str,
        revision: u64,
        selection: &[&str],
        scope: &str,
        steps: Value,
    ) -> String {
        json!({
            "schema": 1,
            "plan": "p17",
            "session": session,
            "page": page,
            "revision": revision,
            "selection": selection,
            "scope": scope,
            "steps": steps,
        })
        .to_string()
    }

    fn move_steps(ids: &[&str], dy: f64) -> Value {
        json!([{"op": "move", "ids": ids, "dx_mm": 0.0, "dy_mm": dy}])
    }

    /// A plan read from the summary passes both protocols with tools on,
    /// is returned bound to the real object, and nothing is applied yet.
    #[test]
    fn a_summary_and_a_tool_plan_are_accepted_for_both_protocols() {
        for protocol in [ChatCompletions, Responses] {
            let (mut app, title, _rect) = app_with_title_and_rect();
            app.file = Some(std::path::PathBuf::from("customer-secret-name.cdr"));
            let ctx = PlanContext::take(&app, "d2");
            let plan = plan_json(
                "d2",
                &ctx.page,
                ctx.revision,
                &["t1"],
                "selection",
                move_steps(&["t1"], -3.0),
            );
            let client = ProviderClient::new(ReplayTransport::new(vec![
                call_frame(protocol, &plan),
                text_frame(protocol, "done"),
            ]));
            let result = run(
                &app,
                &client,
                &config(protocol, true),
                &Secret::new(KEY),
                "d2",
                "把标题上移 3 毫米",
                &online(),
                false,
            )
            .expect("a run");
            assert_eq!(result.rounds, 1);
            assert!(result.refusals.is_empty());
            let PlanOutcome::Ready(bound) = result.outcome else {
                panic!("a bound plan was expected");
            };
            assert_eq!(
                bound.target_ids().into_iter().collect::<Vec<_>>(),
                vec![title]
            );
            assert_eq!(bound.steps().len(), 1);

            let sent = client.transport().sent();
            assert_eq!(sent.len(), 2, "one plan round and its acknowledgement");
            let body = &sent[0].body;
            assert!(body.contains("t1"), "the alias is in the summary");
            assert!(body.contains("bounds_mm"), "the summary has the bounds");
            assert!(!body.contains(KEY), "the key never reaches the request");
            assert!(
                !body.contains("customer-secret-name"),
                "the document path never reaches the request"
            );
        }
    }

    /// Without tools the same plan is read from plain JSON.
    #[test]
    fn a_plain_json_answer_works_without_tools() {
        let (app, title, _rect) = app_with_title_and_rect();
        let ctx = PlanContext::take(&app, "d2");
        let plan = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            &["t1"],
            "selection",
            move_steps(&["t1"], -3.0),
        );
        let client = ProviderClient::new(ReplayTransport::new(vec![text_frame(
            ChatCompletions,
            &plan,
        )]));
        let result = run(
            &app,
            &client,
            &config(ChatCompletions, false),
            &Secret::new(KEY),
            "d2",
            "上移 3 毫米",
            &online(),
            false,
        )
        .expect("a run");
        let PlanOutcome::Ready(bound) = result.outcome else {
            panic!("a bound plan was expected");
        };
        assert_eq!(
            bound.target_ids().into_iter().collect::<Vec<_>>(),
            vec![title]
        );
        assert_eq!(client.transport().sent().len(), 1);
    }

    /// A plan that reaches outside the selection is refused, the refusal
    /// goes back to the model, and a corrected plan then passes.
    #[test]
    fn an_out_of_scope_target_is_refused_then_a_corrected_plan_is_accepted() {
        let (app, title, _rect) = app_with_title_and_rect();
        let ctx = PlanContext::take(&app, "d2");
        let out_of_scope = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            &["t1"],
            "selection",
            move_steps(&["r1"], -3.0),
        );
        let corrected = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            &["t1"],
            "selection",
            move_steps(&["t1"], -3.0),
        );
        let client = ProviderClient::new(ReplayTransport::new(vec![
            call_frame(ChatCompletions, &out_of_scope),
            text_frame(ChatCompletions, "done"),
            call_frame(ChatCompletions, &corrected),
            text_frame(ChatCompletions, "done"),
        ]));
        let result = run(
            &app,
            &client,
            &config(ChatCompletions, true),
            &Secret::new(KEY),
            "d2",
            "把右边对象上移 3 毫米",
            &online(),
            false,
        )
        .expect("a run");
        assert_eq!(result.rounds, 2);
        assert_eq!(result.refusals.len(), 1);
        assert_eq!(
            result.refusals[0].reason,
            RefusalReason::InvalidPlan(PlanError::TargetOutOfScope("r1".to_string()))
        );
        let PlanOutcome::Ready(bound) = result.outcome else {
            panic!("the corrected plan should pass");
        };
        assert_eq!(
            bound.target_ids().into_iter().collect::<Vec<_>>(),
            vec![title]
        );

        let sent = client.transport().sent();
        assert_eq!(sent.len(), 4);
        assert!(
            sent[2].body.contains("上一次提交的计划被拒绝"),
            "the second round carries the refusal feedback"
        );
        assert!(sent[2].body.contains("r1"), "the model is told the target");
    }

    /// The same refused plan twice in a row stops as repeated no-progress
    /// well before the round budget is spent.
    #[test]
    fn the_same_refused_plan_twice_stops_as_no_progress() {
        let (app, _title, _rect) = app_with_title_and_rect();
        let ctx = PlanContext::take(&app, "d2");
        let out_of_scope = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            &["t1"],
            "selection",
            move_steps(&["r1"], -3.0),
        );
        let client = ProviderClient::new(ReplayTransport::new(vec![
            call_frame(ChatCompletions, &out_of_scope),
            text_frame(ChatCompletions, "done"),
            call_frame(ChatCompletions, &out_of_scope),
            text_frame(ChatCompletions, "done"),
        ]));
        let result = run(
            &app,
            &client,
            &config(ChatCompletions, true),
            &Secret::new(KEY),
            "d2",
            "把右边对象上移 3 毫米",
            &online(),
            false,
        )
        .expect("a run");
        assert_eq!(result.outcome, PlanOutcome::Stopped(StopReason::RepeatedNoProgress));
        assert_eq!(result.rounds, 2);
        assert_eq!(result.refusals.len(), 2);
        assert_eq!(client.transport().sent().len(), 4);
    }

    /// Six different refused plans use the whole round budget and stop.
    #[test]
    fn the_round_limit_stops_after_six_refused_plans() {
        let (app, _title, _rect) = app_with_title_and_rect();
        let ctx = PlanContext::take(&app, "d2");
        let frames: Vec<RecordedResponse> = (1..=MAX_ROUNDS)
            .map(|n| {
                let plan = plan_json(
                    "d2",
                    &ctx.page,
                    ctx.revision,
                    &["t1"],
                    "selection",
                    move_steps(&["r1"], -(n as f64)),
                );
                text_frame(ChatCompletions, &plan)
            })
            .collect();
        let client = ProviderClient::new(ReplayTransport::new(frames));
        let result = run(
            &app,
            &client,
            &config(ChatCompletions, false),
            &Secret::new(KEY),
            "d2",
            "把右边对象上移",
            &online(),
            false,
        )
        .expect("a run");
        assert_eq!(result.outcome, PlanOutcome::Stopped(StopReason::MaxRounds));
        assert_eq!(result.rounds, MAX_ROUNDS);
        assert_eq!(result.refusals.len(), MAX_ROUNDS);
        assert_eq!(client.transport().sent().len(), MAX_ROUNDS);
    }

    /// Over-limit plans are refused, never truncated, and a corrected
    /// plan in the next round passes with its own steps only.
    #[test]
    fn over_limit_plans_are_refused_not_truncated() {
        let (app, title, _rect) = app_with_title_and_rect();
        let ctx = PlanContext::take(&app, "d2");
        let too_many_steps = Value::Array(
            (0..=MAX_STEPS_PER_ROUND)
                .map(|_| json!({"op": "move", "ids": ["t1"], "dx_mm": 1.0, "dy_mm": 0.0}))
                .collect(),
        );
        let aliases: Vec<String> = (1..=MAX_PLAN_TARGETS + 1).map(|n| format!("t{n}")).collect();
        let alias_refs: Vec<&str> = aliases.iter().map(String::as_str).collect();
        let too_many_targets = move_steps(&alias_refs, 1.0);
        for steps in [too_many_steps, too_many_targets] {
            let bad = plan_json(
                "d2",
                &ctx.page,
                ctx.revision,
                &["t1"],
                "selection",
                steps,
            );
            let good = plan_json(
                "d2",
                &ctx.page,
                ctx.revision,
                &["t1"],
                "selection",
                json!([
                    {"op": "move", "ids": ["t1"], "dx_mm": 0.0, "dy_mm": -3.0},
                    {"op": "scale_font", "ids": ["t1"], "factor": 1.2}
                ]),
            );
            let client = ProviderClient::new(ReplayTransport::new(vec![
                call_frame(ChatCompletions, &bad),
                call_frame(ChatCompletions, &good),
                text_frame(ChatCompletions, "done"),
            ]));
            let result = run(
                &app,
                &client,
                &config(ChatCompletions, true),
                &Secret::new(KEY),
                "d2",
                "移动标题并放大字号",
                &online(),
                false,
            )
            .expect("a run");
            assert_eq!(result.rounds, 2);
            assert_eq!(result.refusals.len(), 1);
            assert_eq!(result.refusals[0].reason, RefusalReason::UnusableAnswer);
            let PlanOutcome::Ready(bound) = result.outcome else {
                panic!("the corrected plan should pass");
            };
            assert_eq!(bound.steps().len(), 2, "nothing is added or truncated");
            assert_eq!(
                bound.target_ids().into_iter().collect::<Vec<_>>(),
                vec![title]
            );
            assert_eq!(client.transport().sent().len(), 3);
        }
    }

    /// A locked selection is refused before any request is sent.
    #[test]
    fn a_blocked_selection_never_sends_a_request() {
        let (mut app, title, _rect) = app_with_title_and_rect();
        app.run(Command::SetLocked {
            shapes: vec![title],
            locked: true,
        });
        let client = ProviderClient::new(ReplayTransport::new(vec![]));
        let result = run(
            &app,
            &client,
            &config(ChatCompletions, true),
            &Secret::new(KEY),
            "d2",
            "上移 3 毫米",
            &online(),
            false,
        );
        assert!(matches!(result, Err(PlanRunError::Blocked)));
        assert_eq!(client.transport().sent().len(), 0);
    }

    /// The B05 send gate refuses offline and unconfirmed requests before
    /// anything is sent.
    #[test]
    fn the_send_gate_stops_before_any_request() {
        let (app, _title, _rect) = app_with_title_and_rect();
        let client = ProviderClient::new(ReplayTransport::new(vec![]));
        let offline = SendPolicy::default();
        assert!(matches!(
            run(
                &app,
                &client,
                &config(ChatCompletions, true),
                &Secret::new(KEY),
                "d2",
                "上移 3 毫米",
                &offline,
                false
            ),
            Err(PlanRunError::SendRefused(SendRefusal::Offline))
        ));
        let needs_confirmation = SendPolicy {
            online: true,
            include_text: true,
            include_page: false,
        };
        assert!(matches!(
            run(
                &app,
                &client,
                &config(ChatCompletions, true),
                &Secret::new(KEY),
                "d2",
                "上移 3 毫米",
                &needs_confirmation,
                false
            ),
            Err(PlanRunError::SendRefused(SendRefusal::NeedsConfirmation))
        ));
        assert_eq!(client.transport().sent().len(), 0);
    }

    /// A page-scoped plan needs the page to be allowed, and even then a
    /// locked target on the page is refused; a selection plan on the
    /// editable title passes.
    #[test]
    fn page_scope_needs_permission_and_editable_targets() {
        let (mut app, title, rect) = app_with_title_and_rect();
        let ctx = PlanContext::take(&app, "d2");
        let page_move_rect = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            &["t1"],
            "page",
            move_steps(&["r1"], 1.0),
        );
        let selection_move_title = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            &["t1"],
            "selection",
            move_steps(&["t1"], -3.0),
        );

        // Only the selection is allowed: a page-scoped plan is refused.
        let client = ProviderClient::new(ReplayTransport::new(vec![
            call_frame(ChatCompletions, &page_move_rect),
            text_frame(ChatCompletions, "done"),
            call_frame(ChatCompletions, &selection_move_title),
            text_frame(ChatCompletions, "done"),
        ]));
        let result = run(
            &app,
            &client,
            &config(ChatCompletions, true),
            &Secret::new(KEY),
            "d2",
            "移动右边对象",
            &online(),
            false,
        )
        .expect("a run");
        assert_eq!(result.rounds, 2);
        assert_eq!(
            result.refusals[0].reason,
            RefusalReason::ScopeNotAllowed(PlanScope::Page)
        );
        let PlanOutcome::Ready(bound) = result.outcome else {
            panic!("the selection plan should pass");
        };
        assert_eq!(
            bound.target_ids().into_iter().collect::<Vec<_>>(),
            vec![title]
        );

        // The page is allowed, but the unselected target is locked.
        app.run(Command::SetLocked {
            shapes: vec![rect],
            locked: true,
        });
        let ctx = PlanContext::take(&app, "d2");
        let page_move_rect = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            &["t1"],
            "page",
            move_steps(&["r1"], 1.0),
        );
        let selection_move_title = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            &["t1"],
            "selection",
            move_steps(&["t1"], -3.0),
        );
        let page_policy = SendPolicy {
            online: true,
            include_text: false,
            include_page: true,
        };
        let client = ProviderClient::new(ReplayTransport::new(vec![
            call_frame(ChatCompletions, &page_move_rect),
            text_frame(ChatCompletions, "done"),
            call_frame(ChatCompletions, &selection_move_title),
            text_frame(ChatCompletions, "done"),
        ]));
        let result = run(
            &app,
            &client,
            &config(ChatCompletions, true),
            &Secret::new(KEY),
            "d2",
            "移动右边对象",
            &page_policy,
            true,
        )
        .expect("a run");
        assert_eq!(result.rounds, 2);
        assert_eq!(result.refusals[0].reason, RefusalReason::Blocked);
        let PlanOutcome::Ready(bound) = result.outcome else {
            panic!("the selection plan should still pass");
        };
        assert_eq!(
            bound.target_ids().into_iter().collect::<Vec<_>>(),
            vec![title]
        );
    }

    /// Prose advice from the model is returned as advice, not looped.
    #[test]
    fn advice_is_returned_without_looping() {
        let (app, _title, _rect) = app_with_title_and_rect();
        let client = ProviderClient::new(ReplayTransport::new(vec![text_frame(
            ChatCompletions,
            "请先告诉我要移动多少毫米。",
        )]));
        let result = run(
            &app,
            &client,
            &config(ChatCompletions, true),
            &Secret::new(KEY),
            "d2",
            "移动一下",
            &online(),
            false,
        )
        .expect("a run");
        assert_eq!(
            result.outcome,
            PlanOutcome::Advice("请先告诉我要移动多少毫米。".to_string())
        );
        assert_eq!(result.rounds, 1);
        assert_eq!(client.transport().sent().len(), 1);
    }

    /// A ready plan executes through the existing batch executor as one
    /// undo step; the planner itself never changed the drawing.
    #[test]
    fn a_ready_plan_executes_as_one_undo_step() {
        let (mut app, _title, rect) = app_with_title_and_rect();
        app.select(vec![rect]);
        let ctx = PlanContext::take(&app, "d2");
        let plan = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            &["r1"],
            "selection",
            move_steps(&["r1"], -3.0),
        );
        let client = ProviderClient::new(ReplayTransport::new(vec![text_frame(
            ChatCompletions,
            &plan,
        )]));
        let result = run(
            &app,
            &client,
            &config(ChatCompletions, false),
            &Secret::new(KEY),
            "d2",
            "把矩形上移 3 毫米",
            &online(),
            false,
        )
        .expect("a run");
        let PlanOutcome::Ready(bound) = result.outcome else {
            panic!("a bound plan was expected");
        };
        let before = app.doc().shape_on_page(rect).expect("rect").bounds();
        assert!((before.y0 - 10.0).abs() < 1e-6, "the planner did not move it");

        let snapshot = SelectionSnapshot::take(&app);
        let plan = bound.into_plan(21, snapshot).expect("a batch plan");
        assert_eq!(batch::execute(&mut app, &plan), Ok(1));
        let moved = app.doc().shape_on_page(rect).expect("rect").bounds();
        assert!(
            (moved.y0 - 7.0).abs() < 0.01 && (moved.y1 - 27.0).abs() < 0.01,
            "unexpected bounds {moved:?}"
        );
        app.undo();
        let back = app.doc().shape_on_page(rect).expect("rect").bounds();
        assert!((back.y0 - 10.0).abs() < 0.01, "one undo restores the move");
    }

    /// Several refused plans in a row, each for a different reason, are
    /// kept in order with their round numbers; each round carries only the
    /// latest refusal back to the model and a later correction passes.
    #[test]
    fn multiple_refusals_then_a_corrected_plan_are_reported_in_order() {
        let (app, title, _rect) = app_with_title_and_rect();
        let ctx = PlanContext::take(&app, "d2");
        let out_of_scope = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            &["t1"],
            "selection",
            move_steps(&["r1"], -3.0),
        );
        let stale = plan_json(
            "d2",
            &ctx.page,
            ctx.revision + 1,
            &["t1"],
            "selection",
            move_steps(&["t1"], -3.0),
        );
        let unknown = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            &["t1"],
            "selection",
            move_steps(&["t9"], -3.0),
        );
        let corrected = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            &["t1"],
            "selection",
            move_steps(&["t1"], -3.0),
        );
        let client = ProviderClient::new(ReplayTransport::new(vec![
            call_frame(ChatCompletions, &out_of_scope),
            text_frame(ChatCompletions, "done"),
            call_frame(ChatCompletions, &stale),
            text_frame(ChatCompletions, "done"),
            call_frame(ChatCompletions, &unknown),
            text_frame(ChatCompletions, "done"),
            call_frame(ChatCompletions, &corrected),
            text_frame(ChatCompletions, "done"),
        ]));
        let result = run(
            &app,
            &client,
            &config(ChatCompletions, true),
            &Secret::new(KEY),
            "d2",
            "把标题上移 3 毫米",
            &online(),
            false,
        )
        .expect("a run");
        assert_eq!(result.rounds, 4);
        assert_eq!(result.refusals.len(), 3);
        assert_eq!(result.refusals[0].round, 1);
        assert_eq!(
            result.refusals[0].reason,
            RefusalReason::InvalidPlan(PlanError::TargetOutOfScope("r1".to_string()))
        );
        assert_eq!(result.refusals[1].round, 2);
        assert_eq!(
            result.refusals[1].reason,
            RefusalReason::InvalidPlan(PlanError::StaleRevision)
        );
        assert_eq!(result.refusals[2].round, 3);
        assert_eq!(
            result.refusals[2].reason,
            RefusalReason::InvalidPlan(PlanError::UnknownTarget("t9".to_string()))
        );
        let PlanOutcome::Ready(bound) = result.outcome else {
            panic!("the fourth plan should pass");
        };
        assert_eq!(
            bound.target_ids().into_iter().collect::<Vec<_>>(),
            vec![title]
        );
        let sent = client.transport().sent();
        assert_eq!(sent.len(), 8);
        assert!(sent[2].body.contains("目标 r1 不在允许范围内"));
        assert!(sent[4].body.contains("修订号已变化"));
        assert!(sent[6].body.contains("目标 t9 不存在"));
        assert!(
            !sent[6].body.contains("目标 r1 不在允许范围内"),
            "only the latest refusal is sent back to the model"
        );
    }

    /// Only the same refused answer twice in a row stops the loop: two
    /// refused plans alternating use every round and stop at the limit.
    #[test]
    fn alternating_refusals_do_not_count_as_repeated_no_progress() {
        let (app, _title, _rect) = app_with_title_and_rect();
        let ctx = PlanContext::take(&app, "d2");
        let plan_a = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            &["t1"],
            "selection",
            move_steps(&["r1"], -1.0),
        );
        let plan_b = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            &["t1"],
            "selection",
            move_steps(&["r1"], -2.0),
        );
        let frames: Vec<RecordedResponse> = (0..MAX_ROUNDS)
            .map(|index| {
                let plan = if index % 2 == 0 { &plan_a } else { &plan_b };
                text_frame(ChatCompletions, plan)
            })
            .collect();
        let client = ProviderClient::new(ReplayTransport::new(frames));
        let result = run(
            &app,
            &client,
            &config(ChatCompletions, false),
            &Secret::new(KEY),
            "d2",
            "把右边对象上移",
            &online(),
            false,
        )
        .expect("a run");
        assert_eq!(result.outcome, PlanOutcome::Stopped(StopReason::MaxRounds));
        assert_eq!(result.rounds, MAX_ROUNDS);
        assert_eq!(result.refusals.len(), MAX_ROUNDS);
        for (index, refusal) in result.refusals.iter().enumerate() {
            assert_eq!(refusal.round, index + 1);
            assert_eq!(
                refusal.reason,
                RefusalReason::InvalidPlan(PlanError::TargetOutOfScope("r1".to_string()))
            );
        }
        assert_eq!(client.transport().sent().len(), MAX_ROUNDS);
    }

    /// Advice after a refused plan keeps the earlier refusal, plain prose
    /// keeps its leading whitespace, and text shaped like a plan is a
    /// refused answer rather than advice.
    #[test]
    fn advice_boundaries_and_advice_after_a_refusal() {
        let (app, _title, _rect) = app_with_title_and_rect();
        let ctx = PlanContext::take(&app, "d2");
        let bad = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            &["t1"],
            "selection",
            move_steps(&["r1"], -3.0),
        );
        let advice = "请先选中要从右边移动的对象。";
        let client = ProviderClient::new(ReplayTransport::new(vec![
            call_frame(ChatCompletions, &bad),
            text_frame(ChatCompletions, "done"),
            text_frame(ChatCompletions, advice),
        ]));
        let result = run(
            &app,
            &client,
            &config(ChatCompletions, true),
            &Secret::new(KEY),
            "d2",
            "把右边对象上移 3 毫米",
            &online(),
            false,
        )
        .expect("a run");
        assert_eq!(result.outcome, PlanOutcome::Advice(advice.to_string()));
        assert_eq!(result.rounds, 2);
        assert_eq!(result.refusals.len(), 1);
        assert_eq!(result.refusals[0].round, 1);
        assert_eq!(client.transport().sent().len(), 3);

        let client = ProviderClient::new(ReplayTransport::new(vec![text_frame(
            ChatCompletions,
            "  \n 请先告诉我移动多少毫米。",
        )]));
        let result = run(
            &app,
            &client,
            &config(ChatCompletions, false),
            &Secret::new(KEY),
            "d2",
            "移动一下",
            &online(),
            false,
        )
        .expect("a run");
        assert_eq!(
            result.outcome,
            PlanOutcome::Advice("  \n 请先告诉我移动多少毫米。".to_string())
        );
        assert_eq!(result.rounds, 1);
        assert_eq!(client.transport().sent().len(), 1);

        let client = ProviderClient::new(ReplayTransport::new(vec![
            text_frame(ChatCompletions, "```json\n{\"schema\":1}\n```"),
            text_frame(ChatCompletions, "  \n{\"not_a_plan\":true}"),
        ]));
        let result = run(
            &app,
            &client,
            &config(ChatCompletions, true),
            &Secret::new(KEY),
            "d2",
            "移动一下",
            &online(),
            false,
        )
        .expect("a run");
        assert_eq!(
            result.outcome,
            PlanOutcome::Stopped(StopReason::RepeatedNoProgress)
        );
        assert_eq!(result.rounds, 2);
        assert_eq!(result.refusals.len(), 2);
        assert_eq!(result.refusals[0].reason, RefusalReason::UnusableAnswer);
        assert_eq!(result.refusals[1].reason, RefusalReason::UnusableAnswer);
        assert_eq!(client.transport().sent().len(), 2);
    }

    /// A page-scoped plan is refused when only the selection is allowed,
    /// even when it touches only the selected object; with page scope
    /// permitted a page plan may move an object that is not selected.
    #[test]
    fn page_scope_permission_is_checked_before_binding() {
        let (app, _title, rect) = app_with_title_and_rect();
        let ctx = PlanContext::take(&app, "d2");
        let page_on_selection = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            &["t1"],
            "page",
            move_steps(&["t1"], -3.0),
        );
        let selection_plan = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            &["t1"],
            "selection",
            move_steps(&["t1"], -3.0),
        );
        let client = ProviderClient::new(ReplayTransport::new(vec![
            call_frame(ChatCompletions, &page_on_selection),
            text_frame(ChatCompletions, "done"),
            call_frame(ChatCompletions, &selection_plan),
            text_frame(ChatCompletions, "done"),
        ]));
        let result = run(
            &app,
            &client,
            &config(ChatCompletions, true),
            &Secret::new(KEY),
            "d2",
            "把标题上移 3 毫米",
            &online(),
            false,
        )
        .expect("a run");
        assert_eq!(result.rounds, 2);
        assert_eq!(result.refusals.len(), 1);
        assert_eq!(
            result.refusals[0].reason,
            RefusalReason::ScopeNotAllowed(PlanScope::Page)
        );
        assert!(matches!(result.outcome, PlanOutcome::Ready(_)));
        assert_eq!(client.transport().sent().len(), 4);

        let page_move_rect = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            &["t1"],
            "page",
            move_steps(&["r1"], 1.0),
        );
        let page_policy = SendPolicy {
            online: true,
            include_text: false,
            include_page: true,
        };
        let client = ProviderClient::new(ReplayTransport::new(vec![
            call_frame(ChatCompletions, &page_move_rect),
            text_frame(ChatCompletions, "done"),
        ]));
        let result = run(
            &app,
            &client,
            &config(ChatCompletions, true),
            &Secret::new(KEY),
            "d2",
            "把矩形下移 1 毫米",
            &page_policy,
            true,
        )
        .expect("a run");
        assert_eq!(result.rounds, 1);
        assert!(result.refusals.is_empty());
        let PlanOutcome::Ready(bound) = result.outcome else {
            panic!("the page plan should pass");
        };
        assert_eq!(
            bound.target_ids().into_iter().collect::<Vec<_>>(),
            vec![rect]
        );
        assert_eq!(client.transport().sent().len(), 2);
    }

    /// Provider failures map to their own errors without a retry; a
    /// missing secret fails before any request is sent.
    #[test]
    fn provider_failures_are_reported_without_retrying() {
        let (app, _title, _rect) = app_with_title_and_rect();
        let cases: Vec<(RecordedResponse, ProviderError)> = vec![
            (
                RecordedResponse {
                    status: 401,
                    body: "{}".to_string(),
                    retry_after: None,
                },
                ProviderError::Unauthorized,
            ),
            (
                RecordedResponse {
                    status: 404,
                    body: "{}".to_string(),
                    retry_after: None,
                },
                ProviderError::NotFound,
            ),
            (
                RecordedResponse {
                    status: 429,
                    body: "{}".to_string(),
                    retry_after: Some("7".to_string()),
                },
                ProviderError::RateLimited {
                    retry_after_secs: Some(7),
                },
            ),
            (
                RecordedResponse {
                    status: 500,
                    body: "{}".to_string(),
                    retry_after: None,
                },
                ProviderError::Http { status: 500 },
            ),
        ];
        for (response, expected) in cases {
            let client = ProviderClient::new(ReplayTransport::new(vec![response]));
            let error = run(
                &app,
                &client,
                &config(ChatCompletions, true),
                &Secret::new(KEY),
                "d2",
                "上移 3 毫米",
                &online(),
                false,
            )
            .expect_err("the provider refused the request");
            match error {
                PlanRunError::Provider(provider) => assert_eq!(provider, expected),
                other => panic!("unexpected error {other:?}"),
            }
            assert_eq!(client.transport().sent().len(), 1, "no automatic retry");
        }

        let client = ProviderClient::new(ReplayTransport::new(vec![]));
        let error = run(
            &app,
            &client,
            &config(ChatCompletions, true),
            &Secret::new(""),
            "d2",
            "上移 3 毫米",
            &online(),
            false,
        )
        .expect_err("the empty secret is refused");
        match error {
            PlanRunError::Provider(ProviderError::Config(
                crate::assistant::provider::ConfigError::EmptySecret,
            )) => {}
            other => panic!("unexpected error {other:?}"),
        }
        assert_eq!(client.transport().sent().len(), 0);
    }

    /// An empty instruction or an empty selection is refused before the
    /// send gate, the guard or any request.
    #[test]
    fn an_empty_instruction_or_empty_selection_never_sends_a_request() {
        use crate::assistant::outbound::OutboundError;
        let (app, _title, _rect) = app_with_title_and_rect();
        let client = ProviderClient::new(ReplayTransport::new(vec![]));
        let error = run(
            &app,
            &client,
            &config(ChatCompletions, true),
            &Secret::new(KEY),
            "d2",
            "   \n\t ",
            &online(),
            false,
        )
        .expect_err("an empty instruction");
        match error {
            PlanRunError::Outbound(OutboundError::EmptyInstruction) => {}
            other => panic!("unexpected error {other:?}"),
        }
        assert_eq!(client.transport().sent().len(), 0);

        let empty = App::headless();
        let client = ProviderClient::new(ReplayTransport::new(vec![]));
        let error = run(
            &empty,
            &client,
            &config(ChatCompletions, true),
            &Secret::new(KEY),
            "d2",
            "把标题上移 3 毫米",
            &online(),
            false,
        )
        .expect_err("nothing is selected");
        match error {
            PlanRunError::Outbound(OutboundError::NoTargets) => {}
            other => panic!("unexpected error {other:?}"),
        }
        assert_eq!(client.transport().sent().len(), 0);
    }

    /// A plan with exactly the maximum number of steps is accepted, not
    /// truncated or refused.
    #[test]
    fn exactly_the_maximum_number_of_steps_is_accepted() {
        let (app, title, _rect) = app_with_title_and_rect();
        let ctx = PlanContext::take(&app, "d2");
        let steps = Value::Array(
            (0..MAX_STEPS_PER_ROUND)
                .map(|n| {
                    json!({"op": "move", "ids": ["t1"], "dx_mm": 0.0, "dy_mm": -(n as f64 + 1.0)})
                })
                .collect(),
        );
        let plan = plan_json(
            "d2",
            &ctx.page,
            ctx.revision,
            &["t1"],
            "selection",
            steps,
        );
        let client = ProviderClient::new(ReplayTransport::new(vec![text_frame(
            ChatCompletions,
            &plan,
        )]));
        let result = run(
            &app,
            &client,
            &config(ChatCompletions, false),
            &Secret::new(KEY),
            "d2",
            "把标题连续上移",
            &online(),
            false,
        )
        .expect("a run");
        assert_eq!(result.rounds, 1);
        assert!(result.refusals.is_empty());
        let PlanOutcome::Ready(bound) = result.outcome else {
            panic!("a plan at the step limit should pass");
        };
        assert_eq!(bound.steps().len(), MAX_STEPS_PER_ROUND);
        assert_eq!(
            bound.target_ids().into_iter().collect::<Vec<_>>(),
            vec![title]
        );
        assert_eq!(client.transport().sent().len(), 1);
    }

    /// Refusal hints are stable and carry no key, and the round prompt
    /// appends only the latest refusal to a copy of the base prompt.
    #[test]
    fn refusal_hints_and_round_prompts_are_stable() {
        let expected = [
            (
                PlanError::TargetOutOfScope("r1".to_string()),
                "目标 r1 不在允许范围内",
            ),
            (PlanError::UnknownTarget("t9".to_string()), "目标 t9 不存在"),
            (
                PlanError::UnsupportedTarget("r1".to_string()),
                "目标 r1 不支持该操作（只有文字可以改字号）",
            ),
            (
                PlanError::UnsupportedOp("rotate".to_string()),
                "不支持的操作：rotate",
            ),
            (PlanError::TooManySteps, "步骤超过 20 步上限"),
            (PlanError::TooManyTargets, "目标超过 200 个上限"),
            (PlanError::NoSteps, "计划没有步骤"),
            (PlanError::WrongSession, "会话号不匹配"),
            (PlanError::WrongPage, "页码不匹配"),
            (PlanError::StaleRevision, "修订号已变化"),
            (PlanError::SelectionMismatch, "选区与当前选区不一致"),
            (PlanError::UnsupportedSchema, "schema 版本不支持"),
            (PlanError::EmptyTargets, "某一步没有目标"),
            (
                PlanError::DuplicateTarget("t1".to_string()),
                "目标重复：t1",
            ),
            (PlanError::ZeroMove, "移动距离不能为 0"),
            (PlanError::InvalidFactor, "字号倍率无效"),
            (PlanError::Json, "计划不符合协议"),
            (PlanError::MissingField("schema"), "计划不符合协议"),
            (PlanError::UnknownField("extra".to_string()), "计划不符合协议"),
            (PlanError::WrongType("steps"), "计划不符合协议"),
            (PlanError::InvalidValue("scope"), "计划不符合协议"),
            (PlanError::NonFinite("dy_mm"), "计划不符合协议"),
        ];
        for (error, hint) in expected {
            assert_eq!(RefusalReason::InvalidPlan(error).hint(), hint);
        }
        assert!(!RefusalReason::UnusableAnswer.hint().is_empty());
        let scope_hint = RefusalReason::ScopeNotAllowed(PlanScope::Page).hint();
        assert_eq!(
            scope_hint,
            RefusalReason::ScopeNotAllowed(PlanScope::Selection).hint()
        );
        assert!(scope_hint.contains("selection"));
        assert!(!RefusalReason::Blocked.hint().is_empty());
        for reason in [
            RefusalReason::UnusableAnswer,
            RefusalReason::ScopeNotAllowed(PlanScope::Page),
            RefusalReason::Blocked,
        ] {
            assert!(!reason.hint().contains(KEY));
        }

        let base = Prompt {
            system: Some("base system".to_string()),
            user: "instruction".to_string(),
            max_tokens: 128,
        };
        assert_eq!(prompt_for_round(&base, None), base);
        let refusal = Refusal {
            round: 2,
            reason: RefusalReason::InvalidPlan(PlanError::StaleRevision),
        };
        let next = prompt_for_round(&base, Some(&refusal));
        assert_eq!(
            base.system.as_deref(),
            Some("base system"),
            "the base prompt is not changed"
        );
        assert_eq!(next.user, base.user);
        assert_eq!(next.max_tokens, base.max_tokens);
        let system = next.system.expect("a system text");
        assert!(system.starts_with("base system"));
        assert!(system.contains("上一次提交的计划被拒绝：修订号已变化。"));
        assert!(system.ends_with("请修正后重新提交一个完整计划。"));
        let bare = Prompt::simple("instruction");
        let next = prompt_for_round(&bare, Some(&refusal));
        let system = next.system.expect("a new system text");
        assert!(system.starts_with("\n\n上一次提交的计划被拒绝："));

        for text in [
            "{}",
            "  \n{\"schema\":1}",
            "[]",
            "\t[1, 2]",
            "```json\n{}",
            "```",
        ] {
            assert!(looks_like_plan_json(text), "{text:?}");
        }
        for text in ["", "   ", "hello", "请先选择对象。", "json {}", "> {}", "x```"] {
            assert!(!looks_like_plan_json(text), "{text:?}");
        }
    }
}
