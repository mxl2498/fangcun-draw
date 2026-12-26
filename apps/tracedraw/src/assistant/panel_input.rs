//! Panel experience (B08): the instruction box's keyboard and input
//! method rules, the visible status states, clarification choices and
//! follow-up instructions ("再往上 2 毫米").
//!
//! The specification's panel rules:
//! - Enter submits and Shift+Enter adds a line; while a Chinese input
//!   method is composing, Enter only confirms the candidate and never
//!   submits;
//! - Esc closes an open overlay first and only then cancels the pending
//!   request (or the pending preview when no request is pending);
//! - the panel shows the status table's visible states: waiting for a
//!   selection, parsing, needs clarification, waiting to apply, preview
//!   stale, applied or failed;
//! - "放大"/"缩小" alone is ambiguous: the panel asks whether the font
//!   size or the object size is meant and keeps the original untouched
//!   until a choice is made;
//! - a follow-up ("再往上 2 毫米") continues the previous batch only
//!   while its targets are still valid: while the previous preview is
//!   pending the moves add up into one preview (3 mm + 2 mm = 5 mm);
//!   after it was applied the new move starts from the current state;
//!   a new document never inherits the old document's object references.

use crate::app::App;
use crate::assistant::batch::BatchError;
use crate::assistant::intent::{self, Intent, ParseError};
use crate::assistant::movement::MoveDirection;
use crate::assistant::sequence::{self, SequenceError, SequencePreview};
use crate::assistant::variables::{self, VarError, Variables};
use egui::{Event, ImeEvent, Key, Modifiers};
use tracedraw_core::ShapeId;

/// What a key press in the instruction box means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxAction {
    /// The key is left to the text field (typing, a newline, a candidate).
    None,
    /// Enter without Shift: submit the instruction.
    Submit,
    /// Shift+Enter: insert a newline.
    Newline,
    /// Esc: close the open overlay first.
    CloseOverlay,
    /// Esc: cancel the pending request.
    CancelRequest,
    /// Esc: cancel the pending preview when no request is pending.
    CancelPreview,
}

/// The state around a key press in the instruction box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BoxContext {
    /// An input method is composing a word.
    pub composing: bool,
    /// The clarification overlay is open.
    pub overlay_open: bool,
    /// A model request is waiting for its answer.
    pub request_pending: bool,
    /// A preview is waiting to be applied.
    pub preview_open: bool,
}

/// What `key` with `modifiers` means in the instruction box.
pub fn box_action(key: Key, modifiers: Modifiers, ctx: BoxContext) -> BoxAction {
    let plain = !modifiers.ctrl && !modifiers.alt && !modifiers.command;
    if ctx.composing && key == Key::Enter {
        // The input method is composing: Enter confirms its candidate.
        return BoxAction::None;
    }
    match key {
        Key::Enter if plain => {
            if modifiers.shift {
                BoxAction::Newline
            } else {
                BoxAction::Submit
            }
        }
        Key::Escape if plain && !modifiers.shift => {
            if ctx.overlay_open {
                BoxAction::CloseOverlay
            } else if ctx.request_pending {
                BoxAction::CancelRequest
            } else if ctx.preview_open {
                BoxAction::CancelPreview
            } else {
                BoxAction::None
            }
        }
        _ => BoxAction::None,
    }
}

/// Take this frame's key that means a box action out of the input, so
/// the text field does not also insert it. `None` leaves the events for
/// the field: typing, Shift+Enter newlines and IME candidate keys.
pub fn take_box_action(ui: &mut egui::Ui, ctx: BoxContext, has_focus: bool) -> BoxAction {
    ui.input_mut(|input| {
        // Some backends deliver the candidate commit before Enter, others
        // after it. Keep IME events for TextEdit but never submit that frame.
        #[allow(deprecated)]
        let ime_frame = ctx.composing
            || input.events.iter().any(|event| {
                matches!(
                    event,
                    Event::Ime(ImeEvent::Commit(_) | ImeEvent::Preedit { .. } | ImeEvent::Disabled)
                )
            });
        let mut action = BoxAction::None;
        input.events.retain(|event| {
            let Event::Key {
                key,
                pressed: true,
                repeat,
                modifiers,
                ..
            } = event
            else {
                return true;
            };
            if !has_focus && (*key == Key::Enter || ime_frame) {
                return true;
            }
            if ime_frame && matches!(key, Key::Enter | Key::Escape) {
                return false;
            }
            let candidate = box_action(*key, *modifiers, ctx);
            if matches!(candidate, BoxAction::None | BoxAction::Newline) {
                return true;
            }
            if !repeat && action == BoxAction::None {
                action = candidate;
            }
            false
        });
        action
    })
}

/// Tracks whether an input method is composing in the instruction box.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImeTracker {
    composing: bool,
    preedit: String,
}

impl ImeTracker {
    /// Whether a composition is in progress.
    pub fn is_composing(&self) -> bool {
        self.composing
    }

    /// The pre-edit text the input method is showing, if any.
    pub fn preedit(&self) -> &str {
        &self.preedit
    }

    /// Feed one frame's events and return whether a composition is in
    /// progress after them. A non-empty pre-edit starts composing; an
    /// empty pre-edit, a commit or a cancel ends it.
    pub fn observe(&mut self, events: &[Event]) -> bool {
        for event in events {
            if let Event::Ime(ime) = event {
                match ime {
                    ImeEvent::Preedit { text, .. } => {
                        self.composing = !text.is_empty();
                        self.preedit = text.clone();
                    }
                    #[allow(deprecated)]
                    ImeEvent::Commit(_) | ImeEvent::Disabled => {
                        self.composing = false;
                        self.preedit.clear();
                    }
                    _ => {}
                }
            }
        }
        self.composing
    }

    /// Forget any composition (submit, document switch).
    pub fn reset(&mut self) {
        self.composing = false;
        self.preedit.clear();
    }
}

/// Which way an unqualified "放大"/"缩小" goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScaleDirection {
    Grow,
    Shrink,
}

impl ScaleDirection {
    /// The font-size factor of the default choice: +20% or -20%.
    pub fn factor(self) -> f64 {
        match self {
            ScaleDirection::Grow => 1.2,
            ScaleDirection::Shrink => 0.8,
        }
    }

    /// The language key of the font-size choice.
    pub fn font_choice_key(self) -> &'static str {
        match self {
            ScaleDirection::Grow => "assistant.clarify_font_grow",
            ScaleDirection::Shrink => "assistant.clarify_font_shrink",
        }
    }
}

/// A clarification waiting for the user's choice; the original drawing is
/// untouched until one is made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clarification {
    /// The ambiguous instruction as typed.
    pub text: String,
    pub direction: ScaleDirection,
    /// Whether the option overlay is open; Esc closes it first.
    pub overlay_open: bool,
}

/// The two meanings of "放大"/"缩小".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClarifyChoice {
    /// Scale the font size of the selected text objects.
    FontSize,
    /// Scale the objects' own size (not offered locally yet).
    ObjectSize,
}

impl ClarifyChoice {
    /// The choices in the order the overlay shows them.
    pub const ALL: [ClarifyChoice; 2] = [ClarifyChoice::FontSize, ClarifyChoice::ObjectSize];
}

/// What happened after choosing a clarification option.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClarifyOutcome {
    /// A font-size preview was built; the original is still untouched.
    Previewed { steps: usize },
    /// Scaling an object's own size is not offered locally yet.
    ObjectSizeUnsupported,
    /// The preview could not be built (for example, no text selected).
    Failed(SequenceError),
}

/// Detect an ambiguous "放大"/"缩小" instruction that names neither the
/// font size nor the object size nor an amount. A specific instruction
/// such as "字号增加 20%" returns `None`.
pub fn clarify(text: &str) -> Option<Clarification> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Already specific: font size, a percentage, an object or a ratio.
    if trimmed.contains("字号")
        || trimmed.contains('%')
        || trimmed.contains('％')
        || trimmed.contains("对象")
        || trimmed.contains("尺寸")
        || trimmed.contains("比例")
        || trimmed.contains('倍')
    {
        return None;
    }
    let core = trimmed.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, '。' | '.' | '！' | '!' | '，' | ',' | '？' | '?')
    });
    let core = core
        .trim_end_matches("一下")
        .trim_end_matches("一点")
        .trim_end_matches("一些")
        .trim_end_matches('吧')
        .trim_end();
    let direction = if core.ends_with("放大") {
        ScaleDirection::Grow
    } else if core.ends_with("缩小") {
        ScaleDirection::Shrink
    } else {
        return None;
    };
    Some(Clarification {
        text: trimmed.to_string(),
        direction,
        overlay_open: true,
    })
}

/// Resolve the pending clarification with `choice`. The original drawing
/// is only ever previewed, never edited here.
pub fn choose(app: &mut App, choice: ClarifyChoice) -> ClarifyOutcome {
    let Some(clarification) = app.assistant_panel.clarification.take() else {
        return ClarifyOutcome::Failed(SequenceError::Empty);
    };
    app.assistant_panel.input.clear();
    match choice {
        ClarifyChoice::FontSize => {
            let intent = Intent::ScaleFont {
                factor: clarification.direction.factor(),
            };
            match sequence::build(app, &[intent]) {
                Ok(preview) => {
                    let steps = preview.len();
                    let ids = ids_of(&preview);
                    app.assistant_preview = None;
                    app.assistant_sequence = Some(preview);
                    app.assistant_panel.last_batch = Some(LastBatch {
                        instance: app.engine.instance(),
                        revision: app.engine.revision(),
                        page: app.page,
                        ids,
                        intents: vec![intent],
                        applied: false,
                    });
                    app.assistant_panel.notice = None;
                    ClarifyOutcome::Previewed { steps }
                }
                Err(error) => {
                    app.assistant_panel.notice = Some(Notice::Sequence(error));
                    ClarifyOutcome::Failed(error)
                }
            }
        }
        ClarifyChoice::ObjectSize => {
            app.assistant_panel.notice = Some(Notice::ObjectSizeUnsupported);
            ClarifyOutcome::ObjectSizeUnsupported
        }
    }
}

/// The targets and intents of the last instruction batch, kept so that
/// "再往上 2 毫米" can continue it while its targets are still valid.
#[derive(Debug, Clone, PartialEq)]
pub struct LastBatch {
    /// The drawing instance the batch was built for.
    pub instance: u64,
    /// Revision at preview time or immediately after the last successful apply.
    pub revision: u64,
    pub page: tracedraw_core::PageId,
    /// The objects the batch acts on.
    pub ids: Vec<ShapeId>,
    /// The intents of the batch, merged when a pending preview continues.
    pub intents: Vec<Intent>,
    /// Whether the batch was applied; otherwise its preview is pending.
    pub applied: bool,
}

impl LastBatch {
    /// Whether the batch's targets still hold in `app`: the same drawing,
    /// every object still on the page and the same selection. A new
    /// document has another instance, so it never inherits the old
    /// document's object references.
    pub fn still_valid(&self, app: &App) -> bool {
        if app.engine.instance() != self.instance
            || app.engine.revision() != self.revision
            || app.page != self.page
        {
            return false;
        }
        if self.ids.is_empty() {
            return false;
        }
        if self
            .ids
            .iter()
            .any(|id| app.doc().shape_on_page(*id).is_none())
        {
            return false;
        }
        same_selection(&app.selection, &self.ids)
    }
}

/// What the last panel action left to explain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// A preview was applied to `count` objects.
    Applied { count: usize },
    /// The pending request was cancelled.
    Cancelled,
    /// A follow-up arrived after its targets stopped being valid.
    FollowUpInvalid,
    /// Scaling an object's own size is not offered locally yet.
    ObjectSizeUnsupported,
    /// The instruction could not be parsed.
    Unparsed(ParseError),
    /// The instruction preview could not be built.
    Sequence(SequenceError),
    /// The preview could not be applied.
    Batch(BatchError),
}

impl Notice {
    /// The language key of the explanation, or `None` when the status
    /// line already says everything (an applied batch).
    pub fn key(self) -> Option<&'static str> {
        match self {
            Notice::Applied { .. } => None,
            Notice::Cancelled => Some("assistant.notice_cancelled"),
            Notice::FollowUpInvalid => Some("assistant.notice_follow_up_invalid"),
            Notice::ObjectSizeUnsupported => Some("assistant.notice_object_size_unsupported"),
            Notice::Unparsed(error) => Some(parse_key(error)),
            Notice::Sequence(error) => Some(sequence_key(error)),
            Notice::Batch(error) => Some(batch_key(error)),
        }
    }
}

fn parse_key(error: ParseError) -> &'static str {
    match error {
        ParseError::Empty => "assistant.notice_parse_empty",
        ParseError::Unrecognized => "assistant.notice_parse_unrecognized",
        ParseError::MissingNumber => "assistant.notice_parse_missing_number",
        ParseError::BadNumber => "assistant.notice_parse_bad_number",
        ParseError::MissingUnit => "assistant.notice_parse_missing_unit",
        ParseError::UnknownUnit => "assistant.notice_parse_unknown_unit",
        ParseError::Zero => "assistant.notice_parse_zero",
        ParseError::OutOfRange => "assistant.notice_parse_out_of_range",
        ParseError::MissingPercent => "assistant.notice_parse_missing_percent",
        ParseError::BadPercent => "assistant.notice_parse_bad_percent",
    }
}

fn sequence_key(error: SequenceError) -> &'static str {
    match error {
        SequenceError::Empty => "assistant.notice_parse_empty",
        SequenceError::Parse(error) => parse_key(error),
        SequenceError::Blocked => "assistant.notice_blocked",
        SequenceError::TooManySteps => "assistant.notice_too_many_steps",
        SequenceError::TooManyTargets => "assistant.notice_too_many_targets",
        SequenceError::StepFailed(_) => "assistant.notice_step_failed",
    }
}

fn batch_key(error: BatchError) -> &'static str {
    match error {
        BatchError::Empty
        | BatchError::EmptyTargets
        | BatchError::BadStep
        | BatchError::StepFailed(_) => "assistant.notice_step_failed",
        BatchError::TooManySteps => "assistant.notice_too_many_steps",
        BatchError::TooManyTargets => "assistant.notice_too_many_targets",
        BatchError::Blocked => "assistant.notice_blocked",
        BatchError::Stale => "assistant.notice_stale",
        BatchError::AlreadyApplied => "assistant.notice_already_applied",
    }
}

/// The visible status of the panel (the specification's status table).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelStatus {
    /// A selection is ready and no instruction is running.
    Ready { count: usize },
    /// Nothing is selected; editing is disabled.
    WaitingForSelection,
    /// A request is on its way; the canvas stays usable and Stop works.
    Parsing { count: usize },
    /// "放大" or "缩小" needs a font-size or object-size choice.
    NeedsClarification,
    /// A preview is ready for `count` objects; nothing is written yet.
    WaitingForApply { count: usize },
    /// The selection or drawing changed; the preview cannot be applied.
    PreviewStale,
    /// The last batch was applied to `count` objects.
    Applied { count: usize },
    /// The last instruction failed; the notice explains why.
    Failed,
}

/// The last pending request in the active drawing. Both the status and
/// the stop controls must refer to the same job.
pub fn current_request(app: &App) -> Option<crate::assistant::request::RequestId> {
    app.assistant_requests
        .pending()
        .iter()
        .rev()
        .find(|r| r.instance == app.engine.instance())
        .map(|r| r.id)
}

/// The panel's status, derived from the current state.
pub fn status(app: &App) -> PanelStatus {
    let panel = &app.assistant_panel;
    if panel.clarification.is_some() {
        return PanelStatus::NeedsClarification;
    }
    if current_request(app).is_some() {
        return PanelStatus::Parsing {
            count: app.selection.len(),
        };
    }
    if let Some(preview) = app.assistant_sequence.as_ref() {
        if preview.is_valid(app) {
            return PanelStatus::WaitingForApply {
                count: preview.snapshot.len(),
            };
        }
        return PanelStatus::PreviewStale;
    }
    if let Some(preview) = app.assistant_preview.as_ref() {
        if preview.is_valid(app) {
            return PanelStatus::WaitingForApply {
                count: preview.len(),
            };
        }
        return PanelStatus::PreviewStale;
    }
    if let Some(Notice::Applied { count }) = panel.notice {
        return PanelStatus::Applied { count };
    }
    if app.selection.is_empty() {
        return PanelStatus::WaitingForSelection;
    }
    if matches!(
        panel.notice,
        Some(
            Notice::Unparsed(_)
                | Notice::Sequence(_)
                | Notice::Batch(_)
                | Notice::FollowUpInvalid
                | Notice::ObjectSizeUnsupported
        )
    ) {
        return PanelStatus::Failed;
    }
    PanelStatus::Ready {
        count: app.selection.len(),
    }
}

/// The status line's text.
pub fn status_text(app: &App) -> String {
    use crate::i18n::{tr, trf};
    match status(app) {
        PanelStatus::Ready { count } => trf("assistant.status_ready", &[("n", &count.to_string())]),
        PanelStatus::WaitingForSelection => tr("assistant.status_waiting_selection"),
        PanelStatus::Parsing { count } => {
            trf("assistant.status_parsing", &[("n", &count.to_string())])
        }
        PanelStatus::NeedsClarification => tr("assistant.status_needs_clarification"),
        PanelStatus::WaitingForApply { count } => trf(
            "assistant.status_waiting_apply",
            &[("n", &count.to_string())],
        ),
        PanelStatus::PreviewStale => tr("assistant.status_preview_stale"),
        PanelStatus::Applied { count } => {
            trf("assistant.status_applied", &[("n", &count.to_string())])
        }
        PanelStatus::Failed => tr("assistant.status_failed"),
    }
}

/// The notice's text, when there is one to show.
pub fn notice_text(notice: Notice) -> Option<String> {
    notice.key().map(|key| crate::i18n::tr(key))
}

/// What `submit` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitOutcome {
    /// Nothing was typed.
    Empty,
    /// The instruction needs a clarification choice first.
    NeedsClarification,
    /// The instruction could not be parsed; nothing changed.
    Unparsed(ParseError),
    /// A follow-up arrived but the previous targets are no longer valid.
    FollowUpInvalid,
    /// A preview was built; the original drawing is untouched.
    Previewed { steps: usize, merged: bool },
    /// The preview could not be built; nothing changed.
    Failed(SequenceError),
}

/// Whether `text` asks to continue the previous batch ("再...", "继续...",
/// "接着...").
pub fn is_follow_up(text: &str) -> bool {
    let text = text.trim_start();
    text.starts_with("再") || text.starts_with("继续") || text.starts_with("接着")
}

/// Merge the intents of a pending preview with a follow-up instruction.
/// Moves on one axis add up: "上移 3 毫米" then "再往上 2 毫米" becomes one
/// "上移 5 毫米" step, and opposite moves cancel to their net move. Other
/// combinations keep the steps in order.
pub fn merge_intents(previous: &[Intent], next: &[Intent]) -> Vec<Intent> {
    if previous.is_empty() {
        return next.to_vec();
    }
    if next.is_empty() {
        return previous.to_vec();
    }
    let all_moves = previous
        .iter()
        .chain(next.iter())
        .all(|intent| matches!(intent, Intent::Move { .. }));
    if all_moves {
        let mut dx = 0.0;
        let mut dy = 0.0;
        for intent in previous.iter().chain(next.iter()) {
            if let Intent::Move {
                direction,
                distance_mm,
            } = intent
            {
                let (ux, uy) = direction.unit();
                dx += ux * distance_mm;
                dy += uy * distance_mm;
            }
        }
        let still_x = dx.abs() < 1e-9;
        let still_y = dy.abs() < 1e-9;
        if still_x && still_y {
            return Vec::new();
        }
        if still_x || still_y {
            let (direction, distance) = if dy < -1e-9 {
                (MoveDirection::Up, -dy)
            } else if dy > 1e-9 {
                (MoveDirection::Down, dy)
            } else if dx < -1e-9 {
                (MoveDirection::Left, -dx)
            } else {
                (MoveDirection::Right, dx)
            };
            return vec![Intent::Move {
                direction,
                distance_mm: (distance * 1e6).round() / 1e6,
            }];
        }
    }
    let mut merged = previous.to_vec();
    merged.extend_from_slice(next);
    merged
}

/// E17. The instruction box never sends escaped, literal braces to the
/// lenient command parser, even when a valid move follows them.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TemplatePreview {
    Plain,
    Resolved(String),
    Literal(String),
    Invalid(VarError),
}

/// Re-sample at paint and submit time. Never cache another drawing's values.
pub(crate) fn template_preview(app: &App) -> TemplatePreview {
    let input = &app.assistant_panel.input;
    // TextEdit counts characters, not UTF-8 bytes. Reject its overflow
    // marker even when truncation removed every brace. Actual templates
    // still go through interpolate's stricter byte limit below.
    if input.chars().nth(variables::MAX_TEMPLATE_LEN).is_some() {
        return TemplatePreview::Invalid(VarError::TemplateTooLong);
    }
    if !input.contains(['{', '}']) {
        return TemplatePreview::Plain;
    }
    let distance = app.assistant_move.distance_text.trim();
    let mut vars = Variables::sample(app);
    if !distance.is_empty() {
        // interpolate checks the distance only if the template uses {mm}.
        vars.mm = crate::assistant::movement::parse_distance(distance).unwrap_or(f64::NAN);
    }
    if let Some(count) = app.assistant_panel.variable_count {
        vars.n = count;
    }
    match variables::interpolate(input, &vars) {
        Ok(text) if text.contains(['{', '}']) => TemplatePreview::Literal(text),
        Ok(text) => TemplatePreview::Resolved(text),
        Err(error) => TemplatePreview::Invalid(error),
    }
}

/// Submit the instruction box's text: clarify, parse, build a preview, or
/// continue the previous batch. Never edits the drawing directly.
pub fn submit(app: &mut App) -> SubmitOutcome {
    let text = match template_preview(app) {
        TemplatePreview::Plain => app.assistant_panel.input.trim().to_string(),
        TemplatePreview::Resolved(text) => text,
        TemplatePreview::Literal(_) | TemplatePreview::Invalid(_) => {
            return SubmitOutcome::Unparsed(ParseError::Unrecognized);
        }
    };
    if text.is_empty() {
        return SubmitOutcome::Empty;
    }
    app.assistant_panel.clarification = None;
    app.assistant_panel.ime.reset();

    if let Some(clarification) = clarify(&text) {
        app.assistant_panel.clarification = Some(clarification);
        app.assistant_panel.input.clear();
        app.assistant_panel.notice = None;
        return SubmitOutcome::NeedsClarification;
    }

    let intents = match intent::parse_all(&text) {
        Ok(intents) => intents,
        Err(error) => {
            app.assistant_panel.notice = Some(Notice::Unparsed(error));
            return SubmitOutcome::Unparsed(error);
        }
    };

    if is_follow_up(&text) {
        let Some(last) = app.assistant_panel.last_batch.clone() else {
            app.assistant_panel.notice = Some(Notice::FollowUpInvalid);
            return SubmitOutcome::FollowUpInvalid;
        };
        if !last.still_valid(app) {
            app.assistant_panel.notice = Some(Notice::FollowUpInvalid);
            return SubmitOutcome::FollowUpInvalid;
        }
        let (combined, merged) = if last.applied {
            // Applied: start from the current state.
            (intents, false)
        } else {
            // Pending: merge with the preview the user is looking at.
            if !pending_preview_valid(app, &last) {
                app.assistant_panel.notice = Some(Notice::FollowUpInvalid);
                return SubmitOutcome::FollowUpInvalid;
            }
            (merge_intents(&last.intents, &intents), true)
        };
        if combined.is_empty() {
            cancel_pending(app);
            app.assistant_panel.input.clear();
            app.assistant_panel.notice = None;
            return SubmitOutcome::Previewed { steps: 0, merged };
        }
        return match sequence::build(app, &combined) {
            Ok(preview) => {
                let steps = preview.len();
                let ids = ids_of(&preview);
                app.assistant_preview = None;
                app.assistant_sequence = Some(preview);
                app.assistant_panel.last_batch = Some(LastBatch {
                    instance: app.engine.instance(),
                    revision: app.engine.revision(),
                    page: app.page,
                    ids,
                    intents: combined,
                    applied: false,
                });
                app.assistant_panel.notice = None;
                app.assistant_panel.input.clear();
                SubmitOutcome::Previewed { steps, merged }
            }
            Err(error) => {
                app.assistant_panel.notice = Some(Notice::Sequence(error));
                SubmitOutcome::Failed(error)
            }
        };
    }

    match sequence::build(app, &intents) {
        Ok(preview) => {
            let steps = preview.len();
            let ids = ids_of(&preview);
            app.assistant_preview = None;
            app.assistant_sequence = Some(preview);
            app.assistant_panel.last_batch = Some(LastBatch {
                instance: app.engine.instance(),
                revision: app.engine.revision(),
                page: app.page,
                ids,
                intents,
                applied: false,
            });
            app.assistant_panel.notice = None;
            app.assistant_panel.input.clear();
            SubmitOutcome::Previewed {
                steps,
                merged: false,
            }
        }
        Err(error) => {
            app.assistant_panel.notice = Some(Notice::Sequence(error));
            SubmitOutcome::Failed(error)
        }
    }
}

/// What `apply_current` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyOutcome {
    /// A preview was applied: `steps` steps changed `count` objects.
    Applied { steps: usize, count: usize },
    /// There was no preview to apply.
    Nothing,
    /// The preview was stale or refused; nothing changed.
    Failed(BatchError),
}

/// Apply the preview waiting in the panel (an instruction sequence or the
/// exact-move preview), consuming it. The applied batch's targets stay
/// remembered for a follow-up.
pub fn apply_current(app: &mut App) -> ApplyOutcome {
    if let Some(preview) = app.assistant_sequence.take() {
        let steps = preview.len();
        let plan_id = app.assistant_panel.next_plan_id();
        return match sequence::apply(app, preview, plan_id) {
            Ok(count) => {
                mark_applied(app, count);
                ApplyOutcome::Applied { steps, count }
            }
            Err(error) => {
                app.assistant_panel.notice = Some(Notice::Batch(error));
                ApplyOutcome::Failed(error)
            }
        };
    }
    if app.assistant_preview.is_some() {
        return match crate::assistant::preview::apply(app) {
            Some(count) => {
                mark_applied(app, count);
                ApplyOutcome::Applied { steps: 1, count }
            }
            None => {
                app.assistant_panel.notice = Some(Notice::Batch(BatchError::Stale));
                ApplyOutcome::Failed(BatchError::Stale)
            }
        };
    }
    ApplyOutcome::Nothing
}

fn mark_applied(app: &mut App, count: usize) {
    if let Some(last) = app.assistant_panel.last_batch.as_mut() {
        last.applied = true;
        last.revision = app.engine.revision();
    }
    app.assistant_panel.notice = Some(Notice::Applied { count });
}

/// Cancel the pending preview and any clarification. An applied batch is
/// kept for follow-ups; an unapplied one is forgotten.
pub fn cancel_pending(app: &mut App) {
    app.assistant_sequence = None;
    app.assistant_preview = None;
    app.assistant_panel.clarification = None;
    if let Some(last) = app.assistant_panel.last_batch.as_ref() {
        if !last.applied {
            app.assistant_panel.last_batch = None;
        }
    }
    app.assistant_panel.notice = None;
}

/// Remember the exact-move form's preview as the pending batch, so a
/// follow-up in the instruction box can merge with it.
pub fn remember_move_preview(app: &mut App) {
    let Some(preview) = app.assistant_preview.as_ref() else {
        return;
    };
    let ids: Vec<ShapeId> = preview.snapshot.objects.iter().map(|o| o.id).collect();
    let intent = Intent::Move {
        direction: preview.direction,
        distance_mm: preview.distance_mm,
    };
    app.assistant_sequence = None;
    app.assistant_panel.clarification = None;
    app.assistant_panel.notice = None;
    app.assistant_panel.last_batch = Some(LastBatch {
        instance: app.engine.instance(),
        revision: app.engine.revision(),
        page: app.page,
        ids,
        intents: vec![intent],
        applied: false,
    });
}

/// Remember a direct exact-move apply as the applied batch, so a
/// follow-up continues from the current state.
pub fn remember_move_applied(
    app: &mut App,
    direction: MoveDirection,
    distance_mm: f64,
    count: usize,
) {
    let ids = app.selection.clone();
    app.assistant_sequence = None;
    app.assistant_panel.last_batch = Some(LastBatch {
        instance: app.engine.instance(),
        revision: app.engine.revision(),
        page: app.page,
        ids,
        intents: vec![Intent::Move {
            direction,
            distance_mm,
        }],
        applied: true,
    });
    app.assistant_panel.notice = Some(Notice::Applied { count });
}

/// Give the keyboard back to the canvas: the instruction box loses focus
/// and no text input stays active, so canvas shortcuts work again.
pub fn restore_canvas_focus(ctx: &egui::Context, box_id: egui::Id) {
    ctx.memory_mut(|memory| {
        if memory.has_focus(box_id) {
            memory.surrender_focus(box_id);
        }
        memory.stop_text_input();
    });
}

fn ids_of(preview: &SequencePreview) -> Vec<ShapeId> {
    preview.snapshot.objects.iter().map(|o| o.id).collect()
}

fn pending_preview_valid(app: &App, last: &LastBatch) -> bool {
    if let Some(preview) = app.assistant_sequence.as_ref() {
        return preview.is_valid(app) && ids_of(preview) == last.ids;
    }
    if let Some(preview) = app.assistant_preview.as_ref() {
        return preview.is_valid(app)
            && preview
                .snapshot
                .objects
                .iter()
                .map(|o| o.id)
                .eq(last.ids.iter().copied());
    }
    false
}

fn same_selection(selection: &[ShapeId], ids: &[ShapeId]) -> bool {
    selection.len() == ids.len() && ids.iter().all(|id| selection.contains(id))
}

/// The panel's own state, kept on the App across frames.
#[derive(Debug, Clone, Default)]
pub struct PanelState {
    /// The text in the instruction box.
    pub input: String,
    /// Optional session value for {n}, independent of the active document.
    pub variable_count: Option<usize>,
    /// The input method's composition state for the box.
    pub ime: ImeTracker,
    /// The clarification waiting for a choice, if any.
    pub clarification: Option<Clarification>,
    /// The last instruction batch's targets, for follow-ups.
    pub last_batch: Option<LastBatch>,
    /// The latest notice shown under the status line.
    pub notice: Option<Notice>,
    /// Whether the box had keyboard focus in the previous frame.
    pub was_focused: bool,
    /// Name typed for saving the instruction box as a preset (E11).
    pub preset_name: String,
    /// Category typed for that preset; empty is the default category.
    pub preset_category: String,
    /// The category the preset list is filtered by; none shows all.
    pub preset_filter: Option<String>,
    /// The latest preset notice shown under the preset list.
    pub preset_notice: Option<crate::assistant::presets::PresetNotice>,
    next_plan_id: u64,
}

impl PanelState {
    /// The next plan id for applying an instruction preview.
    pub fn next_plan_id(&mut self) -> u64 {
        self.next_plan_id += 1;
        self.next_plan_id
    }

    /// Forget everything bound to the previous drawing: a new document
    /// never inherits the old document's object references.
    pub fn forget_targets(&mut self) {
        self.last_batch = None;
        self.clarification = None;
        self.notice = None;
        self.ime.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::protocol::PlanContext;
    use tracedraw_core::document::ShapeKind;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::{Point, Vec2};

    fn rect(app: &mut App) -> ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(10.0, 10.0, 40.0, 30.0),
            radius: 0.0,
            corners: None,
        })
        .expect("a shape")
    }

    fn text(app: &mut App, size: f64) -> ShapeId {
        app.new_shape(ShapeKind::Text {
            spans: vec![tracedraw_core::TextSpan::new("标题", "Arial", size)],
            origin: Point::new(30.0, 40.0),
            frame: None,
            align: Default::default(),
            para: Default::default(),
            on_path: None,
        })
        .expect("a text")
    }

    fn bounds(app: &App, id: ShapeId) -> Rect {
        app.doc().shape_on_page(id).expect("shape").bounds()
    }

    fn font_size(app: &App, id: ShapeId) -> f64 {
        let shape = app.doc().find_shape(id).expect("text");
        let ShapeKind::Text { spans, .. } = &shape.kind else {
            panic!("text expected");
        };
        spans.iter().map(|s| s.size_pt).fold(f64::MIN, f64::max)
    }

    fn key(key: Key, modifiers: Modifiers, ctx: BoxContext) -> BoxAction {
        box_action(key, modifiers, ctx)
    }

    #[test]
    fn enter_submits_shift_enter_is_a_newline_and_composing_enter_is_left_alone() {
        let idle = BoxContext::default();
        assert_eq!(key(Key::Enter, Modifiers::NONE, idle), BoxAction::Submit);
        assert_eq!(key(Key::Enter, Modifiers::SHIFT, idle), BoxAction::Newline);
        let composing = BoxContext {
            composing: true,
            ..idle
        };
        assert_eq!(key(Key::Enter, Modifiers::NONE, composing), BoxAction::None);
        assert_eq!(
            key(Key::Enter, Modifiers::SHIFT, composing),
            BoxAction::None
        );
        assert_eq!(key(Key::A, Modifiers::NONE, idle), BoxAction::None);
    }

    #[test]
    fn escape_closes_the_overlay_first_then_cancels_the_request_then_the_preview() {
        let both = BoxContext {
            overlay_open: true,
            request_pending: true,
            preview_open: true,
            ..Default::default()
        };
        assert_eq!(
            key(Key::Escape, Modifiers::NONE, both),
            BoxAction::CloseOverlay
        );
        let request_and_preview = BoxContext {
            request_pending: true,
            preview_open: true,
            ..Default::default()
        };
        assert_eq!(
            key(Key::Escape, Modifiers::NONE, request_and_preview),
            BoxAction::CancelRequest
        );
        let preview_only = BoxContext {
            preview_open: true,
            ..Default::default()
        };
        assert_eq!(
            key(Key::Escape, Modifiers::NONE, preview_only),
            BoxAction::CancelPreview
        );
        assert_eq!(
            key(Key::Escape, Modifiers::NONE, BoxContext::default()),
            BoxAction::None
        );
    }

    #[test]
    fn ime_tracker_ends_composition_on_commit_or_empty_preedit() {
        let mut ime = ImeTracker::default();
        assert!(!ime.is_composing());
        assert!(ime.observe(&[Event::Ime(ImeEvent::Preedit {
            text: "fang".into(),
            active_range_chars: None,
        })]));
        assert_eq!(ime.preedit(), "fang");
        assert!(!ime.observe(&[Event::Ime(ImeEvent::Commit("放".into()))]));
        assert_eq!(ime.preedit(), "");
        assert!(ime.observe(&[Event::Ime(ImeEvent::Preedit {
            text: "da".into(),
            active_range_chars: None,
        })]));
        assert!(!ime.observe(&[Event::Ime(ImeEvent::Preedit {
            text: String::new(),
            active_range_chars: None,
        })]));
    }

    #[test]
    #[allow(deprecated)]
    fn candidate_confirmation_and_held_keys_do_not_submit_twice() {
        let ctx = egui::Context::default();
        let mut ime = ImeTracker::default();
        let mut dispatch = |events: Vec<Event>, focused: bool| {
            let mut action = BoxAction::None;
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.input_mut(|i| i.events = events.clone());
                let composing = ime.observe(&events);
                action = take_box_action(
                    ui,
                    BoxContext {
                        composing,
                        request_pending: true,
                        ..Default::default()
                    },
                    focused,
                );
            });
            out.textures_delta.clear();
            action
        };
        let key = |key, repeat, modifiers| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers,
        };
        let enter = key(Key::Enter, false, Modifiers::NONE);
        let commit = Event::Ime(ImeEvent::Commit("字".into()));
        let preedit = Event::Ime(ImeEvent::Preedit {
            text: "zi".into(),
            active_range_chars: None,
        });
        for events in [
            vec![commit.clone(), enter.clone()],
            vec![enter.clone(), commit],
            vec![key(Key::Enter, true, Modifiers::NONE)],
            vec![key(Key::Enter, false, Modifiers::CTRL)],
            vec![key(Key::Escape, true, Modifiers::NONE)],
            vec![preedit, enter.clone()],
            vec![Event::Ime(ImeEvent::Disabled)],
        ] {
            assert_eq!(dispatch(events, true), BoxAction::None);
        }
        assert_eq!(dispatch(vec![enter.clone()], true), BoxAction::Submit);
        assert_eq!(dispatch(vec![enter], false), BoxAction::None);
    }

    #[test]
    fn clarify_asks_font_or_object_size_and_keeps_the_original_until_chosen() {
        let mut app = App::headless();
        let id = text(&mut app, 24.0);
        app.select(vec![id]);
        let revision = app.engine.revision();

        app.assistant_panel.input = "放大".to_string();
        assert_eq!(submit(&mut app), SubmitOutcome::NeedsClarification);
        assert_eq!(status(&app), PanelStatus::NeedsClarification);
        assert!(app.assistant_sequence.is_none());
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(font_size(&app, id), 24.0);

        assert_eq!(
            choose(&mut app, ClarifyChoice::FontSize),
            ClarifyOutcome::Previewed { steps: 1 }
        );
        assert_eq!(status(&app), PanelStatus::WaitingForApply { count: 1 });
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(font_size(&app, id), 24.0);

        assert_eq!(
            apply_current(&mut app),
            ApplyOutcome::Applied { steps: 1, count: 1 }
        );
        assert!((font_size(&app, id) - 28.8).abs() < 0.01);
        assert_eq!(status(&app), PanelStatus::Applied { count: 1 });
        app.undo();
        assert!((font_size(&app, id) - 24.0).abs() < 0.01);
    }

    #[test]
    fn choosing_object_size_keeps_the_original_and_explains_the_limit() {
        let mut app = App::headless();
        let id = text(&mut app, 24.0);
        app.select(vec![id]);
        let revision = app.engine.revision();

        app.assistant_panel.input = "缩小".to_string();
        assert_eq!(submit(&mut app), SubmitOutcome::NeedsClarification);
        assert_eq!(
            choose(&mut app, ClarifyChoice::ObjectSize),
            ClarifyOutcome::ObjectSizeUnsupported
        );
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(font_size(&app, id), 24.0);
        assert_eq!(status(&app), PanelStatus::Failed);
        assert_eq!(
            notice_text(app.assistant_panel.notice.expect("notice")),
            Some(crate::i18n::tr("assistant.notice_object_size_unsupported"))
        );
        assert!(clarify("字号增加 20%").is_none());
        assert!(clarify("放大 20%").is_none());
        assert_eq!(
            clarify("放大").expect("clarify").direction,
            ScaleDirection::Grow
        );
    }

    #[test]
    fn templates_sample_live_values_and_only_apply_an_explicit_preview() {
        let mut app = App::headless();
        let id = rect(&mut app);
        app.select(vec![id]);
        let revision = app.engine.revision();
        app.assistant_panel.input = "把 {selection} 个对象上移 {mm} 毫米，右移 {n} 毫米".into();
        assert_eq!(
            template_preview(&app),
            TemplatePreview::Resolved("把 1 个对象上移 3 毫米，右移 1 毫米".into())
        );
        app.assistant_move.distance_text = "2,5".into();
        app.assistant_panel.variable_count = Some(4);
        assert!(matches!(
            submit(&mut app),
            SubmitOutcome::Previewed { steps: 2, .. }
        ));
        assert_eq!(status(&app), PanelStatus::WaitingForApply { count: 1 });
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(
            apply_current(&mut app),
            ApplyOutcome::Applied { steps: 2, count: 1 }
        );
        assert!((bounds(&app, id).y0 - 7.5).abs() < 0.01);
        assert!((bounds(&app, id).x0 - 14.0).abs() < 0.01);
        app.undo();
        assert!((bounds(&app, id).y0 - 10.0).abs() < 0.01);
        assert!((bounds(&app, id).x0 - 10.0).abs() < 0.01);
    }

    #[test]
    fn malformed_and_literal_templates_never_reach_the_command_parser() {
        let mut app = App::headless();
        let id = rect(&mut app);
        app.select(vec![id]);
        let revision = app.engine.revision();
        app.assistant_move.distance_text = "3 毫米，再上移 5".into();
        for input in [
            "{unknown} 上移 3 毫米",
            "{ 上移 3 毫米",
            "{{page}} 上移 3 毫米",
            "上移 {mm} 毫米",
        ] {
            app.assistant_panel.input = input.into();
            assert!(matches!(submit(&mut app), SubmitOutcome::Unparsed(_)));
            assert_eq!(app.assistant_panel.input, input);
            assert!(app.assistant_sequence.is_none());
            assert!(app.assistant_panel.clarification.is_none());
        }
        app.assistant_panel.input = "上移 {n} 毫米".into();
        assert_eq!(
            template_preview(&app),
            TemplatePreview::Resolved("上移 1 毫米".into())
        );
        assert_eq!(app.engine.revision(), revision);
    }

    #[test]
    fn follow_up_adds_up_while_pending_and_starts_from_current_after_apply() {
        let mut app = App::headless();
        let id = rect(&mut app);
        app.select(vec![id]);

        app.assistant_panel.input = "上移 3 毫米".to_string();
        assert_eq!(
            submit(&mut app),
            SubmitOutcome::Previewed {
                steps: 1,
                merged: false
            }
        );
        let preview = app.assistant_sequence.as_ref().expect("preview");
        assert_eq!(
            preview.steps[0].intent,
            Intent::Move {
                direction: MoveDirection::Up,
                distance_mm: 3.0
            }
        );
        assert!(
            (bounds(&app, id).y0 - 10.0).abs() < 0.01,
            "original untouched"
        );

        app.assistant_panel.input = "再往上 2 毫米".to_string();
        assert_eq!(
            submit(&mut app),
            SubmitOutcome::Previewed {
                steps: 1,
                merged: true
            }
        );
        let preview = app.assistant_sequence.as_ref().expect("merged preview");
        assert_eq!(preview.len(), 1);
        assert_eq!(
            preview.steps[0].intent,
            Intent::Move {
                direction: MoveDirection::Up,
                distance_mm: 5.0
            }
        );
        assert!((preview.steps[0].dy + 5.0).abs() < 0.01);
        assert!((bounds(&app, id).y0 - 10.0).abs() < 0.01, "still untouched");

        assert_eq!(
            apply_current(&mut app),
            ApplyOutcome::Applied { steps: 1, count: 1 }
        );
        assert!((bounds(&app, id).y0 - 5.0).abs() < 0.01);

        app.assistant_panel.input = "再往上 2 毫米".to_string();
        assert_eq!(
            submit(&mut app),
            SubmitOutcome::Previewed {
                steps: 1,
                merged: false
            }
        );
        let preview = app.assistant_sequence.as_ref().expect("second preview");
        assert_eq!(
            preview.steps[0].intent,
            Intent::Move {
                direction: MoveDirection::Up,
                distance_mm: 2.0
            }
        );
        assert!(
            (bounds(&app, id).y0 - 5.0).abs() < 0.01,
            "current state kept"
        );
        assert_eq!(
            apply_current(&mut app),
            ApplyOutcome::Applied { steps: 1, count: 1 }
        );
        assert!((bounds(&app, id).y0 - 3.0).abs() < 0.01);
        app.undo();
        assert!((bounds(&app, id).y0 - 5.0).abs() < 0.01);
        app.assistant_panel.input = "再往上 2 毫米".to_string();
        assert_eq!(submit(&mut app), SubmitOutcome::FollowUpInvalid);
    }

    #[test]
    fn follow_up_is_refused_when_targets_change_or_a_new_document_opens() {
        let mut app = App::headless();
        let first = rect(&mut app);
        app.select(vec![first]);

        // No previous batch at all.
        app.assistant_panel.input = "再往上 2 毫米".to_string();
        assert_eq!(submit(&mut app), SubmitOutcome::FollowUpInvalid);
        assert_eq!(status(&app), PanelStatus::Failed);

        // A pending preview whose selection changed.
        app.assistant_panel.input = "上移 3 毫米".to_string();
        assert!(matches!(submit(&mut app), SubmitOutcome::Previewed { .. }));
        let second = rect(&mut app);
        app.select(vec![second]);
        let revision = app.engine.revision();
        app.assistant_panel.input = "再往上 2 毫米".to_string();
        assert_eq!(submit(&mut app), SubmitOutcome::FollowUpInvalid);
        assert_eq!(app.engine.revision(), revision);

        // Applied, then a new document: the old references are gone.
        app.select(vec![first]);
        app.assistant_panel.input = "上移 3 毫米".to_string();
        assert!(matches!(submit(&mut app), SubmitOutcome::Previewed { .. }));
        assert!(matches!(
            apply_current(&mut app),
            ApplyOutcome::Applied { .. }
        ));
        app.new_document();
        assert!(app.assistant_panel.last_batch.is_none());
        app.assistant_panel.input = "再往上 2 毫米".to_string();
        assert_eq!(submit(&mut app), SubmitOutcome::FollowUpInvalid);
        assert_eq!(app.engine.revision(), 0, "the new document is untouched");
    }

    #[test]
    fn merge_intents_adds_one_axis_and_keeps_mixed_steps() {
        let up = |mm: f64| Intent::Move {
            direction: MoveDirection::Up,
            distance_mm: mm,
        };
        let down = |mm: f64| Intent::Move {
            direction: MoveDirection::Down,
            distance_mm: mm,
        };
        assert_eq!(merge_intents(&[up(3.0)], &[up(2.0)]), vec![up(5.0)]);
        assert_eq!(merge_intents(&[up(3.0)], &[down(2.0)]), vec![up(1.0)]);
        assert_eq!(merge_intents(&[up(1.0)], &[down(3.0)]), vec![down(2.0)]);
        assert_eq!(merge_intents(&[up(3.0)], &[up(-3.0)]), Vec::new());
        let right = Intent::Move {
            direction: MoveDirection::Right,
            distance_mm: 2.0,
        };
        assert_eq!(merge_intents(&[up(3.0)], &[right]), vec![up(3.0), right]);
        let scale = Intent::ScaleFont { factor: 1.2 };
        assert_eq!(
            merge_intents(&[up(3.0), scale], &[up(2.0)]),
            vec![up(3.0), scale, up(2.0)]
        );
    }

    #[test]
    fn the_status_table_covers_every_visible_state() {
        let mut app = App::headless();
        assert_eq!(status(&app), PanelStatus::WaitingForSelection);
        let id = rect(&mut app);
        app.select(vec![id]);
        assert_eq!(status(&app), PanelStatus::Ready { count: 1 });

        app.assistant_panel.input = "上移 3 毫米".to_string();
        assert!(matches!(submit(&mut app), SubmitOutcome::Previewed { .. }));
        assert_eq!(status(&app), PanelStatus::WaitingForApply { count: 1 });

        // An edit outside the panel makes the preview stale.
        app.nudge(Vec2::new(1.0, 0.0));
        assert_eq!(status(&app), PanelStatus::PreviewStale);
        cancel_pending(&mut app);
        assert_eq!(status(&app), PanelStatus::Ready { count: 1 });

        // A request on its way is the parsing state; Stop clears it.
        let ctx = PlanContext::take(&app, "s8");
        let instance = app.engine.instance();
        let request = app.assistant_requests.begin(&ctx, instance);
        assert_eq!(status(&app), PanelStatus::Parsing { count: 1 });
        assert!(app.assistant_requests.cancel(request));
        app.assistant_panel.notice = Some(Notice::Cancelled);
        assert_eq!(status(&app), PanelStatus::Ready { count: 1 });

        // A clarification is its own state.
        app.assistant_panel.input = "放大".to_string();
        assert_eq!(submit(&mut app), SubmitOutcome::NeedsClarification);
        assert_eq!(status(&app), PanelStatus::NeedsClarification);
        cancel_pending(&mut app);

        // Applied, then failed.
        app.assistant_panel.input = "上移 3 毫米".to_string();
        assert!(matches!(submit(&mut app), SubmitOutcome::Previewed { .. }));
        assert!(matches!(
            apply_current(&mut app),
            ApplyOutcome::Applied { .. }
        ));
        assert_eq!(status(&app), PanelStatus::Applied { count: 1 });

        app.assistant_panel.input = "随便说点什么".to_string();
        assert_eq!(
            submit(&mut app),
            SubmitOutcome::Unparsed(ParseError::Unrecognized)
        );
        assert_eq!(status(&app), PanelStatus::Failed);
    }

    #[test]
    fn empty_and_blocked_instructions_leave_the_original_untouched() {
        let mut app = App::headless();
        let id = rect(&mut app);
        app.select(vec![id]);
        let revision = app.engine.revision();
        app.assistant_panel.input = "   ".to_string();
        assert_eq!(submit(&mut app), SubmitOutcome::Empty);
        assert!(app.assistant_panel.notice.is_none());

        app.assistant_panel.input = "上移 3 毫米".to_string();
        app.select(Vec::new());
        assert_eq!(
            submit(&mut app),
            SubmitOutcome::Failed(SequenceError::Blocked)
        );
        assert_eq!(status(&app), PanelStatus::WaitingForSelection);
        assert_eq!(app.engine.revision(), revision);
        assert!(app.assistant_sequence.is_none());
    }

    #[test]
    fn a_move_preview_from_the_form_can_be_continued_by_the_instruction_box() {
        let mut app = App::headless();
        let id = rect(&mut app);
        app.select(vec![id]);
        let preview =
            crate::assistant::preview::build(&app, MoveDirection::Up, 3.0).expect("preview");
        app.assistant_preview = Some(preview);
        remember_move_preview(&mut app);
        assert_eq!(status(&app), PanelStatus::WaitingForApply { count: 1 });

        app.assistant_panel.input = "再往上 2 毫米".to_string();
        assert_eq!(
            submit(&mut app),
            SubmitOutcome::Previewed {
                steps: 1,
                merged: true
            }
        );
        let merged = app.assistant_sequence.as_ref().expect("merged preview");
        assert_eq!(
            merged.steps[0].intent,
            Intent::Move {
                direction: MoveDirection::Up,
                distance_mm: 5.0
            }
        );
        assert!(app.assistant_preview.is_none());
    }
}
