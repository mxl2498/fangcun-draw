//! Built-in workflow cards (E14): preset instructions with editable
//! parameters, an isolated preview and a one-step apply.
//!
//! A card is either an instruction card or the proof copy card:
//! - instruction cards render one deterministic Chinese sentence from
//!   their parameters (for example "把标题上移 3 毫米，字号增加 20%")
//!   and hand it to the real local grammar ([`sequence::from_text`] over
//!   [`crate::assistant::intent::parse_all`]); every default, range
//!   boundary and custom value a card accepts renders a sentence the
//!   grammar parses;
//! - the proof copy card ("预览并另存校样") never touches disk: its
//!   preview describes the page a proof copy would save and its apply
//!   returns [`CardOutcome::HostActionRequired`] so the host runs the
//!   existing proof flow ([`crate::assistant::proof::save_proof`]).
//!
//! Preview reads `&App` only and never mutates the document, history or
//! selection. Apply of an instruction card delegates to
//! [`sequence::apply`], so the whole card is one batch plan: a single
//! `App::undo` restores the original, a stale preview or a reused plan
//! id is refused without any partial change.
//!
//! The module is pure logic: no file system, environment, process,
//! clock, network or threads, so it builds for `wasm32` as well.

use std::fmt;

use crate::app::App;
use crate::assistant::batch::BatchError;
use crate::assistant::guard::{check_app, GuardPolicy};
use crate::assistant::intent::ParseError;
use crate::assistant::sequence::{self, SequenceError, SequencePreview};

/// Smallest move distance a card accepts, in millimetres. It is positive
/// so a move never reverses the direction named by the template, and it
/// sits inside the local grammar's distance range.
pub const MOVE_MM_MIN: f64 = 0.1;
/// Largest move distance a card accepts, in millimetres.
pub const MOVE_MM_MAX: f64 = 1000.0;
/// Largest font shrink a card accepts, in percent (shrink by 90%).
pub const FONT_PERCENT_MIN: f64 = -90.0;
/// Largest font growth a card accepts, in percent (grow by 500%).
pub const FONT_PERCENT_MAX: f64 = 500.0;

/// The built-in workflow card templates, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorkflowTemplate {
    /// Move the title up and grow its font size by a percentage.
    TitleUpFontScale,
    /// Move the subtitle down and change its font size by a percentage
    /// (shrink by default).
    SubtitleDownFontScale,
    /// Save the current page as a proof copy at a new path.
    ProofCopy,
}

impl WorkflowTemplate {
    /// Every built-in template, in the order the host shows them.
    pub const ALL: [WorkflowTemplate; 3] = [
        WorkflowTemplate::TitleUpFontScale,
        WorkflowTemplate::SubtitleDownFontScale,
        WorkflowTemplate::ProofCopy,
    ];

    /// Stable snake_case identifier for logs, settings and the host.
    pub fn id(self) -> &'static str {
        match self {
            WorkflowTemplate::TitleUpFontScale => "title_up_font_scale",
            WorkflowTemplate::SubtitleDownFontScale => "subtitle_down_font_scale",
            WorkflowTemplate::ProofCopy => "proof_copy",
        }
    }

    /// Chinese display name of the card.
    pub fn name(self) -> &'static str {
        match self {
            WorkflowTemplate::TitleUpFontScale => "标题上移 3mm + 字号 +20%",
            WorkflowTemplate::SubtitleDownFontScale => "副标题下移 2mm + 字号 -10%",
            WorkflowTemplate::ProofCopy => "预览并另存校样",
        }
    }

    /// Whether the template renders an instruction for the local grammar.
    /// The proof copy card has no instruction.
    pub fn is_instruction(self) -> bool {
        !matches!(self, WorkflowTemplate::ProofCopy)
    }

    /// Default parameters of the template. Every default is valid and
    /// renders a sentence the local grammar parses.
    pub fn default_params(self) -> WorkflowParams {
        match self {
            WorkflowTemplate::TitleUpFontScale => WorkflowParams {
                move_mm: 3.0,
                font_percent: 20.0,
            },
            WorkflowTemplate::SubtitleDownFontScale => WorkflowParams {
                move_mm: 2.0,
                font_percent: -10.0,
            },
            WorkflowTemplate::ProofCopy => WorkflowParams::default(),
        }
    }
}

/// The editable parameters of a workflow card.
///
/// Both values are validated by [`WorkflowParams::validate`] before any
/// instruction is rendered or previewed: non-finite values, a zero or
/// out-of-range move distance, a zero font percentage and an
/// out-of-range font percentage are rejected with their own typed
/// errors. The proof copy card keeps the default parameters and does
/// not use them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorkflowParams {
    /// Move distance in millimetres, between [`MOVE_MM_MIN`] and
    /// [`MOVE_MM_MAX`]. The direction is the template's.
    pub move_mm: f64,
    /// Font-size change in percent: `+20.0` grows by 20%, `-10.0`
    /// shrinks by 10%. Between [`FONT_PERCENT_MIN`] and
    /// [`FONT_PERCENT_MAX`], and not zero.
    pub font_percent: f64,
}

impl Default for WorkflowParams {
    fn default() -> Self {
        Self {
            move_mm: 3.0,
            font_percent: 20.0,
        }
    }
}

impl WorkflowParams {
    /// Check both parameters, reporting the first problem in a stable
    /// order: move finiteness, move range, font finiteness, zero font
    /// percentage, font range.
    pub fn validate(&self) -> Result<(), CardError> {
        if !self.move_mm.is_finite() {
            return Err(CardError::NonFiniteMove);
        }
        if !(MOVE_MM_MIN..=MOVE_MM_MAX).contains(&self.move_mm) {
            return Err(CardError::MoveOutOfRange);
        }
        if !self.font_percent.is_finite() {
            return Err(CardError::NonFiniteFontPercent);
        }
        if self.font_percent == 0.0 {
            return Err(CardError::FontPercentZero);
        }
        if !(FONT_PERCENT_MIN..=FONT_PERCENT_MAX).contains(&self.font_percent) {
            return Err(CardError::FontPercentOutOfRange);
        }
        Ok(())
    }
}

/// One built-in workflow card: its template and its editable parameters.
///
/// The fields are public so a host can edit parameters in place; every
/// method that renders, previews or applies re-validates them, so a card
/// edited to an invalid value is refused with a typed error instead of
/// rendering an unparsable sentence.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorkflowCard {
    pub template: WorkflowTemplate,
    pub params: WorkflowParams,
}

impl WorkflowCard {
    /// Build a card after validating `params`.
    pub fn new(template: WorkflowTemplate, params: WorkflowParams) -> Result<Self, CardError> {
        params.validate()?;
        Ok(Self { template, params })
    }

    /// Build a card for `template` with its default parameters.
    pub fn for_template(template: WorkflowTemplate) -> Self {
        Self {
            template,
            params: template.default_params(),
        }
    }

    /// Render the deterministic Chinese instruction of an instruction
    /// card. The proof copy card has no instruction and returns
    /// [`CardError::NoInstruction`].
    ///
    /// The rendered sentence always has the shape
    /// `"把{object}{direction} {move_mm} 毫米，字号{增加|减少} {percent}%"`,
    /// with plain decimal numbers (no exponent, no trailing `.0`), which
    /// the local grammar parses for every value
    /// [`WorkflowParams::validate`] accepts.
    pub fn instruction(&self) -> Result<String, CardError> {
        let lead = match self.template {
            WorkflowTemplate::TitleUpFontScale => "把标题上移",
            WorkflowTemplate::SubtitleDownFontScale => "把副标题下移",
            WorkflowTemplate::ProofCopy => return Err(CardError::NoInstruction),
        };
        self.params.validate()?;
        let move_mm = self.params.move_mm;
        let verb = if self.params.font_percent > 0.0 {
            "增加"
        } else {
            "减少"
        };
        let percent = self.params.font_percent.abs();
        Ok(format!("{lead} {move_mm} 毫米，字号{verb} {percent}%"))
    }

    /// Preview the card on `app`. Reads `&App` only: the document,
    /// revision, history, selection and save state are untouched.
    ///
    /// An instruction card renders its sentence and asks
    /// [`sequence::from_text`] for the real multi-step preview. A proof
    /// copy card verifies that a drawing and its current page exist and
    /// returns a [`ProofDescriptor`] naming the target page.
    pub fn preview(&self, app: &App) -> Result<CardPreview, CardError> {
        match self.template {
            WorkflowTemplate::ProofCopy => {
                Ok(CardPreview::Proof(proof_descriptor(app)?))
            }
            WorkflowTemplate::TitleUpFontScale | WorkflowTemplate::SubtitleDownFontScale => {
                let instruction = self.instruction()?;
                let preview = sequence::from_text(app, &instruction)
                    .map_err(|error| map_sequence_error(app, error))?;
                Ok(CardPreview::Sequence {
                    template: self.template,
                    params: self.params,
                    instruction,
                    preview: Box::new(preview),
                })
            }
        }
    }

    /// Apply a preview of this card under `plan_id`.
    ///
    /// An instruction card first checks that `preview` was built for
    /// this template and these parameters, then delegates to
    /// [`sequence::apply`]: the whole card is one batch step, a single
    /// `App::undo` restores the original, and a stale preview, a reused
    /// plan id or a blocked selection changes nothing.
    ///
    /// A proof copy card changes nothing and returns
    /// [`CardOutcome::HostActionRequired`] with the page to save, so the
    /// host runs the proof flow that writes the new PDF. A proof preview
    /// whose page or page count no longer matches the drawing is
    /// refused as stale.
    pub fn apply(
        &self,
        app: &mut App,
        preview: CardPreview,
        plan_id: u64,
    ) -> Result<CardOutcome, CardError> {
        match self.template {
            WorkflowTemplate::ProofCopy => {
                let CardPreview::Proof(descriptor) = preview else {
                    return Err(CardError::PreviewMismatch);
                };
                let current = proof_descriptor(app)?;
                if current != descriptor {
                    return Err(CardError::StalePreview);
                }
                Ok(CardOutcome::HostActionRequired(HostAction::SaveProofCopy {
                    page: descriptor.page,
                    pages: descriptor.pages,
                }))
            }
            WorkflowTemplate::TitleUpFontScale | WorkflowTemplate::SubtitleDownFontScale => {
                let instruction = self.instruction()?;
                let CardPreview::Sequence {
                    template,
                    params,
                    instruction: preview_instruction,
                    preview: sequence_preview,
                } = preview
                else {
                    return Err(CardError::PreviewMismatch);
                };
                if template != self.template
                    || params != self.params
                    || preview_instruction != instruction
                {
                    return Err(CardError::PreviewMismatch);
                }
                match sequence::apply(app, *sequence_preview, plan_id) {
                    Ok(changed) => Ok(CardOutcome::Applied { changed }),
                    Err(error) => Err(map_batch_error(error)),
                }
            }
        }
    }
}

/// A page a proof copy would save, counted from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProofDescriptor {
    /// The page the proof copy would save, counted from 1.
    pub page: usize,
    /// How many pages the drawing has.
    pub pages: usize,
}

impl ProofDescriptor {
    /// The target pages of the proof copy, counted from 1. The card
    /// saves the current page only.
    pub fn target_pages(&self) -> Vec<usize> {
        if self.page == 0 || self.page > self.pages {
            Vec::new()
        } else {
            vec![self.page]
        }
    }
}

/// What a card preview holds: an instruction preview backed by the real
/// multi-step preview, or a proof descriptor naming the target page.
#[derive(Debug, Clone, PartialEq)]
pub enum CardPreview {
    /// An instruction card preview: the rendered instruction and the
    /// real multi-step preview from [`sequence::from_text`].
    Sequence {
        template: WorkflowTemplate,
        params: WorkflowParams,
        instruction: String,
        preview: Box<SequencePreview>,
    },
    /// A proof copy card preview: the page a proof copy would save.
    Proof(ProofDescriptor),
}

impl CardPreview {
    /// The template this preview was built for.
    pub fn template(&self) -> WorkflowTemplate {
        match self {
            CardPreview::Sequence { template, .. } => *template,
            CardPreview::Proof(_) => WorkflowTemplate::ProofCopy,
        }
    }
}

/// What the host must do after a card apply returned
/// [`CardOutcome::HostActionRequired`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostAction {
    /// Run the proof copy flow for the current page: ask the user for a
    /// new path and call `assistant::proof::save_proof`. The card never
    /// writes a file itself.
    SaveProofCopy { page: usize, pages: usize },
}

/// The result of applying a workflow card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardOutcome {
    /// An instruction card was applied as one batch step. `changed` is
    /// the number of distinct objects the card changed, and one
    /// `App::undo` restores the original.
    Applied { changed: usize },
    /// The proof copy card needs the host to run the proof copy flow.
    HostActionRequired(HostAction),
}

/// Why a workflow card was refused or could not be applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardError {
    /// A proof copy card has no instruction to render.
    NoInstruction,
    /// The move distance is NaN or infinite.
    NonFiniteMove,
    /// The move distance is outside
    /// [`MOVE_MM_MIN`]..=[`MOVE_MM_MAX`].
    MoveOutOfRange,
    /// The font percentage is NaN or infinite.
    NonFiniteFontPercent,
    /// The font percentage is zero, which would change no size.
    FontPercentZero,
    /// The font percentage is outside
    /// [`FONT_PERCENT_MIN`]..=[`FONT_PERCENT_MAX`].
    FontPercentOutOfRange,
    /// The rendered instruction was empty, or the sequence builder
    /// refused it before parsing.
    BadInstruction,
    /// The instruction grammar rejected the rendered instruction; the
    /// cause is the parser error.
    Parse(ParseError),
    /// No drawing is shown (the welcome screen), so there is no page for
    /// a proof copy.
    NoDrawing,
    /// The current page is not part of the drawing.
    NoPage,
    /// Nothing is selected.
    NoSelection,
    /// The target guard blocks the selection: an object or layer is
    /// locked or hidden, the source is read-only, or an object is a
    /// group or clip-frame member.
    Blocked,
    /// Step `index` cannot be prepared, for example a font scale with no
    /// text selected.
    StepFailed(usize),
    /// The card needs more steps than one batch plan allows.
    TooManySteps,
    /// The card targets more objects than one batch plan allows.
    TooManyTargets,
    /// The preview belongs to another card, template or parameter set.
    PreviewMismatch,
    /// The preview no longer holds: the drawing, page or selection
    /// changed since it was built.
    StalePreview,
    /// The plan id already succeeded once, so the card is not applied
    /// again.
    AlreadyApplied,
    /// The batch failed at step `index`; everything recorded was rolled
    /// back.
    ApplyFailed(usize),
    /// The batch refused the card for another reason (an empty or invalid
    /// step).
    ApplyRefused,
}

impl CardError {
    /// Stable snake_case error code for logs, settings and the host.
    pub fn code(self) -> &'static str {
        match self {
            CardError::NoInstruction => "no_instruction",
            CardError::NonFiniteMove => "non_finite_move",
            CardError::MoveOutOfRange => "move_out_of_range",
            CardError::NonFiniteFontPercent => "non_finite_font_percent",
            CardError::FontPercentZero => "font_percent_zero",
            CardError::FontPercentOutOfRange => "font_percent_out_of_range",
            CardError::BadInstruction => "bad_instruction",
            CardError::Parse(_) => "parse_error",
            CardError::NoDrawing => "no_drawing",
            CardError::NoPage => "no_page",
            CardError::NoSelection => "no_selection",
            CardError::Blocked => "blocked",
            CardError::StepFailed(_) => "step_failed",
            CardError::TooManySteps => "too_many_steps",
            CardError::TooManyTargets => "too_many_targets",
            CardError::PreviewMismatch => "preview_mismatch",
            CardError::StalePreview => "stale_preview",
            CardError::AlreadyApplied => "already_applied",
            CardError::ApplyFailed(_) => "apply_failed",
            CardError::ApplyRefused => "apply_refused",
        }
    }
}

impl fmt::Display for CardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CardError::NoInstruction => f.write_str("workflow card has no instruction"),
            CardError::NonFiniteMove => {
                f.write_str("move distance must be a finite number")
            }
            CardError::MoveOutOfRange => write!(
                f,
                "move distance must be between {MOVE_MM_MIN} and {MOVE_MM_MAX} mm"
            ),
            CardError::NonFiniteFontPercent => {
                f.write_str("font percentage must be a finite number")
            }
            CardError::FontPercentZero => {
                f.write_str("font percentage must not be zero")
            }
            CardError::FontPercentOutOfRange => write!(
                f,
                "font percentage must be between {FONT_PERCENT_MIN} and {FONT_PERCENT_MAX} percent and not zero"
            ),
            CardError::BadInstruction => {
                f.write_str("rendered instruction is empty or invalid")
            }
            CardError::Parse(error) => {
                write!(f, "instruction could not be parsed: {}", parse_error_text(*error))
            }
            CardError::NoDrawing => f.write_str("no drawing is shown"),
            CardError::NoPage => f.write_str("the current page does not exist"),
            CardError::NoSelection => f.write_str("nothing is selected"),
            CardError::Blocked => f.write_str(
                "the selection is locked, hidden, read-only or otherwise blocked",
            ),
            CardError::StepFailed(index) => {
                write!(f, "step {index} could not be prepared")
            }
            CardError::TooManySteps => {
                f.write_str("the card has too many steps for one batch")
            }
            CardError::TooManyTargets => {
                f.write_str("the card targets too many objects for one batch")
            }
            CardError::PreviewMismatch => {
                f.write_str("the preview does not match this card")
            }
            CardError::StalePreview => f.write_str(
                "the preview is stale: the drawing, page or selection changed",
            ),
            CardError::AlreadyApplied => {
                f.write_str("this plan id was already applied")
            }
            CardError::ApplyFailed(index) => {
                write!(f, "step {index} failed and the batch was rolled back")
            }
            CardError::ApplyRefused => {
                f.write_str("the batch refused the card")
            }
        }
    }
}

impl std::error::Error for CardError {}

/// English description of a local parser error, used in messages so no
/// raw input is ever echoed.
fn parse_error_text(error: ParseError) -> &'static str {
    match error {
        ParseError::Empty => "empty instruction",
        ParseError::Unrecognized => "no known move or font-size phrase",
        ParseError::MissingNumber => "missing distance number",
        ParseError::BadNumber => "malformed distance number",
        ParseError::MissingUnit => "missing distance unit",
        ParseError::UnknownUnit => "unknown distance unit",
        ParseError::Zero => "distance or percentage is zero",
        ParseError::OutOfRange => "distance or percentage is out of range",
        ParseError::MissingPercent => "missing percentage sign",
        ParseError::BadPercent => "malformed percentage",
    }
}

/// The proof descriptor of `app`, or why there is no page to save.
/// Reads the App only.
fn proof_descriptor(app: &App) -> Result<ProofDescriptor, CardError> {
    if !app.drawing_shown() || app.doc().pages.is_empty() {
        return Err(CardError::NoDrawing);
    }
    let index = app
        .doc()
        .pages
        .iter()
        .position(|page| page.id == app.page)
        .ok_or(CardError::NoPage)?;
    Ok(ProofDescriptor {
        page: index + 1,
        pages: app.doc().pages.len(),
    })
}

/// Map a sequence preview error to a card error with a clear cause. An
/// empty selection is told apart from a blocked or locked selection by
/// reading the target guard report only.
fn map_sequence_error(app: &App, error: SequenceError) -> CardError {
    match error {
        SequenceError::Empty => CardError::BadInstruction,
        SequenceError::Parse(parse) => CardError::Parse(parse),
        SequenceError::Blocked => {
            let report = check_app(app, &GuardPolicy::default());
            if report.is_empty_selection() {
                CardError::NoSelection
            } else {
                CardError::Blocked
            }
        }
        SequenceError::TooManySteps => CardError::TooManySteps,
        SequenceError::TooManyTargets => CardError::TooManyTargets,
        SequenceError::StepFailed(index) => CardError::StepFailed(index),
    }
}

/// Map a batch error from [`sequence::apply`] to a card error.
fn map_batch_error(error: BatchError) -> CardError {
    match error {
        BatchError::AlreadyApplied => CardError::AlreadyApplied,
        BatchError::Stale => CardError::StalePreview,
        BatchError::Blocked => CardError::Blocked,
        BatchError::StepFailed(index) => CardError::ApplyFailed(index),
        BatchError::TooManySteps => CardError::TooManySteps,
        BatchError::TooManyTargets => CardError::TooManyTargets,
        BatchError::Empty | BatchError::EmptyTargets | BatchError::BadStep => {
            CardError::ApplyRefused
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::intent::{self, Intent};
    use crate::assistant::movement::MoveDirection;
    use std::collections::BTreeSet;
    use tracedraw_core::document::ShapeKind;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::{Command, PageId, Point, ShapeId, TextSpan};

    fn title(app: &mut App) -> ShapeId {
        app.new_shape(ShapeKind::Text {
            spans: vec![TextSpan::new("标题", "Arial", 24.0)],
            origin: Point::new(30.0, 40.0),
            frame: None,
            align: Default::default(),
            para: Default::default(),
            on_path: None,
        })
        .expect("a title")
    }

    fn rect(app: &mut App) -> ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(10.0, 10.0, 40.0, 30.0),
            radius: 0.0,
            corners: None,
        })
        .expect("a rectangle")
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    fn page_bounds(app: &App, id: ShapeId) -> Rect {
        app.doc().shape_on_page(id).expect("shape on page").bounds()
    }

    fn font_size(app: &App, id: ShapeId) -> f64 {
        let shape = app.doc().find_shape(id).expect("the title");
        let ShapeKind::Text { spans, .. } = &shape.kind else {
            panic!("text expected");
        };
        spans.iter().map(|s| s.size_pt).fold(f64::MIN, f64::max)
    }

    fn text_anchor(app: &App, id: ShapeId) -> Point {
        let shape = app.doc().shape_on_page(id).expect("the title");
        let ShapeKind::Text { origin, .. } = &shape.kind else {
            panic!("text expected");
        };
        shape.transform * *origin
    }

    fn same_rect(a: Rect, b: Rect) -> bool {
        close(a.x0, b.x0) && close(a.y0, b.y0) && close(a.x1, b.x1) && close(a.y1, b.y1)
    }

    fn assert_move_then_font(
        intents: &[Intent],
        direction: MoveDirection,
        distance_mm: f64,
        factor: f64,
    ) {
        assert_eq!(intents.len(), 2, "{intents:?}");
        match &intents[0] {
            Intent::Move {
                direction: found_direction,
                distance_mm: found_distance,
            } => {
                assert_eq!(*found_direction, direction);
                assert!(
                    close(*found_distance, distance_mm),
                    "{found_distance} vs {distance_mm}"
                );
            }
            other => panic!("expected a move, got {other:?}"),
        }
        match &intents[1] {
            Intent::ScaleFont { factor: found_factor } => {
                assert!(close(*found_factor, factor), "{found_factor} vs {factor}");
            }
            other => panic!("expected a font scale, got {other:?}"),
        }
    }

    #[test]
    fn default_cards_render_parseable_chinese_instructions() {
        let mut app = App::headless();
        let id = title(&mut app);
        app.select(vec![id]);

        let title_card = WorkflowCard::for_template(WorkflowTemplate::TitleUpFontScale);
        assert_eq!(
            title_card.params,
            WorkflowParams {
                move_mm: 3.0,
                font_percent: 20.0
            }
        );
        let instruction = title_card.instruction().expect("an instruction");
        assert_eq!(instruction, "把标题上移 3 毫米，字号增加 20%");
        let intents = intent::parse_all(&instruction).expect("the default sentence parses");
        assert_move_then_font(&intents, MoveDirection::Up, 3.0, 1.2);
        assert!(sequence::from_text(&app, &instruction).is_ok());

        let subtitle_card = WorkflowCard::for_template(WorkflowTemplate::SubtitleDownFontScale);
        assert_eq!(
            subtitle_card.params,
            WorkflowParams {
                move_mm: 2.0,
                font_percent: -10.0
            }
        );
        let instruction = subtitle_card.instruction().expect("an instruction");
        assert_eq!(instruction, "把副标题下移 2 毫米，字号减少 10%");
        let intents = intent::parse_all(&instruction).expect("the default sentence parses");
        assert_move_then_font(&intents, MoveDirection::Down, 2.0, 0.9);
        assert!(sequence::from_text(&app, &instruction).is_ok());

        let proof_card = WorkflowCard::for_template(WorkflowTemplate::ProofCopy);
        assert_eq!(proof_card.instruction(), Err(CardError::NoInstruction));
    }

    #[test]
    fn template_ids_and_names_are_stable() {
        let expected = [
            (
                WorkflowTemplate::TitleUpFontScale,
                "title_up_font_scale",
                "标题上移 3mm + 字号 +20%",
                true,
            ),
            (
                WorkflowTemplate::SubtitleDownFontScale,
                "subtitle_down_font_scale",
                "副标题下移 2mm + 字号 -10%",
                true,
            ),
            (
                WorkflowTemplate::ProofCopy,
                "proof_copy",
                "预览并另存校样",
                false,
            ),
        ];
        assert_eq!(WorkflowTemplate::ALL.len(), expected.len());
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for (template, id, name, is_instruction) in expected {
            assert!(WorkflowTemplate::ALL.contains(&template));
            assert_eq!(template.id(), id);
            assert_eq!(template.name(), name);
            assert_eq!(template.is_instruction(), is_instruction);
            assert!(!id.is_empty());
            assert!(
                id.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
                "{id}"
            );
            assert!(!id.starts_with('_') && !id.ends_with('_') && !id.contains("__"), "{id}");
            assert!(!name.is_empty());
            assert!(ids.insert(id), "duplicate template id {id}");
            assert!(names.insert(name), "duplicate template name {name}");
        }
        for template in WorkflowTemplate::ALL {
            assert!(ids.contains(template.id()));
        }
    }

    #[test]
    fn preview_renders_and_leaves_the_app_unchanged() {
        let mut app = App::headless();
        let id = title(&mut app);
        app.select(vec![id]);
        let initial = page_bounds(&app, id);
        let revision = app.engine.revision();
        let undo = app.engine.undo_len();
        let dirty = app.engine.is_dirty();

        let card = WorkflowCard::for_template(WorkflowTemplate::TitleUpFontScale);
        let preview = card.preview(&app).expect("a preview");
        assert_eq!(preview.template(), WorkflowTemplate::TitleUpFontScale);
        let CardPreview::Sequence {
            template,
            params,
            instruction,
            preview: sequence_preview,
        } = &preview
        else {
            panic!("expected a sequence preview");
        };
        assert_eq!(*template, WorkflowTemplate::TitleUpFontScale);
        assert_eq!(*params, card.params);
        assert_eq!(instruction, "把标题上移 3 毫米，字号增加 20%");
        assert_eq!(sequence_preview.steps.len(), 2);
        assert!(sequence_preview.is_valid(&app));
        assert!(close(sequence_preview.steps[0].dy, -3.0));
        assert_eq!(sequence_preview.steps[1].font_before, Some(24.0));
        assert!(close(
            sequence_preview.steps[1].font_after.expect("font after"),
            28.8
        ));

        assert!(close(page_bounds(&app, id).y0, initial.y0));
        assert!(close(font_size(&app, id), 24.0));
        assert_eq!(app.selection, vec![id]);
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(app.engine.undo_len(), undo);
        assert_eq!(app.engine.is_dirty(), dirty);
    }

    #[test]
    fn applying_the_title_card_moves_up_three_mm_and_scales_font_to_28_8() {
        let mut app = App::headless();
        let id = title(&mut app);
        app.select(vec![id]);
        let initial = page_bounds(&app, id);
        let anchor = text_anchor(&app, id);
        let undo_before = app.engine.undo_len();

        let card = WorkflowCard::for_template(WorkflowTemplate::TitleUpFontScale);
        let preview = card.preview(&app).expect("a preview");
        let CardPreview::Sequence {
            preview: sequence_preview,
            ..
        } = &preview
        else {
            panic!("expected a sequence preview");
        };
        let expected_after = sequence_preview.after;
        let moved_before_scale = sequence_preview.steps[0].after;
        assert!(close(moved_before_scale.y0, initial.y0 - 3.0));
        assert!(close(moved_before_scale.x0, initial.x0));
        assert!(close(
            sequence_preview.steps[1].font_after.expect("font after"),
            28.8
        ));

        let outcome = card.apply(&mut app, preview, 1).expect("applied");
        assert_eq!(outcome, CardOutcome::Applied { changed: 1 });
        assert_eq!(app.engine.undo_len(), undo_before + 1);

        let anchor_after = text_anchor(&app, id);
        assert!(close(anchor_after.x, anchor.x), "{anchor_after:?}");
        assert!(close(anchor_after.y, anchor.y - 3.0), "{anchor_after:?}");
        assert!(
            close(font_size(&app, id), 28.8),
            "{}",
            font_size(&app, id)
        );
        assert!(same_rect(page_bounds(&app, id), expected_after));

        app.undo();
        let anchor_restored = text_anchor(&app, id);
        assert!(close(anchor_restored.x, anchor.x));
        assert!(close(anchor_restored.y, anchor.y));
        assert!(close(font_size(&app, id), 24.0));
        assert!(same_rect(page_bounds(&app, id), initial));
    }

    #[test]
    fn custom_params_render_parse_and_apply() {
        let mut app = App::headless();
        let id = title(&mut app);
        app.select(vec![id]);
        let initial = page_bounds(&app, id);
        let anchor = text_anchor(&app, id);

        let params = WorkflowParams {
            move_mm: 12.5,
            font_percent: 35.0,
        };
        let card =
            WorkflowCard::new(WorkflowTemplate::TitleUpFontScale, params).expect("valid params");
        let instruction = card.instruction().expect("an instruction");
        assert_eq!(instruction, "把标题上移 12.5 毫米，字号增加 35%");
        let intents = intent::parse_all(&instruction).expect("the custom sentence parses");
        assert_move_then_font(&intents, MoveDirection::Up, 12.5, 1.35);
        assert!(sequence::from_text(&app, &instruction).is_ok());

        let preview = card.preview(&app).expect("a preview");
        assert_eq!(
            card.apply(&mut app, preview, 11),
            Ok(CardOutcome::Applied { changed: 1 })
        );
        let anchor_after = text_anchor(&app, id);
        assert!(close(anchor_after.x, anchor.x));
        assert!(close(anchor_after.y, anchor.y - 12.5));
        assert!(close(font_size(&app, id), 32.4));

        app.undo();
        assert!(close(font_size(&app, id), 24.0));
        assert!(close(text_anchor(&app, id).y, anchor.y));
        assert!(same_rect(page_bounds(&app, id), initial));

        // Template B uses the increase wording when the percentage is positive.
        let subtitle_params = WorkflowParams {
            move_mm: 4.0,
            font_percent: 15.0,
        };
        let subtitle = WorkflowCard::new(WorkflowTemplate::SubtitleDownFontScale, subtitle_params)
            .expect("valid params");
        let instruction = subtitle.instruction().expect("an instruction");
        assert_eq!(instruction, "把副标题下移 4 毫米，字号增加 15%");
        let intents = intent::parse_all(&instruction).expect("the custom sentence parses");
        assert_move_then_font(&intents, MoveDirection::Down, 4.0, 1.15);
    }

    #[test]
    fn boundary_params_render_instructions_the_parser_accepts() {
        let mut app = App::headless();
        let id = title(&mut app);
        app.select(vec![id]);

        let moves = [MOVE_MM_MIN, 0.5, MOVE_MM_MAX];
        let fonts = [FONT_PERCENT_MIN, -0.5, 0.5, FONT_PERCENT_MAX];
        for template in [
            WorkflowTemplate::TitleUpFontScale,
            WorkflowTemplate::SubtitleDownFontScale,
        ] {
            let direction = match template {
                WorkflowTemplate::TitleUpFontScale => MoveDirection::Up,
                _ => MoveDirection::Down,
            };
            for move_mm in moves {
                for font_percent in fonts {
                    let params = WorkflowParams {
                        move_mm,
                        font_percent,
                    };
                    let card =
                        WorkflowCard::new(template, params).expect("boundary params are valid");
                    let instruction = card.instruction().expect("an instruction");
                    let intents = intent::parse_all(&instruction)
                        .expect("a boundary sentence parses");
                    let factor = if font_percent > 0.0 {
                        1.0 + font_percent / 100.0
                    } else {
                        1.0 - font_percent.abs() / 100.0
                    };
                    assert_move_then_font(&intents, direction, move_mm, factor);
                    assert!(
                        sequence::from_text(&app, &instruction).is_ok(),
                        "{instruction}"
                    );
                    if font_percent < 0.0 {
                        assert!(instruction.contains("字号减少"), "{instruction}");
                    } else {
                        assert!(instruction.contains("字号增加"), "{instruction}");
                    }
                }
            }
        }

        let min_card = WorkflowCard::new(
            WorkflowTemplate::TitleUpFontScale,
            WorkflowParams {
                move_mm: MOVE_MM_MIN,
                font_percent: FONT_PERCENT_MIN,
            },
        )
        .expect("min params");
        assert_eq!(
            min_card.instruction().expect("an instruction"),
            "把标题上移 0.1 毫米，字号减少 90%"
        );
        let max_card = WorkflowCard::new(
            WorkflowTemplate::SubtitleDownFontScale,
            WorkflowParams {
                move_mm: MOVE_MM_MAX,
                font_percent: FONT_PERCENT_MAX,
            },
        )
        .expect("max params");
        assert_eq!(
            max_card.instruction().expect("an instruction"),
            "把副标题下移 1000 毫米，字号增加 500%"
        );
    }

    #[test]
    fn non_finite_params_are_rejected() {
        let app = App::headless();
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let params = WorkflowParams {
                move_mm: bad,
                font_percent: 20.0,
            };
            assert_eq!(
                WorkflowCard::new(WorkflowTemplate::TitleUpFontScale, params),
                Err(CardError::NonFiniteMove),
                "move {bad}"
            );
            let params = WorkflowParams {
                move_mm: 3.0,
                font_percent: bad,
            };
            assert_eq!(
                WorkflowCard::new(WorkflowTemplate::TitleUpFontScale, params),
                Err(CardError::NonFiniteFontPercent),
                "font {bad}"
            );

            let mut card = WorkflowCard::for_template(WorkflowTemplate::TitleUpFontScale);
            card.params = WorkflowParams {
                move_mm: bad,
                font_percent: 20.0,
            };
            assert_eq!(card.instruction(), Err(CardError::NonFiniteMove));
            assert_eq!(card.preview(&app), Err(CardError::NonFiniteMove));
            card.params = WorkflowParams {
                move_mm: 3.0,
                font_percent: bad,
            };
            assert_eq!(card.instruction(), Err(CardError::NonFiniteFontPercent));
            assert_eq!(card.preview(&app), Err(CardError::NonFiniteFontPercent));
        }
    }

    #[test]
    fn out_of_range_and_zero_params_are_rejected() {
        for bad in [0.0, -0.0, -3.0, 0.05, MOVE_MM_MAX + 0.1, 100_000.0] {
            let params = WorkflowParams {
                move_mm: bad,
                font_percent: 20.0,
            };
            assert_eq!(
                WorkflowCard::new(WorkflowTemplate::TitleUpFontScale, params),
                Err(CardError::MoveOutOfRange),
                "move {bad}"
            );
        }
        for bad in [0.0, -0.0] {
            let params = WorkflowParams {
                move_mm: 3.0,
                font_percent: bad,
            };
            assert_eq!(
                WorkflowCard::new(WorkflowTemplate::TitleUpFontScale, params),
                Err(CardError::FontPercentZero),
                "font {bad}"
            );
        }
        for bad in [-90.1, -100.0, -200.0, 500.1, 1000.0] {
            let params = WorkflowParams {
                move_mm: 3.0,
                font_percent: bad,
            };
            assert_eq!(
                WorkflowCard::new(WorkflowTemplate::TitleUpFontScale, params),
                Err(CardError::FontPercentOutOfRange),
                "font {bad}"
            );
        }
        for (move_mm, font_percent) in [
            (MOVE_MM_MIN, FONT_PERCENT_MIN),
            (MOVE_MM_MAX, FONT_PERCENT_MAX),
        ] {
            let params = WorkflowParams {
                move_mm,
                font_percent,
            };
            assert!(
                WorkflowCard::new(WorkflowTemplate::TitleUpFontScale, params).is_ok(),
                "{move_mm} {font_percent}"
            );
        }

        let bad = WorkflowParams {
            move_mm: f64::NAN,
            font_percent: 20.0,
        };
        assert_eq!(
            WorkflowCard::new(WorkflowTemplate::ProofCopy, bad),
            Err(CardError::NonFiniteMove)
        );
    }

    #[test]
    fn preview_without_selection_reports_no_selection() {
        let mut app = App::headless();
        let _id = title(&mut app);
        let card = WorkflowCard::for_template(WorkflowTemplate::TitleUpFontScale);
        assert_eq!(card.preview(&app), Err(CardError::NoSelection));
        assert_eq!(CardError::NoSelection.code(), "no_selection");

        let empty = App::headless();
        assert_eq!(card.preview(&empty), Err(CardError::NoSelection));

        let proof = WorkflowCard::for_template(WorkflowTemplate::ProofCopy);
        let preview = proof.preview(&empty).expect("a proof preview");
        assert_eq!(preview.template(), WorkflowTemplate::ProofCopy);
    }

    #[test]
    fn non_text_selection_cannot_scale_font() {
        let mut app = App::headless();
        let id = rect(&mut app);
        app.select(vec![id]);
        let initial = page_bounds(&app, id);
        let undo = app.engine.undo_len();
        let revision = app.engine.revision();

        let card = WorkflowCard::for_template(WorkflowTemplate::TitleUpFontScale);
        assert_eq!(card.preview(&app), Err(CardError::StepFailed(1)));
        let subtitle = WorkflowCard::for_template(WorkflowTemplate::SubtitleDownFontScale);
        assert_eq!(subtitle.preview(&app), Err(CardError::StepFailed(1)));

        assert!(same_rect(page_bounds(&app, id), initial));
        assert_eq!(app.engine.undo_len(), undo);
        assert_eq!(app.engine.revision(), revision);
    }

    #[test]
    fn locked_hidden_and_layer_locked_selections_are_blocked() {
        let mut app = App::headless();
        let id = title(&mut app);
        app.select(vec![id]);
        let card = WorkflowCard::for_template(WorkflowTemplate::TitleUpFontScale);
        let initial = page_bounds(&app, id);

        app.run(Command::SetLocked {
            shapes: vec![id],
            locked: true,
        });
        assert_eq!(card.preview(&app), Err(CardError::Blocked));
        app.run(Command::SetLocked {
            shapes: vec![id],
            locked: false,
        });

        app.run(Command::SetVisible {
            shapes: vec![id],
            visible: false,
        });
        assert_eq!(card.preview(&app), Err(CardError::Blocked));
        app.run(Command::SetVisible {
            shapes: vec![id],
            visible: true,
        });

        let layer = app.active_layer().expect("an active layer");
        app.run(Command::SetLayerLocked {
            layer,
            locked: true,
        });
        assert_eq!(card.preview(&app), Err(CardError::Blocked));
        app.run(Command::SetLayerLocked {
            layer,
            locked: false,
        });

        let undo_before_preview = app.engine.undo_len();
        let revision = app.engine.revision();
        assert!(card.preview(&app).is_ok());
        assert_eq!(app.engine.undo_len(), undo_before_preview);
        assert_eq!(app.engine.revision(), revision);
        assert!(same_rect(page_bounds(&app, id), initial));
        assert!(close(font_size(&app, id), 24.0));
    }

    #[test]
    fn mixed_selection_moves_everything_and_scales_only_the_text() {
        let mut app = App::headless();
        let box_id = rect(&mut app);
        let text_id = title(&mut app);
        app.select(vec![box_id, text_id]);
        let box_initial = page_bounds(&app, box_id);
        let text_initial = text_anchor(&app, text_id);

        let card = WorkflowCard::for_template(WorkflowTemplate::TitleUpFontScale);
        let preview = card.preview(&app).expect("a preview");
        let CardPreview::Sequence {
            preview: sequence_preview,
            ..
        } = &preview
        else {
            panic!("expected a sequence preview");
        };
        assert_eq!(sequence_preview.steps.len(), 2);
        assert_eq!(sequence_preview.steps[0].ids, vec![box_id, text_id]);
        assert_eq!(sequence_preview.steps[1].ids, vec![text_id]);
        let expected_after = sequence_preview.after;

        assert_eq!(
            card.apply(&mut app, preview, 21),
            Ok(CardOutcome::Applied { changed: 2 })
        );
        let box_after = page_bounds(&app, box_id);
        assert!(close(box_after.y0, box_initial.y0 - 3.0));
        assert!(close(box_after.y1, box_initial.y1 - 3.0));
        let text_after = text_anchor(&app, text_id);
        assert!(close(text_after.y, text_initial.y - 3.0));
        assert!(close(font_size(&app, text_id), 28.8));
        let union = page_bounds(&app, box_id).union(page_bounds(&app, text_id));
        assert!(same_rect(union, expected_after));

        app.undo();
        assert!(close(font_size(&app, text_id), 24.0));
        assert!(same_rect(page_bounds(&app, box_id), box_initial));
        assert!(close(text_anchor(&app, text_id).y, text_initial.y));
    }

    #[test]
    fn stale_preview_is_refused_without_changing_the_drawing() {
        let mut app = App::headless();
        let id = title(&mut app);
        app.select(vec![id]);
        let card = WorkflowCard::for_template(WorkflowTemplate::TitleUpFontScale);
        let initial = page_bounds(&app, id);
        let undo = app.engine.undo_len();

        let preview = card.preview(&app).expect("a preview");
        app.select(vec![]);
        assert_eq!(
            card.apply(&mut app, preview, 31),
            Err(CardError::StalePreview)
        );
        assert!(same_rect(page_bounds(&app, id), initial));
        assert!(close(font_size(&app, id), 24.0));
        assert_eq!(app.engine.undo_len(), undo);

        app.select(vec![id]);
        let preview = card.preview(&app).expect("a preview");
        app.run(Command::SetTitle {
            title: "changed".to_string(),
        });
        let revision = app.engine.revision();
        let undo = app.engine.undo_len();
        assert_eq!(
            card.apply(&mut app, preview, 32),
            Err(CardError::StalePreview)
        );
        assert!(same_rect(page_bounds(&app, id), initial));
        assert!(close(font_size(&app, id), 24.0));
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(app.engine.undo_len(), undo);
    }

    #[test]
    fn duplicate_plan_id_is_refused_without_a_second_change() {
        let mut app = App::headless();
        let id = title(&mut app);
        app.select(vec![id]);
        let anchor = text_anchor(&app, id);
        let card = WorkflowCard::for_template(WorkflowTemplate::TitleUpFontScale);

        let preview = card.preview(&app).expect("a preview");
        assert_eq!(
            card.apply(&mut app, preview, 41),
            Ok(CardOutcome::Applied { changed: 1 })
        );
        let undo_after_first = app.engine.undo_len();
        assert!(close(font_size(&app, id), 28.8));
        let moved_once = text_anchor(&app, id);
        assert!(close(moved_once.y, anchor.y - 3.0));

        let preview = card.preview(&app).expect("another preview");
        assert_eq!(
            card.apply(&mut app, preview, 41),
            Err(CardError::AlreadyApplied)
        );
        assert_eq!(app.engine.undo_len(), undo_after_first);
        assert!(close(font_size(&app, id), 28.8));
        let still_once = text_anchor(&app, id);
        assert!(close(still_once.x, moved_once.x));
        assert!(close(still_once.y, moved_once.y));

        app.undo();
        assert!(close(font_size(&app, id), 24.0));
        assert!(close(text_anchor(&app, id).y, anchor.y));
    }

    #[test]
    fn preview_and_apply_mismatches_are_typed() {
        let mut app = App::headless();
        let id = title(&mut app);
        app.select(vec![id]);
        let card = WorkflowCard::for_template(WorkflowTemplate::TitleUpFontScale);
        let initial = page_bounds(&app, id);

        let preview = card.preview(&app).expect("a preview");
        let edited = WorkflowCard::new(
            WorkflowTemplate::TitleUpFontScale,
            WorkflowParams {
                move_mm: 5.0,
                font_percent: 20.0,
            },
        )
        .expect("valid params");
        assert_eq!(
            edited.apply(&mut app, preview, 51),
            Err(CardError::PreviewMismatch)
        );
        assert!(same_rect(page_bounds(&app, id), initial));
        assert!(close(font_size(&app, id), 24.0));

        let preview = card.preview(&app).expect("a preview");
        let other = WorkflowCard::for_template(WorkflowTemplate::SubtitleDownFontScale);
        assert_eq!(
            other.apply(&mut app, preview, 52),
            Err(CardError::PreviewMismatch)
        );

        let proof_card = WorkflowCard::for_template(WorkflowTemplate::ProofCopy);
        let proof_preview = proof_card.preview(&app).expect("a proof preview");
        assert_eq!(
            card.apply(&mut app, proof_preview, 53),
            Err(CardError::PreviewMismatch)
        );

        let preview = card.preview(&app).expect("a preview");
        assert_eq!(
            proof_card.apply(&mut app, preview, 54),
            Err(CardError::PreviewMismatch)
        );
        assert!(same_rect(page_bounds(&app, id), initial));
        assert!(close(font_size(&app, id), 24.0));

        // A proof preview is stale once the current page or page count changed.
        let proof_preview = proof_card.preview(&app).expect("a proof preview");
        app.add_page();
        assert_eq!(
            proof_card.apply(&mut app, proof_preview, 55),
            Err(CardError::StalePreview)
        );
    }

    #[test]
    fn proof_preview_describes_the_current_page_without_mutation() {
        let mut app = App::headless();
        let id = title(&mut app);
        app.select(vec![id]);
        let card = WorkflowCard::for_template(WorkflowTemplate::ProofCopy);
        assert_eq!(card.instruction(), Err(CardError::NoInstruction));

        let revision = app.engine.revision();
        let undo = app.engine.undo_len();
        let dirty = app.engine.is_dirty();
        let preview = card.preview(&app).expect("a proof preview");
        assert_eq!(preview.template(), WorkflowTemplate::ProofCopy);
        let CardPreview::Proof(descriptor) = preview else {
            panic!("expected a proof preview");
        };
        assert_eq!(
            descriptor,
            ProofDescriptor {
                page: 1,
                pages: 1
            }
        );
        assert_eq!(descriptor.target_pages(), vec![1]);
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(app.engine.undo_len(), undo);
        assert_eq!(app.engine.is_dirty(), dirty);
        assert_eq!(app.selection, vec![id]);

        app.add_page();
        let second = card.preview(&app).expect("a proof preview on page two");
        let CardPreview::Proof(descriptor) = second else {
            panic!("expected a proof preview");
        };
        assert_eq!(
            descriptor,
            ProofDescriptor {
                page: 2,
                pages: 2
            }
        );
        assert_eq!(descriptor.target_pages(), vec![2]);

        app.goto_page(0);
        let first = card.preview(&app).expect("a proof preview on page one again");
        let CardPreview::Proof(descriptor) = first else {
            panic!("expected a proof preview");
        };
        assert_eq!(
            descriptor,
            ProofDescriptor {
                page: 1,
                pages: 2
            }
        );
        assert_eq!(descriptor.target_pages(), vec![1]);
    }

    #[test]
    fn proof_apply_requires_the_host_and_touches_nothing() {
        let mut app = App::headless();
        let id = title(&mut app);
        app.select(vec![id]);
        let card = WorkflowCard::for_template(WorkflowTemplate::ProofCopy);
        let preview = card.preview(&app).expect("a proof preview");
        let revision = app.engine.revision();
        let undo = app.engine.undo_len();
        let dirty = app.engine.is_dirty();
        let selection = app.selection.clone();
        let file = app.file.clone();

        let outcome = card.apply(&mut app, preview, 61).expect("an outcome");
        assert_eq!(
            outcome,
            CardOutcome::HostActionRequired(HostAction::SaveProofCopy { page: 1, pages: 1 })
        );
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(app.engine.undo_len(), undo);
        assert_eq!(app.engine.is_dirty(), dirty);
        assert_eq!(app.selection, selection);
        assert_eq!(app.file, file);
        assert!(close(font_size(&app, id), 24.0));
    }

    #[test]
    fn proof_preview_refuses_missing_drawing_or_page() {
        let card = WorkflowCard::for_template(WorkflowTemplate::ProofCopy);

        // The welcome screen shows no drawing.
        let mut app = App::headless();
        app.show_welcome = true;
        assert_eq!(card.preview(&app), Err(CardError::NoDrawing));

        // A closed drawing leaves no drawing shown either.
        let mut closed = App::headless();
        closed.close_active_document();
        assert_eq!(card.preview(&closed), Err(CardError::NoDrawing));

        // A preview becomes unusable when the drawing goes away before apply.
        app.show_welcome = false;
        let preview = card.preview(&app).expect("a proof preview");
        app.show_welcome = true;
        assert_eq!(
            card.apply(&mut app, preview, 71),
            Err(CardError::NoDrawing)
        );
        app.show_welcome = false;

        // A page id that is not part of the drawing.
        app.page = PageId(u64::MAX);
        assert_eq!(card.preview(&app), Err(CardError::NoPage));
    }

    #[test]
    fn sequence_and_batch_errors_map_to_typed_card_errors() {
        let app = App::headless();
        assert_eq!(
            map_sequence_error(&app, SequenceError::Empty),
            CardError::BadInstruction
        );
        assert_eq!(
            map_sequence_error(&app, SequenceError::Parse(ParseError::BadPercent)),
            CardError::Parse(ParseError::BadPercent)
        );
        assert_eq!(
            map_sequence_error(&app, SequenceError::Blocked),
            CardError::NoSelection
        );
        assert_eq!(
            map_sequence_error(&app, SequenceError::TooManySteps),
            CardError::TooManySteps
        );
        assert_eq!(
            map_sequence_error(&app, SequenceError::TooManyTargets),
            CardError::TooManyTargets
        );
        assert_eq!(
            map_sequence_error(&app, SequenceError::StepFailed(4)),
            CardError::StepFailed(4)
        );

        let mut locked = App::headless();
        let id = title(&mut locked);
        locked.select(vec![id]);
        locked.run(Command::SetLocked {
            shapes: vec![id],
            locked: true,
        });
        assert_eq!(
            map_sequence_error(&locked, SequenceError::Blocked),
            CardError::Blocked
        );

        assert_eq!(
            map_batch_error(BatchError::AlreadyApplied),
            CardError::AlreadyApplied
        );
        assert_eq!(map_batch_error(BatchError::Stale), CardError::StalePreview);
        assert_eq!(map_batch_error(BatchError::Blocked), CardError::Blocked);
        assert_eq!(
            map_batch_error(BatchError::StepFailed(2)),
            CardError::ApplyFailed(2)
        );
        assert_eq!(
            map_batch_error(BatchError::TooManySteps),
            CardError::TooManySteps
        );
        assert_eq!(
            map_batch_error(BatchError::TooManyTargets),
            CardError::TooManyTargets
        );
        assert_eq!(map_batch_error(BatchError::Empty), CardError::ApplyRefused);
        assert_eq!(
            map_batch_error(BatchError::EmptyTargets),
            CardError::ApplyRefused
        );
        assert_eq!(map_batch_error(BatchError::BadStep), CardError::ApplyRefused);
    }

    #[test]
    fn error_codes_are_unique_and_display_is_english() {
        let cases: [(CardError, &str); 20] = [
            (CardError::NoInstruction, "no_instruction"),
            (CardError::NonFiniteMove, "non_finite_move"),
            (CardError::MoveOutOfRange, "move_out_of_range"),
            (CardError::NonFiniteFontPercent, "non_finite_font_percent"),
            (CardError::FontPercentZero, "font_percent_zero"),
            (
                CardError::FontPercentOutOfRange,
                "font_percent_out_of_range",
            ),
            (CardError::BadInstruction, "bad_instruction"),
            (
                CardError::Parse(ParseError::MissingPercent),
                "parse_error",
            ),
            (CardError::NoDrawing, "no_drawing"),
            (CardError::NoPage, "no_page"),
            (CardError::NoSelection, "no_selection"),
            (CardError::Blocked, "blocked"),
            (CardError::StepFailed(1), "step_failed"),
            (CardError::TooManySteps, "too_many_steps"),
            (CardError::TooManyTargets, "too_many_targets"),
            (CardError::PreviewMismatch, "preview_mismatch"),
            (CardError::StalePreview, "stale_preview"),
            (CardError::AlreadyApplied, "already_applied"),
            (CardError::ApplyFailed(2), "apply_failed"),
            (CardError::ApplyRefused, "apply_refused"),
        ];
        let total = cases.len();
        let mut codes = BTreeSet::new();
        for (error, expected) in cases {
            assert_eq!(error.code(), expected, "{error:?}");
            let code = error.code();
            assert!(!code.is_empty());
            assert!(
                code.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
                "{code}"
            );
            assert!(
                !code.starts_with('_') && !code.ends_with('_') && !code.contains("__"),
                "{code}"
            );
            assert!(codes.insert(code), "duplicate code {code}");
            let text = error.to_string();
            assert!(!text.is_empty(), "{error:?}");
            assert!(text.is_ascii(), "{text}");
            assert!(text.chars().all(|c| !c.is_control()), "{text}");
            let _: &dyn std::error::Error = &error;
        }
        assert_eq!(codes.len(), total);
        assert!(CardError::StepFailed(3).to_string().contains('3'));
        assert!(CardError::ApplyFailed(4).to_string().contains('4'));
        assert_ne!(
            CardError::Parse(ParseError::Zero).to_string(),
            CardError::Parse(ParseError::BadNumber).to_string()
        );
    }
}
