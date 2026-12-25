//! Commands: every mutation of a document is one of these. The UI, the CLI
//! and the control channel all build commands and hand them to the
//! [`crate::Engine`], which applies them and records history.

use crate::document::{
    ColorStyle, Guide, Layer, MasterPage, MasterScope, Metadata, ObjectStyle, Page, Shadow, Shape, ShapeKind,
    Symbol,
};
use crate::geometry::{Affine, BezPath, PathEl, Size};
use crate::id::{LayerId, PageId, ShapeId};
use crate::style::{Fill, Stroke};
use crate::Color;
use crate::{Document, Error, PageRanges, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    /// Read-only selection query. Run through the engine and retrieve its
    /// result with `Engine::take_selection_result`; drawing history is untouched.
    SelectSame {
        page: PageId,
        references: Vec<ShapeId>,
        active_layer: Option<LayerId>,
        options: crate::select_same::SelectSameOptions,
    },
    // Document
    SetTitle {
        title: String,
    },
    /// The drawing's own name and value pairs (#4137).
    SetDocumentData {
        data: Vec<(String, String)>,
    },
    /// A layer's own colour, which Wireframe can draw its objects in
    /// (#5799); `None` takes it away.
    SetLayerColor {
        layer: LayerId,
        color: Option<crate::Color>,
    },

    // Pages
    AddPage {
        name: Option<String>,
        size: Size,
        /// The name of the page's first layer ("Layer 1" when none).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
    },
    /// A page of `size` put at index `at` (past the end: at the end) with
    /// one layer holding `shapes`, which get fresh ids: the pages of
    /// another file brought in by File > Import, several in one undo
    /// step.
    InsertPage {
        at: usize,
        name: Option<String>,
        size: Size,
        /// The name of the page's layer ("Layer 1" when none).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        shapes: Vec<Shape>,
    },
    DeletePage {
        page: PageId,
    },
    ResizePage {
        page: PageId,
        size: Size,
    },

    // Layers
    AddLayer {
        page: PageId,
        name: String,
    },
    AddMasterLayer {
        name: String,
        scope: MasterScope,
    },
    /// The master page's desktop layer (D#4399), for a drawing that lacks
    /// one (made before it existed, or opened from another format):
    /// objects on it show and can be picked from every page. Does nothing
    /// when the drawing has one already.
    AddDesktopLayer {
        name: String,
    },
    /// A guides layer (#5810) on `page`, or on the master page (every
    /// page) when `None`, unless it has one already.
    AddGuidesLayer {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        page: Option<PageId>,
        name: String,
    },
    /// A master layer constrained to document page positions.
    AddRangeLayer {
        name: String,
        page_range: PageRanges,
    },
    SetLayerScope {
        layer: LayerId,
        scope: MasterScope,
    },
    /// Limit a master layer to document page positions, or clear its limit.
    /// A new master page (#4733) with its master layers: one for every
    /// page it is applied to, or with `facing` one for its left pages and
    /// one for its right pages. `based_on` copies the objects of that
    /// master page's layers. It is applied to no page yet.
    AddMasterPage {
        prefix: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        facing: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        based_on: Option<String>,
    },
    /// Delete master page `prefix` and its master layers; its pages are
    /// left without a master page.
    DeleteMasterPage {
        prefix: String,
    },
    /// Give master page `prefix` another prefix and name.
    RenameMasterPage {
        prefix: String,
        new_prefix: String,
        #[serde(default)]
        name: String,
    },
    /// Apply master page `prefix` to `pages`, taking them from any other
    /// master page (`None`: no master page).
    ApplyMasterPage {
        pages: Vec<PageId>,
        prefix: Option<String>,
    },
    /// Add a master layer to master page `prefix`, on top of its layers.
    AddMasterPageLayer {
        prefix: String,
        name: String,
        #[serde(default)]
        scope: MasterScope,
    },
    SetLayerPageRange {
        layer: LayerId,
        page_range: Option<PageRanges>,
    },
    /// A master layer in front of the pages' own layers, or behind them
    /// (#1132).
    SetLayerInFront {
        layer: LayerId,
        in_front: bool,
    },
    SetLayerPrintable {
        layer: LayerId,
        printable: bool,
    },
    SetPageBackground {
        page: PageId,
        background: Option<Fill>,
    },
    SetMetadata {
        metadata: Metadata,
    },
    /// The CMYK profile the drawing carries (`None`: the default one).
    SetCmykProfile {
        profile: Option<crate::document::DocumentProfile>,
    },
    /// The node types chosen for curve `shape` (node element index to
    /// type), replacing the ones it had.
    SetNodeTypes {
        shape: ShapeId,
        types: std::collections::BTreeMap<usize, crate::nodes::NodeType>,
    },
    /// Store `shapes` as selection group `number` (0 to 9); no shapes
    /// removes the group.
    SetSelectionGroup {
        number: u8,
        shapes: Vec<ShapeId>,
    },
    /// Replace the Time Tracker records. This never becomes an undo step
    /// and does not mark the drawing changed (see [`Command::outside_history`]).
    SetTimeTracker {
        tracker: crate::document::TimeTracker,
    },
    /// Keep the view the drawing is saved with (#1134). Like
    /// [`Command::SetTimeTracker`] it never becomes an undo step and does
    /// not mark the drawing changed.
    SetSavedView {
        view: Option<crate::document::SavedView>,
    },
    /// Replace the review comments. Comments on pages that are gone are
    /// dropped; ids are kept, and repeated or missing (0) ones get a free
    /// number.
    SetComments {
        comments: Vec<crate::document::Comment>,
    },
    /// Replace the object styles. Styles without an id get a free one;
    /// objects linked to a style take its parts again, and links to a
    /// style that is gone are dropped.
    SetObjectStyles {
        styles: Vec<ObjectStyle>,
    },
    /// Link objects to an object style and give them its parts; `None`
    /// breaks their links and leaves their properties as they are.
    LinkObjectStyle {
        shapes: Vec<ShapeId>,
        style: Option<u32>,
    },
    /// Replace the fill and outline new objects get. A fill or outline
    /// colour that changed from the default black is the user's own and
    /// stops following the drawing's colour mode
    /// ([`crate::document::ObjectDefaults::settled`]).
    SetObjectDefaults {
        defaults: crate::document::ObjectDefaults,
    },
    SetColorStyles {
        styles: Vec<ColorStyle>,
    },
    SetDocumentPalette {
        colors: Vec<Color>,
    },
    /// The names the document palette gives its colours (#2187),
    /// replacing the ones it had.
    SetDocumentPaletteNames {
        names: Vec<crate::document::PaletteName>,
    },
    /// The drawing's spot inks, replacing the ones it had.
    SetInks {
        inks: Vec<crate::document::Ink>,
    },
    /// Draw clip frame `shape` as an opacity mask (`None`: a hard clip).
    SetOpacityMask {
        shape: ShapeId,
        mask: Option<crate::document::OpacityMask>,
    },
    /// How group `shape` puts its members together (`None`: one after
    /// another, as plain groups do).
    SetGroupLook {
        shape: ShapeId,
        look: Option<crate::document::GroupLook>,
    },
    /// Stretch zones of symbol `index` (`None`: an instance stretches as
    /// a whole).
    SetSymbolScaleGrid {
        index: usize,
        grid: Option<crate::document::ScaleGrid>,
    },
    /// Bitmap effects (and their picture) on a vector object; `None`
    /// removes them.
    SetRasterFx {
        shape: ShapeId,
        fx: Option<Box<crate::document::RasterFx>>,
    },
    AddSymbol {
        symbol: Symbol,
    },
    /// Replace the objects of symbol `index` (Edit Symbol): every
    /// instance draws the new ones. The symbol keeps its name. A
    /// definition that would draw an instance of the symbol itself, at
    /// any depth, is refused.
    SetSymbolShape {
        index: usize,
        shape: Shape,
    },
    /// Rename symbol `index` (double-click its name in the Symbols panel).
    SetSymbolName {
        index: usize,
        name: String,
    },
    /// Replace objects where they stand: each `(id, shape)` swaps the
    /// object of that id for the shape given, keeping its place in its
    /// layer, group or clip frame and its order among the neighbours
    /// (Symbolize Similar puts each instance where its group was).
    ReplaceShapes {
        replacements: Vec<(ShapeId, Shape)>,
    },
    /// Merge symbol `from` into symbol `to` (Replace Symbol): every
    /// instance of `from`, on any page or master layer, in groups, clip
    /// frames and inside other symbols' definitions, becomes an instance
    /// of `to`; the definition of `from` goes and the indices after it
    /// shift down. One undo step. A symbol cannot merge into itself, nor
    /// into one whose definition draws it.
    MergeSymbols { from: usize, to: usize },
    /// Move a page to another index (Page Sorter drag).
    MovePage {
        page: PageId,
        to: usize,
    },
    DeleteLayer {
        layer: LayerId,
    },
    SetLayerVisible {
        layer: LayerId,
        visible: bool,
    },
    SetLayerLocked {
        layer: LayerId,
        locked: bool,
    },

    // Shapes
    /// Insert a shape at the top of a layer. The shape's id must come from
    /// `Document::ids_mut().shape()` so it stays unique.
    AddShape {
        layer: LayerId,
        shape: Shape,
    },
    DeleteShapes {
        shapes: Vec<ShapeId>,
    },
    /// Pre-multiply the given transform onto each shape's transform
    /// (i.e. apply it in page space).
    TransformShapes {
        shapes: Vec<ShapeId>,
        transform: Affine,
    },
    /// Multiply the lengths of each shape's effects (shadow offset and
    /// blur, contour distance, extrusion depth and the rest) by `factor`,
    /// as after a resize by that much.
    ScaleEffects {
        shapes: Vec<ShapeId>,
        factor: f64,
    },
    SetFill {
        shapes: Vec<ShapeId>,
        fill: Fill,
    },
    SetStroke {
        shapes: Vec<ShapeId>,
        stroke: Option<Stroke>,
    },
    /// Copy only `fields` of `stroke` to each shape's own outline (and to
    /// everything inside a group), keeping its other values; a shape
    /// without an outline gets the default outline with those fields.
    PatchStroke {
        shapes: Vec<ShapeId>,
        stroke: Stroke,
        fields: Vec<crate::patch::StrokeField>,
    },
    /// Copy only `fields` of `fill` to each shape's own fill, as
    /// [`crate::patch::patch_fill`] does.
    PatchFill {
        shapes: Vec<ShapeId>,
        fill: Fill,
        fields: Vec<crate::patch::FillField>,
    },
    /// Each object's fill colour becomes its outline colour and its
    /// outline colour its solid fill; objects inside groups each on their
    /// own. An object without an outline loses its fill, one without a
    /// fill its outline; a fill that is not one colour (a gradient, a
    /// pattern) gives the outline the colour it shows in previews. The
    /// drawing is walked once whatever the number of objects.
    SwapColors {
        shapes: Vec<ShapeId>,
    },
    SetShapeKind {
        shape: ShapeId,
        kind: ShapeKind,
    },
    SetShapeName {
        shape: ShapeId,
        name: Option<String>,
    },
    /// Mark texts as headings of the tables of contents at `level`, 1 to
    /// 3, or as no heading (`None`), #1660. Levels out of range read as
    /// none.
    SetTocLevel {
        shapes: Vec<ShapeId>,
        level: Option<u8>,
    },
    /// A B-spline's control points (local space; two at least): the
    /// curve's outline becomes their spline, open or closed as the curve
    /// is, and the Shape tool edits them (see [`Shape::spline`]).
    SetSpline {
        shape: ShapeId,
        points: Vec<crate::geometry::Point>,
        /// Which points are fixed (see [`Shape::spline_fixed`]); `None`
        /// keeps the curve's own flags when the number of points stays,
        /// else every point floats (#1758).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fixed: Option<Vec<bool>>,
    },
    /// A shape of the Common Shapes tool drawn again (#4045): the curve's
    /// outline becomes `path` (local space, closed) and it keeps `params`
    /// (see [`Shape::common_shape`]), so its handles show where the new
    /// settings put them.
    SetCommonShape {
        shape: ShapeId,
        params: Box<crate::document::CommonShapeParams>,
        path: crate::geometry::BezPath,
    },
    /// A QR code object's settings (its children are set with
    /// [`Command::SetShapeKind`] in the same step).
    SetQrCode {
        shape: ShapeId,
        qr: Option<Box<crate::document::QrCode>>,
    },
    /// Move a shape to another layer and position (z-order).
    Reorder {
        shape: ShapeId,
        layer: LayerId,
        index: usize,
    },
    Group {
        shapes: Vec<ShapeId>,
    },
    Ungroup {
        group: ShapeId,
    },
    SetOpacity {
        shapes: Vec<ShapeId>,
        opacity: f64,
    },
    SetLocked {
        shapes: Vec<ShapeId>,
        locked: bool,
    },
    /// Hide or show objects (Object > Hide); hidden objects are not drawn
    /// and cannot be selected on the canvas, only in the Objects docker.
    SetVisible {
        shapes: Vec<ShapeId>,
        visible: bool,
    },
    /// Replace the live effect stack of a shape.
    SetEffects {
        shape: ShapeId,
        effects: Vec<crate::live::Effect>,
    },
    /// The effect stack and the opacity of each of many objects, as a
    /// transparency set on a selection gives them: found in one walk of
    /// the drawing, where a [`Command::SetEffects`] and a
    /// [`Command::SetOpacity`] for each object searched it twice each
    /// (a transparency slider dragged over 2000 objects, #1335).
    SetEffectsAndOpacity {
        changes: Vec<EffectsAndOpacity>,
    },
    /// The whole effect stack of `shape`: the effects drawn and the ones
    /// switched off (see `Shape::effect_stack`).
    SetEffectStack {
        shape: ShapeId,
        effects: Vec<crate::live::Effect>,
        parked: Vec<crate::document::ParkedEffect>,
    },
    /// The further fills and outlines of `shapes`, replacing theirs.
    SetExtraPaint {
        shapes: Vec<ShapeId>,
        fills: Vec<Fill>,
        strokes: Vec<Stroke>,
        /// The further fills' looks of their own (`Shape::fill_looks`);
        /// `None` keeps them, as many as there are fills.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        looks: Option<Vec<crate::document::FillLook>>,
    },
    SetOverprint {
        shapes: Vec<ShapeId>,
        fill: Option<bool>,
        outline: Option<bool>,
    },
    SetLink {
        shapes: Vec<ShapeId>,
        link: Option<String>,
    },
    SetWrapText {
        shapes: Vec<ShapeId>,
        wrap: bool,
    },
    /// Link the text content of `shapes` (two texts or more, #1568): from
    /// now on they hold the same characters, each with its own looks (see
    /// [`crate::linked_text`]). The others take the characters of the
    /// first; a text already linked brings its whole link along.
    LinkTextContent {
        shapes: Vec<ShapeId>,
    },
    /// Take `shapes` out of their content links; each keeps the text it
    /// shows. A text left alone in its link leaves it too.
    UnlinkTextContent {
        shapes: Vec<ShapeId>,
    },
    /// How the fills of `shapes` cover overlapping contours (#1211).
    SetFillRule {
        shapes: Vec<ShapeId>,
        rule: crate::shaping::FillRule,
    },
    /// Turn wrapping on for `shapes` with this wrap style and offset.
    SetWrapStyle {
        shapes: Vec<ShapeId>,
        style: crate::text_flow::TextWrap,
    },
    SetObjectData {
        shape: ShapeId,
        data: Vec<(String, String)>,
    },
    /// A bitmap's colour mode and the ink channels it prints from
    /// ([`Shape::cmyk_bitmap`], [`Shape::picture_inks`]): a picture read
    /// back from a CMYK file (#1834). Other kinds of object are refused.
    SetPictureInks {
        shape: ShapeId,
        cmyk: bool,
        inks: Option<Box<crate::picture_inks::PictureInks>>,
    },
    /// Set the text in font family `from` in family `to` throughout the
    /// drawing: every span of every text and table cell, on every layer,
    /// in groups, clip frames and symbols (a missing font replaced for
    /// good, #936).
    ReplaceFontFamily {
        from: String,
        to: String,
    },
    /// Convert every colour of `shapes` (empty: the whole drawing, with
    /// the pages' backgrounds and the symbols) to `to` through the colour
    /// engine; spot colours too when `spots` (#972).
    ConvertColors {
        shapes: Vec<ShapeId>,
        to: crate::color_convert::ColorTarget,
        #[serde(default)]
        spots: bool,
    },
    /// Recolour every colour of `shapes` (any depth) by `recolor`: hue,
    /// saturation, lightness or a tint, each colour keeping its lightness
    /// next to the others (see `recolor.rs`).
    Recolor {
        shapes: Vec<ShapeId>,
        recolor: crate::recolor::Recolor,
    },
    /// Change every use of the first colour of each pair in the drawing
    /// to the second, all pairs at once (a swap needs no third colour):
    /// objects follow a colour style that changes (#778).
    ReplaceColors {
        pairs: Vec<(crate::Color, crate::Color)>,
        /// Only these objects (any depth inside them); empty: the whole
        /// drawing (#3534).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        shapes: Vec<ShapeId>,
        /// Every use, or only fills or only outlines (#4704).
        #[serde(default, skip_serializing_if = "crate::color_convert::ColorParts::is_all")]
        parts: crate::color_convert::ColorParts,
    },
    /// Move `shapes` directly in front of (or behind) `reference` in its layer.
    OrderRelative {
        shapes: Vec<ShapeId>,
        reference: ShapeId,
        in_front: bool,
    },
    /// Move `shapes` (lying on layers or in groups, at any depth) next
    /// to `reference`, in front of it or behind it, in whatever holds it:
    /// its layer or its group (#2672). Each object stays where it shows
    /// on the page. Objects in a clip frame, the reference itself, and a
    /// group holding the reference stay where they are; a group left
    /// with nothing goes.
    PlaceBeside {
        shapes: Vec<ShapeId>,
        reference: ShapeId,
        in_front: bool,
    },
    /// Move `shapes` into the group `group`, over its objects (#2672);
    /// otherwise like [`Command::PlaceBeside`].
    PlaceInGroup {
        shapes: Vec<ShapeId>,
        group: ShapeId,
    },
    /// Reverse the stacking order of the given shapes among themselves.
    ReverseOrder {
        shapes: Vec<ShapeId>,
    },
    /// Merge several shapes into one curve (even-odd fill), like Ctrl+L.
    Combine {
        shapes: Vec<ShapeId>,
        /// The part whose fill, outline and transparency the curve takes
        /// (the one picked last, as Weld does, #5826); `None` for the
        /// part on top.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style: Option<ShapeId>,
    },
    /// Split a curve into one object per subpath, like Ctrl+K.
    BreakApart {
        shape: ShapeId,
    },
    /// Break Apart that keeps each hole with the part around it: a
    /// letter's counter stays in the letter (#3700).
    BreakApartKeepHoles {
        shape: ShapeId,
    },
    SetShadow {
        shapes: Vec<ShapeId>,
        shadow: Option<Shadow>,
    },
    /// Place objects inside a frame object (a clip frame). The frame keeps its
    /// id; the contents keep their page positions.
    PlaceInside {
        contents: Vec<ShapeId>,
        frame: ShapeId,
    },
    /// Take the contents out of a clip frame, leaving the frame as a plain object.
    ExtractContents {
        clip: ShapeId,
    },
    /// Take only `shapes` (objects of its contents, at any depth) out of
    /// the clip frame `clip`, onto the page just above the object holding
    /// the frame, where they show; the frame keeps its other contents
    /// (#5617).
    ExtractFromClip {
        clip: ShapeId,
        shapes: Vec<ShapeId>,
    },
    RenamePage {
        page: PageId,
        name: String,
    },
    /// Copy a page (layers, guides, background) next to it. `before` puts
    /// the copy in front of the page instead of after it; without
    /// `contents` the copied layers are empty, otherwise their shapes are
    /// copied with fresh ids. Older scripts that name only the page get a
    /// copy with its contents after it.
    DuplicatePage {
        page: PageId,
        #[serde(default)]
        before: bool,
        #[serde(default = "yes")]
        contents: bool,
    },
    RenameLayer {
        layer: LayerId,
        name: String,
    },
    /// Move a layer to another index within its page, or a master layer
    /// within the master layers (z-order).
    ReorderLayer {
        layer: LayerId,
        index: usize,
    },
    /// Move a whole layer between document pages, retaining its identity and
    /// properties. An emptied source page receives a fresh empty layer.
    MoveLayerToPage {
        layer: LayerId,
        page: PageId,
        index: usize,
    },
    AddGuide {
        page: PageId,
        guide: Guide,
    },
    MoveGuide {
        page: PageId,
        index: usize,
        guide: Guide,
    },
    DeleteGuide {
        page: PageId,
        index: usize,
    },
    /// Replace all guidelines of a page (several deleted, locked or
    /// restyled at once, presets applied).
    SetGuides {
        page: PageId,
        guides: Vec<Guide>,
    },
    /// Replace the master page's guidelines, those every page shows
    /// (#1928): one added, moved, deleted, locked or restyled.
    SetMasterGuides {
        guides: Vec<Guide>,
    },
    /// Show or hide the master page's guidelines (`page` `None`) or a
    /// page's own, each with its own eye (#1775).
    SetGuidesShown {
        page: Option<PageId>,
        shown: bool,
    },
}

/// One object's change in [`Command::SetEffectsAndOpacity`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectsAndOpacity {
    pub shape: ShapeId,
    pub effects: Vec<crate::live::Effect>,
    pub opacity: f64,
}

/// How many nodes a curve has (0 for other kinds).
fn node_count(kind: &ShapeKind) -> usize {
    match kind {
        ShapeKind::Path { path, .. } => crate::nodes::nodes(path).len(),
        _ => 0,
    }
}

/// The scope of a master layer for the right pages of facing pages whose
/// first page sits on `start` (#4733).
pub fn right_scope(start: crate::spreads::PageSide) -> MasterScope {
    match start {
        crate::spreads::PageSide::Right => MasterScope::Odd,
        crate::spreads::PageSide::Left => MasterScope::Even,
    }
}

/// A copied master layer's name under master page `title`: "B-Master
/// (left)" from "A-Master (left)"; other names are kept.
fn master_layer_name(title: &str, name: &str) -> String {
    match name.find(" (") {
        Some(i) if !name[..i].contains(' ') => format!("{title}{}", &name[i..]),
        None if !name.contains(' ') && name.contains('-') => title.to_string(),
        _ => name.to_string(),
    }
}

/// Page `new` gets the master page of page `from` (#4733).
fn inherit_master_page(doc: &mut Document, from: PageId, new: PageId) {
    for m in doc.metadata.master_pages.iter_mut() {
        if m.pages.contains(&from) && !m.pages.contains(&new) {
            m.pages.push(new);
        }
    }
}

/// Serde default for flags that are on when a saved command leaves them out.
fn yes() -> bool {
    true
}

impl Command {
    /// Duplicate `page` with its contents, the copy after it (Print Merge
    /// and older callers).
    pub fn duplicate_page(page: PageId) -> Command {
        Command::DuplicatePage {
            page,
            before: false,
            contents: true,
        }
    }

    /// True for commands that change state kept outside the undo history
    /// (the Time Tracker's records): the engine applies them without an
    /// undo step, and undo and redo leave that state alone.
    pub fn outside_history(&self) -> bool {
        matches!(
            self,
            Command::SetTimeTracker { .. }
                | Command::SetSavedView { .. }
                | Command::SelectSame { .. }
        )
    }

    /// True when the command cannot change any text's characters, content
    /// links, geometry, stacking, visibility or wrap, nor the baseline
    /// grid: the engine then skips the linked-text sync and the text-flow
    /// walk after it, which on a heavy drawing is the difference between
    /// a paint command and a full document pass. Anything touching a
    /// path, a transform, the order of shapes or layers, a visibility or
    /// wrap flag, a text or the document grid is NOT text alone and is
    /// left out of this list on purpose.
    pub fn leaves_text_alone(&self) -> bool {
        matches!(
            self,
            Command::SetTitle { .. }
                | Command::SetDocumentData { .. }
                | Command::SetLayerColor { .. }
                | Command::MovePage { .. }
                | Command::RenamePage { .. }
                | Command::RenameLayer { .. }
                | Command::SetLayerLocked { .. }
                | Command::SetLayerPrintable { .. }
                | Command::SetPageBackground { .. }
                | Command::SetCmykProfile { .. }
                | Command::SetSelectionGroup { .. }
                | Command::SetTimeTracker { .. }
                | Command::SetSavedView { .. }
                | Command::SetComments { .. }
                | Command::SetObjectStyles { .. }
                | Command::LinkObjectStyle { .. }
                | Command::SetObjectDefaults { .. }
                | Command::SetColorStyles { .. }
                | Command::SetDocumentPalette { .. }
                | Command::SetDocumentPaletteNames { .. }
                | Command::SetInks { .. }
                | Command::SetOpacityMask { .. }
                | Command::SetRasterFx { .. }
                | Command::SetFill { .. }
                | Command::SetStroke { .. }
                | Command::PatchStroke { .. }
                | Command::PatchFill { .. }
                | Command::SwapColors { .. }
                | Command::SetOpacity { .. }
                | Command::SetLocked { .. }
                | Command::SetExtraPaint { .. }
                | Command::SetOverprint { .. }
                | Command::SetLink { .. }
                | Command::SetFillRule { .. }
                | Command::SetObjectData { .. }
                | Command::SetPictureInks { .. }
                | Command::ConvertColors { .. }
                | Command::Recolor { .. }
                | Command::ReplaceColors { .. }
                | Command::SetShadow { .. }
                | Command::SetShapeName { .. }
                | Command::SetTocLevel { .. }
                | Command::AddGuide { .. }
                | Command::MoveGuide { .. }
                | Command::DeleteGuide { .. }
                | Command::SetGuides { .. }
                | Command::SetMasterGuides { .. }
                | Command::SetGuidesShown { .. }
        )
    }

    /// Short label for the History panel and the Edit menu ("Undo Move").
    pub fn label(&self) -> &'static str {
        match self {
            Command::SelectSame { .. } => "Select Same",
            Command::SetTitle { .. } => "Rename Document",
            Command::SetDocumentData { .. } => "Document Data",
            Command::SetLayerColor { .. } => "Layer Color",
            Command::AddPage { .. } | Command::InsertPage { .. } => "Insert Page",
            Command::DeletePage { .. } => "Delete Page",
            Command::ResizePage { .. } => "Resize Page",
            Command::AddLayer { .. } => "New Layer",
            Command::AddMasterLayer { .. } => "New Master Layer",
            Command::AddRangeLayer { .. } => "New Range Layer",
            Command::AddDesktopLayer { .. } => "New Desktop Layer",
            Command::AddGuidesLayer { .. } => "New Guides Layer",
            Command::SetLayerPageRange { .. } => "Layer Page Range",
            Command::AddMasterPage { .. } => "New Master Page",
            Command::DeleteMasterPage { .. } => "Delete Master Page",
            Command::RenameMasterPage { .. } => "Rename Master Page",
            Command::ApplyMasterPage { .. } => "Apply Master Page",
            Command::AddMasterPageLayer { .. } => "New Master Layer",
            Command::SetLayerScope { .. } => "Master Layer Scope",
            Command::SetLayerInFront { .. } => "Master Layer Order",
            Command::SetLayerPrintable { .. } => "Layer Printable",
            Command::SetPageBackground { .. } => "Page Background",
            Command::SetMetadata { .. } => "Document Properties",
            Command::SetCmykProfile { .. } => "Color Management",
            Command::SetTimeTracker { .. } => "Time Tracker",
            Command::SetSavedView { .. } => "Saved View",
            Command::SetComments { .. } => "Comments",
            Command::SetSelectionGroup { .. } => "Selection Group",
            Command::SetNodeTypes { .. } => "Node Type",
            Command::SetObjectStyles { .. } => "Object Styles",
            Command::LinkObjectStyle { style: Some(_), .. } => "Apply Style",
            Command::LinkObjectStyle { style: None, .. } => "Break Link to Style",
            Command::SetObjectDefaults { .. } => "Default Properties",
            Command::SetColorStyles { .. } => "Color Styles",
            Command::SetDocumentPalette { .. } => "Document Palette",
            Command::SetDocumentPaletteNames { .. } => "Document Palette",
            Command::SetInks { .. } => "Spot Inks",
            Command::SetOpacityMask { .. } => "Opacity Mask",
            Command::SetGroupLook { .. } => "Group Look",
            Command::SetSymbolScaleGrid { .. } => "Stretch Zones",
            Command::SetRasterFx { .. } => "Effect",
            Command::AddSymbol { .. } => "New Symbol",
            Command::SetSymbolShape { .. } => "Edit Symbol",
            Command::SetSymbolName { .. } => "Rename Symbol",
            Command::ReplaceShapes { .. } => "Replace Objects",
            Command::MergeSymbols { .. } => "Replace Symbol",
            Command::MovePage { .. } => "Move Page",
            Command::DeleteLayer { .. } => "Delete Layer",
            Command::SetLayerVisible { .. } => "Layer Visibility",
            Command::SetLayerLocked { .. } => "Lock Layer",
            Command::AddShape { .. } => "Create Object",
            Command::DeleteShapes { .. } => "Delete",
            Command::TransformShapes { .. } => "Transform",
            Command::ScaleEffects { .. } => "Scale Effects",
            Command::SetFill { .. } => "Fill",
            Command::SetStroke { .. } => "Outline",
            Command::PatchStroke { .. } => "Outline",
            Command::PatchFill { .. } => "Fill",
            Command::SwapColors { .. } => "Swap Colors",
            Command::SetShapeKind { .. } => "Edit Object",
            Command::SetShapeName { .. } => "Rename Object",
            Command::SetTocLevel { .. } => "Table of Contents Heading",
            Command::SetSpline { .. } => "Edit B-Spline",
            Command::SetCommonShape { .. } => "Edit Shape",
            Command::SetQrCode { .. } => "QR Code",
            Command::Reorder { .. } => "Order",
            Command::Group { .. } => "Group",
            Command::Ungroup { .. } => "Ungroup",
            Command::SetOpacity { .. } => "Transparency",
            Command::SetLocked { locked: true, .. } => "Lock Object",
            Command::SetLocked { .. } => "Unlock Object",
            Command::SetVisible { visible: false, .. } => "Hide Object",
            Command::SetVisible { .. } => "Show Object",
            Command::SetEffects { effects, .. } if effects.is_empty() => "Clear Effects",
            Command::SetEffects { .. } => "Effect",
            Command::SetEffectStack { .. } => "Effects",
            Command::SetEffectsAndOpacity { .. } => "Transparency",
            Command::SetExtraPaint { .. } => "Fills and Outlines",
            Command::SetOverprint { .. } => "Overprint",
            Command::SetLink { .. } => "Hyperlink",
            Command::SetWrapText { .. } => "Wrap Paragraph Text",
            Command::LinkTextContent { .. } => "Link Text Content",
            Command::UnlinkTextContent { .. } => "Unlink Text Content",
            Command::SetFillRule { .. } => "Fill Winding",
            Command::SetWrapStyle { .. } => "Wrap Style",
            Command::SetObjectData { .. } => "Object Data",
            Command::SetPictureInks { .. } => "Edit Object",
            Command::ConvertColors { .. } => "Convert Colors",
            Command::Recolor { .. } => "Recolor",
            Command::ReplaceColors { .. } => "Color Styles",
            Command::ReplaceFontFamily { .. } => "Replace Font",
            Command::OrderRelative { in_front: true, .. } => "In Front Of",
            Command::OrderRelative { .. } => "Behind",
            Command::PlaceBeside { .. } => "Order",
            Command::PlaceInGroup { .. } => "Add to Group",
            Command::ReverseOrder { .. } => "Reverse Order",
            Command::Combine { .. } => "Combine",
            Command::BreakApart { .. } | Command::BreakApartKeepHoles { .. } => "Break Apart",
            Command::PlaceInside { .. } => "Place Inside Frame",
            Command::ExtractContents { .. } => "Extract Contents",
            Command::ExtractFromClip { .. } => "Extract Selected Contents",
            Command::RenamePage { .. } => "Rename Page",
            Command::DuplicatePage { .. } => "Duplicate Page",
            Command::RenameLayer { .. } => "Rename Layer",
            Command::ReorderLayer { .. } => "Reorder Layer",
            Command::MoveLayerToPage { .. } => "Move Layer to Page",
            Command::SetShadow {
                shadow: Some(_), ..
            } => "Drop Shadow",
            Command::SetShadow { .. } => "Clear Drop Shadow",
            Command::AddGuide { .. } => "Add Guideline",
            Command::MoveGuide { .. } => "Move Guideline",
            Command::DeleteGuide { .. } => "Delete Guideline",
            Command::SetGuides { .. } => "Guidelines",
            Command::SetMasterGuides { .. } => "Guidelines",
            Command::SetGuidesShown { .. } => "Show Guidelines",
        }
    }

    /// With facing pages, the command (one that will go through) pairs
    /// the pages into spreads anew: a page added between others, removed,
    /// moved or duplicated, or facing pages turned off or started on the
    /// other side. Objects lying on the facing page become its own first
    /// (see [`Document::settle_spread_strays`], #6307).
    fn pairs_pages_anew(&self, doc: &Document) -> bool {
        if doc.facing().is_none() {
            return false;
        }
        let has = |page: &PageId| doc.pages.iter().any(|p| p.id == *page);
        match self {
            Command::DeletePage { page } => doc.pages.len() > 1 && has(page),
            Command::InsertPage { at, .. } => *at < doc.pages.len(),
            Command::MovePage { page, .. } | Command::DuplicatePage { page, .. } => has(page),
            Command::SetMetadata { metadata } => {
                metadata.facing_pages.then_some(metadata.facing_start) != doc.facing()
            }
            _ => false,
        }
    }

    /// Apply the command to a document. Fails without touching the document
    /// when it refers to objects that do not exist.
    pub fn apply(&self, doc: &mut Document) -> Result<()> {
        // Validate before settling spreads or allocating any page or layer IDs.
        if let Command::AddPage { size, .. }
        | Command::InsertPage { size, .. }
        | Command::ResizePage { size, .. } = self
        {
            if !size.width.is_finite()
                || !size.height.is_finite()
                || size.width <= 0.0
                || size.height <= 0.0
            {
                return Err(Error::InvalidPageSize);
            }
        }
        if self.pairs_pages_anew(doc) {
            doc.settle_spread_strays();
        }
        match self {
            Command::SelectSame {
                page,
                references,
                active_layer,
                options,
            } => {
                // Direct application validates the query; the engine owns its
                // ephemeral result rather than serializing it into the drawing.
                crate::select_same::matching_ids(doc, *page, references, *active_layer, options)?;
            }
            Command::SetTitle { title } => doc.title = title.clone(),
            Command::SetDocumentData { data } => doc.data = data.clone(),
            Command::SetLayerColor { layer, color } => {
                doc.layer(*layer)?;
                doc.layer_colors.retain(|(id, _)| id != layer);
                if let Some(c) = color {
                    doc.layer_colors.push((*layer, *c));
                }
            }

            Command::AddPage { name, size, layer } => {
                let n = doc.pages.len() + 1;
                let page_id = doc.ids_mut().page();
                let layer_id = doc.ids_mut().layer();
                doc.pages.push(Page {
                    id: page_id,
                    name: name.clone().unwrap_or_else(|| format!("Page {n}")),
                    size: *size,
                    layers: vec![Layer::new(
                        layer_id,
                        layer.clone().unwrap_or_else(|| "Layer 1".to_string()),
                    )],
                    guides: Vec::new(),
                    background: None,
                });
                if let Some(prev) = doc.pages.len().checked_sub(2).map(|i| doc.pages[i].id) {
                    inherit_master_page(doc, prev, page_id);
                }
            }
            Command::InsertPage {
                at,
                name,
                size,
                layer,
                shapes,
            } => {
                let n = doc.pages.len() + 1;
                let page_id = doc.ids_mut().page();
                let layer_id = doc.ids_mut().layer();
                let mut l = Layer::new(
                    layer_id,
                    layer.clone().unwrap_or_else(|| "Layer 1".to_string()),
                );
                l.shapes = shapes.iter().map(|s| reid_shape(s, doc)).collect();
                let at = (*at).min(doc.pages.len());
                doc.pages.insert(
                    at,
                    Page {
                        id: page_id,
                        name: name.clone().unwrap_or_else(|| format!("Page {n}")),
                        size: *size,
                        layers: vec![l],
                        guides: Vec::new(),
                        background: None,
                    },
                );
                // A page added after another takes its master page (#4733).
                if let Some(prev) = at.checked_sub(1).map(|i| doc.pages[i].id) {
                    inherit_master_page(doc, prev, page_id);
                }
            }
            Command::DeletePage { page } => {
                if doc.pages.len() <= 1 {
                    return Err(Error::LastPage);
                }
                let i = doc
                    .pages
                    .iter()
                    .position(|p| p.id == *page)
                    .ok_or(Error::PageNotFound(*page))?;
                doc.pages.remove(i);
                doc.comments.retain(|c| c.page != *page);
            }
            Command::ResizePage { page, size } => {
                let first = doc.pages.first().map(|p| p.id) == Some(*page);
                let p = doc.page_mut(*page)?;
                p.size = *size;
                // Margin and bleed guidelines follow the page edges (#4268).
                for g in &mut p.guides {
                    g.refit(*size);
                }
                // Those every page shows follow the first page.
                if first {
                    for g in &mut doc.master_guides {
                        g.refit(*size);
                    }
                }
            }

            Command::AddLayer { page, name } => {
                let id = doc.ids_mut().layer();
                doc.page_mut(*page)?
                    .layers
                    .push(Layer::new(id, name.clone()));
            }
            Command::AddMasterLayer { name, scope } => {
                let id = doc.ids_mut().layer();
                doc.master.push(Layer::master(id, name.clone(), *scope));
            }
            Command::AddGuidesLayer { page, name } => {
                let id = doc.ids_mut().layer();
                let layers = match page {
                    Some(p) => &mut doc.page_mut(*p)?.layers,
                    None => &mut doc.master,
                };
                if !layers.iter().any(|l| l.guides) {
                    layers.push(Layer::guides(id, name.clone()));
                }
            }
            Command::AddDesktopLayer { name } => {
                if !doc.master.iter().any(|l| l.desktop) {
                    let id = doc.ids_mut().layer();
                    let mut layer = Layer::master(id, name.clone(), MasterScope::All);
                    layer.desktop = true;
                    doc.master.push(layer);
                }
            }
            Command::AddRangeLayer { name, page_range } => {
                if page_range.is_empty() {
                    return Err(Error::InvalidPageRange);
                }
                let id = doc.ids_mut().layer();
                let mut layer = Layer::master(id, name.clone(), MasterScope::All);
                layer.page_range = Some(page_range.clone());
                doc.master.push(layer);
            }
            Command::AddMasterPage {
                prefix,
                name,
                facing,
                based_on,
            } => {
                let prefix = prefix.trim().to_string();
                let pages = &doc.metadata.master_pages;
                if prefix.is_empty() || pages.iter().any(|m| m.prefix == prefix) {
                    return Err(Error::MasterPage(prefix));
                }
                let source: Option<Vec<Layer>> = match based_on {
                    Some(b) => {
                        let m = pages
                            .iter()
                            .find(|m| &m.prefix == b)
                            .ok_or_else(|| Error::MasterPage(b.clone()))?;
                        Some(
                            m.layers
                                .iter()
                                .filter_map(|id| doc.master.iter().find(|l| l.id == *id))
                                .cloned()
                                .collect(),
                        )
                    }
                    None => None,
                };
                let title = MasterPage {
                    prefix: prefix.clone(),
                    name: name.clone(),
                    ..MasterPage::default()
                }
                .title();
                let mut layers = Vec::new();
                match source {
                    Some(src) => {
                        for l in src {
                            let id = doc.ids_mut().layer();
                            let mut nl = Layer::master(id, master_layer_name(&title, &l.name), l.scope);
                            nl.in_front = l.in_front;
                            nl.visible = l.visible;
                            nl.printable = l.printable;
                            nl.shapes = l.shapes.iter().map(|s| reid_shape(s, doc)).collect();
                            layers.push(nl);
                        }
                    }
                    None if *facing => {
                        let right = right_scope(doc.metadata.facing_start);
                        let left = if right == MasterScope::Odd {
                            MasterScope::Even
                        } else {
                            MasterScope::Odd
                        };
                        for (side, scope) in [("left", left), ("right", right)] {
                            let id = doc.ids_mut().layer();
                            layers.push(Layer::master(id, format!("{title} ({side})"), scope));
                        }
                    }
                    None => {
                        let id = doc.ids_mut().layer();
                        layers.push(Layer::master(id, title.clone(), MasterScope::All));
                    }
                }
                let ids = layers.iter().map(|l| l.id).collect();
                doc.master.extend(layers);
                doc.metadata.master_pages.push(MasterPage {
                    prefix,
                    name: name.clone(),
                    layers: ids,
                    pages: Vec::new(),
                });
            }
            Command::DeleteMasterPage { prefix } => {
                let i = doc
                    .metadata
                    .master_pages
                    .iter()
                    .position(|m| &m.prefix == prefix)
                    .ok_or_else(|| Error::MasterPage(prefix.clone()))?;
                let m = doc.metadata.master_pages.remove(i);
                doc.master.retain(|l| !m.layers.contains(&l.id));
            }
            Command::RenameMasterPage {
                prefix,
                new_prefix,
                name,
            } => {
                let new_prefix = new_prefix.trim().to_string();
                let pages = &doc.metadata.master_pages;
                if new_prefix.is_empty()
                    || pages.iter().any(|m| m.prefix == new_prefix && &m.prefix != prefix)
                {
                    return Err(Error::MasterPage(new_prefix));
                }
                let i = pages
                    .iter()
                    .position(|m| &m.prefix == prefix)
                    .ok_or_else(|| Error::MasterPage(prefix.clone()))?;
                let old_title = pages[i].title();
                let m = &mut doc.metadata.master_pages[i];
                m.prefix = new_prefix;
                m.name = name.clone();
                let (title, ids) = (m.title(), m.layers.clone());
                // Layers named after the master page follow its name.
                for l in doc.master.iter_mut().filter(|l| ids.contains(&l.id)) {
                    if let Some(rest) = l.name.strip_prefix(&old_title) {
                        l.name = format!("{title}{rest}");
                    }
                }
            }
            Command::ApplyMasterPage { pages, prefix } => {
                if let Some(p) = prefix {
                    if !doc.metadata.master_pages.iter().any(|m| &m.prefix == p) {
                        return Err(Error::MasterPage(p.clone()));
                    }
                }
                for page in pages {
                    if !doc.pages.iter().any(|p| p.id == *page) {
                        return Err(Error::PageNotFound(*page));
                    }
                }
                for m in doc.metadata.master_pages.iter_mut() {
                    m.pages.retain(|p| !pages.contains(p));
                    if prefix.as_ref() == Some(&m.prefix) {
                        m.pages.extend(pages.iter().copied());
                    }
                }
            }
            Command::AddMasterPageLayer {
                prefix,
                name,
                scope,
            } => {
                let i = doc
                    .metadata
                    .master_pages
                    .iter()
                    .position(|m| &m.prefix == prefix)
                    .ok_or_else(|| Error::MasterPage(prefix.clone()))?;
                let id = doc.ids_mut().layer();
                doc.master.push(Layer::master(id, name.clone(), *scope));
                doc.metadata.master_pages[i].layers.push(id);
            }
            Command::SetLayerScope { layer, scope } => {
                let layer = doc.layer_mut(*layer)?;
                layer.scope = *scope;
                layer.page_range = None;
            }
            Command::SetLayerPageRange { layer, page_range } => {
                if !doc
                    .master
                    .iter()
                    .any(|candidate| candidate.id == *layer && !candidate.desktop)
                {
                    return Err(Error::LayerNotFound(*layer));
                }
                if page_range.as_ref().is_some_and(PageRanges::is_empty) {
                    return Err(Error::InvalidPageRange);
                }
                let layer = doc.layer_mut(*layer)?;
                layer.page_range = page_range.clone();
                if layer.page_range.is_some() {
                    layer.scope = MasterScope::All;
                }
            }
            Command::SetLayerInFront { layer, in_front } => {
                let (_, master) = layer_list_mut(doc, *layer)?;
                if !master {
                    return Err(Error::LayerNotFound(*layer));
                }
                doc.layer_mut(*layer)?.in_front = *in_front;
            }
            Command::SetLayerPrintable { layer, printable } => {
                doc.layer_mut(*layer)?.printable = *printable;
            }
            Command::SetPageBackground { page, background } => {
                doc.page_mut(*page)?.background = background.clone();
            }
            Command::SetMetadata { metadata } => {
                // A new primary colour mode takes the black defaults of
                // new objects along (Document Color Settings).
                if metadata.primary_color_mode != doc.metadata.primary_color_mode {
                    doc.defaults = doc.defaults.in_mode(metadata.primary_color_mode);
                }
                doc.metadata = metadata.clone();
            }
            Command::SetSavedView { view } => {
                doc.saved_view = *view;
            }
            Command::SetCmykProfile { profile } => {
                doc.cmyk_profile = profile.clone();
            }
            Command::SetSelectionGroup { number, shapes } => {
                if *number > 9 {
                    return Err(Error::SelectionGroup(*number));
                }
                if shapes.is_empty() {
                    doc.selection_groups.remove(number);
                } else {
                    doc.selection_groups.insert(*number, shapes.clone());
                }
            }
            Command::SetTimeTracker { tracker } => {
                doc.time_tracker = tracker.clone();
            }
            Command::SetComments { comments } => {
                let pages: Vec<PageId> = doc.pages.iter().map(|p| p.id).collect();
                let mut kept: Vec<crate::document::Comment> = comments
                    .iter()
                    .filter(|c| pages.contains(&c.page))
                    .cloned()
                    .collect();
                let mut next = kept.iter().map(|c| c.id).max().unwrap_or(0);
                let mut seen = std::collections::HashSet::new();
                for c in kept.iter_mut() {
                    if c.id == 0 || !seen.insert(c.id) {
                        next += 1;
                        c.id = next;
                        seen.insert(next);
                    }
                }
                doc.comments = kept;
            }
            Command::SetObjectStyles { styles } => {
                let mut styles = styles.clone();
                let mut next = styles.iter().map(|s| s.id).max().unwrap_or(0);
                for st in styles.iter_mut().filter(|s| s.id == 0) {
                    next += 1;
                    st.id = next;
                }
                doc.object_styles = styles;
                restyle(doc);
            }
            Command::LinkObjectStyle { shapes, style } => {
                let found = match style {
                    Some(id) => Some(
                        doc.object_styles
                            .iter()
                            .find(|s| s.id == *id)
                            .cloned()
                            .ok_or(Error::StyleNotFound(*id))?,
                    ),
                    None => None,
                };
                for id in shapes {
                    any(doc, *id)?;
                }
                for id in shapes {
                    let shape = any_mut(doc, *id)?;
                    shape.style = found.as_ref().map(|s| s.id);
                    if let Some(st) = &found {
                        st.apply_to(shape);
                    }
                }
            }
            Command::SetObjectDefaults { defaults } => {
                // A colour picked in place of the default black is the
                // user's own and no longer follows the colour mode.
                doc.defaults = defaults.settled(&doc.defaults);
            }
            Command::SetColorStyles { styles } => {
                doc.color_styles = styles.clone();
            }
            Command::SetDocumentPalette { colors } => {
                doc.palette = colors.clone();
            }
            Command::SetDocumentPaletteNames { names } => {
                doc.palette_names = names.clone();
            }
            Command::SetInks { inks } => {
                doc.inks = inks.clone();
            }
            Command::SetOpacityMask { shape, mask } => {
                let s = doc
                    .find_shape_mut(*shape)
                    .ok_or(Error::ShapeNotFound(*shape))?;
                if !matches!(s.kind, ShapeKind::ClipFrame { .. }) {
                    return Err(Error::NotClipFrame(*shape));
                }
                s.opacity_mask = *mask;
            }
            Command::SetSymbolScaleGrid { index, grid } => {
                let sym = doc
                    .symbols
                    .get_mut(*index)
                    .ok_or(Error::SymbolNotFound(*index))?;
                sym.shape.scale_grid = grid.map(|g| Box::new(g.sanitized()));
            }
            Command::SetGroupLook { shape, look } => {
                let s = doc
                    .find_shape_mut(*shape)
                    .ok_or(Error::ShapeNotFound(*shape))?;
                if !matches!(s.kind, ShapeKind::Group { .. }) {
                    return Err(Error::NotGroup(*shape));
                }
                s.group_look = look.filter(|l| !l.is_plain());
            }
            Command::SetRasterFx { shape, fx } => {
                let s = doc
                    .find_shape_mut(*shape)
                    .ok_or(Error::ShapeNotFound(*shape))?;
                s.raster_fx = fx.clone();
            }
            Command::AddSymbol { symbol } => {
                doc.symbols.push(symbol.clone());
            }
            Command::SetSymbolShape { index, shape } => {
                if *index >= doc.symbols.len() {
                    return Err(Error::SymbolNotFound(*index));
                }
                if crate::document::draws_symbol(shape, *index, &doc.symbols) {
                    return Err(Error::SymbolCycle(*index));
                }
                if let Some(sym) = doc.symbols.get_mut(*index) {
                    // The stretch zones stay with the symbol through an edit.
                    let grid = shape.scale_grid.clone().or(sym.shape.scale_grid.take());
                    sym.shape = shape.clone();
                    sym.shape.scale_grid = grid;
                }
            }
            Command::SetSymbolName { index, name } => {
                let sym = doc
                    .symbols
                    .get_mut(*index)
                    .ok_or(Error::SymbolNotFound(*index))?;
                sym.name = name.clone();
            }
            Command::ReplaceShapes { replacements } => {
                for (id, shape) in replacements {
                    let slot = doc
                        .find_shape_mut(*id)
                        .ok_or(Error::ShapeNotFound(*id))?;
                    *slot = shape.clone();
                }
            }
            Command::MergeSymbols { from, to } => {
                let (from, to) = (*from, *to);
                if from >= doc.symbols.len() {
                    return Err(Error::SymbolNotFound(from));
                }
                if to >= doc.symbols.len() {
                    return Err(Error::SymbolNotFound(to));
                }
                // Into itself, or into a symbol whose definition draws the
                // source: the result would draw itself without end.
                if from == to
                    || crate::document::draws_symbol(&doc.symbols[to].shape, from, &doc.symbols)
                {
                    return Err(Error::SymbolCycle(from));
                }
                fn remap(s: &mut Shape, from: usize, to: usize) {
                    match &mut s.kind {
                        ShapeKind::SymbolInstance { index } if *index == from => *index = to,
                        ShapeKind::Group { children } => {
                            children.iter_mut().for_each(|c| remap(c, from, to))
                        }
                        ShapeKind::ClipFrame { frame, contents } => {
                            remap(frame, from, to);
                            contents.iter_mut().for_each(|c| remap(c, from, to));
                        }
                        _ => {}
                    }
                }
                for l in doc.all_layers_mut() {
                    for s in &mut l.shapes {
                        remap(s, from, to);
                    }
                }
                for sym in &mut doc.symbols {
                    remap(&mut sym.shape, from, to);
                }
                doc.symbols.remove(from);
                // The indices after the removed one shift down a place.
                fn shift(s: &mut Shape, from: usize) {
                    match &mut s.kind {
                        ShapeKind::SymbolInstance { index } if *index > from => *index -= 1,
                        ShapeKind::Group { children } => {
                            children.iter_mut().for_each(|c| shift(c, from))
                        }
                        ShapeKind::ClipFrame { frame, contents } => {
                            shift(frame, from);
                            contents.iter_mut().for_each(|c| shift(c, from));
                        }
                        _ => {}
                    }
                }
                for l in doc.all_layers_mut() {
                    for s in &mut l.shapes {
                        shift(s, from);
                    }
                }
                for sym in &mut doc.symbols {
                    shift(&mut sym.shape, from);
                }
            }
            Command::MovePage { page, to } => {
                let from = doc
                    .pages
                    .iter()
                    .position(|p| p.id == *page)
                    .ok_or(Error::PageNotFound(*page))?;
                let p = doc.pages.remove(from);
                let to = (*to).min(doc.pages.len());
                doc.pages.insert(to, p);
            }
            Command::DeleteLayer { layer } => {
                let (layers, master) = layer_list_mut(doc, *layer)?;
                if !master && layers.len() <= 1 {
                    return Err(Error::LastLayer);
                }
                layers.retain(|l| l.id != *layer);
            }
            Command::SetLayerVisible { layer, visible } => {
                doc.layer_mut(*layer)?.visible = *visible
            }
            Command::SetLayerLocked { layer, locked } => doc.layer_mut(*layer)?.locked = *locked,

            Command::AddShape { layer, shape } => {
                // Ids minted on a copy of the drawing (a script's) stay
                // ahead of the ones this drawing gives out next.
                fn highest(s: &Shape) -> u64 {
                    let inner = match &s.kind {
                        ShapeKind::Group { children } => {
                            children.iter().map(highest).max().unwrap_or(0)
                        }
                        ShapeKind::ClipFrame { frame, contents } => contents
                            .iter()
                            .map(highest)
                            .max()
                            .unwrap_or(0)
                            .max(highest(frame)),
                        _ => 0,
                    };
                    s.id.raw().max(inner)
                }
                let top = highest(shape);
                doc.layer_mut(*layer)?.shapes.push(shape.clone());
                doc.ids_mut().reserve(top);
            }
            Command::DeleteShapes { shapes } => {
                for id in shapes {
                    any(doc, *id)?;
                }
                for layer in doc.all_layers_mut() {
                    remove_shapes(&mut layer.shapes, shapes);
                }
            }
            Command::TransformShapes { shapes, transform } => {
                // The transform is in page space; an object inside a group
                // or a clip frame takes it in its parent's space.
                let mut local = Vec::with_capacity(shapes.len());
                for id in shapes {
                    any(doc, *id)?;
                    let (t, parent) = if doc.shape(*id).is_ok() {
                        (*transform, Affine::IDENTITY)
                    } else {
                        let parent = doc.parent_transform(*id).unwrap_or(Affine::IDENTITY);
                        let det = parent.determinant();
                        if !det.is_finite() || det.abs() < 1e-12 {
                            return Err(Error::ShapeNotFound(*id));
                        }
                        (parent.inverse() * *transform * parent, parent)
                    };
                    local.push((*id, t, parent));
                }
                for (id, t, parent) in local {
                    let shape = any_mut(doc, id)?;
                    // Gradients turn and mirror with the object (#775).
                    shape.carry_fills(*transform, parent);
                    // A symmetry's mirror lines go with the object.
                    shape.transform_by(t);
                }
            }
            Command::SetFill { shapes, fill } => {
                for id in shapes {
                    any(doc, *id)?;
                }
                for id in shapes {
                    // A group passes the fill on to everything in it. A
                    // text takes it on every character: characters with
                    // their own colour (from a file, or coloured before)
                    // kept it and the text looked unchanged while its
                    // fill said the new colour (#4131).
                    for_group_deep(any_mut(doc, *id)?, &mut |s| {
                        s.fill = fill.clone();
                        if let ShapeKind::Text { spans, .. } = &mut s.kind {
                            for sp in spans {
                                sp.fill = None;
                            }
                        }
                        // A table is drawn from its cells: the fill is
                        // the background of the cells without one of
                        // their own (#6373).
                        if let ShapeKind::Table(t) = &mut s.kind {
                            t.cell_fill = fill.clone();
                        }
                    });
                }
            }
            Command::SetStroke { shapes, stroke } => {
                for id in shapes {
                    any(doc, *id)?;
                }
                for id in shapes {
                    // A text takes the outline on every character, like a
                    // fill (#4131): characters with their own outline
                    // (from a file's character style, or outlined while
                    // editing) kept it and the text looked unchanged
                    // (#5463).
                    for_group_deep(any_mut(doc, *id)?, &mut |s| {
                        s.stroke = stroke.clone();
                        if let ShapeKind::Text { spans, .. } = &mut s.kind {
                            for sp in spans {
                                sp.outline = None;
                            }
                        }
                        // A table's outline is its border, on the cell
                        // edges without one of their own (#6373).
                        if let ShapeKind::Table(t) = &mut s.kind {
                            t.border = stroke.clone();
                        }
                    });
                }
            }
            Command::PatchStroke {
                shapes,
                stroke,
                fields,
            } => {
                for id in shapes {
                    any(doc, *id)?;
                }
                for id in shapes {
                    for_group_deep(any_mut(doc, *id)?, &mut |s| {
                        s.stroke = Some(crate::patch::patch_stroke(
                            s.stroke.as_ref(),
                            stroke,
                            fields,
                        ));
                        // Characters with their own outline take the
                        // changed parts too, and keep the rest (#5463).
                        if let ShapeKind::Text { spans, .. } = &mut s.kind {
                            for sp in spans {
                                if let Some(o) = sp.outline.as_mut() {
                                    *o = crate::patch::patch_stroke(Some(o), stroke, fields);
                                }
                            }
                        }
                        // A table's border, on the cell edges without one
                        // of their own (#6373).
                        if let ShapeKind::Table(t) = &mut s.kind {
                            t.border = Some(crate::patch::patch_stroke(t.border.as_ref(), stroke, fields));
                        }
                    });
                }
            }
            Command::PatchFill {
                shapes,
                fill,
                fields,
            } => {
                for id in shapes {
                    any(doc, *id)?;
                }
                for id in shapes {
                    for_group_deep(any_mut(doc, *id)?, &mut |s| {
                        s.fill = crate::patch::patch_fill(&s.fill, fill, fields);
                        // A table's background, for its cells without a
                        // fill of their own (#6373).
                        if let ShapeKind::Table(t) = &mut s.kind {
                            t.cell_fill = crate::patch::patch_fill(&t.cell_fill, fill, fields);
                        }
                    });
                }
            }
            Command::SwapColors { shapes } => {
                let wanted: std::collections::HashSet<ShapeId> = shapes.iter().copied().collect();
                let mut found = std::collections::HashSet::with_capacity(wanted.len());
                for layer in doc.all_layers_mut() {
                    for s in &mut layer.shapes {
                        swap_colors_under(s, &wanted, &mut found, false);
                    }
                }
                // The engine puts the drawing back when this fails.
                if let Some(id) = shapes.iter().find(|id| !found.contains(id)) {
                    return Err(Error::ShapeNotFound(*id));
                }
            }
            Command::SetShapeKind { shape, kind } => {
                let parent = doc.parent_transform(*shape).unwrap_or(Affine::IDENTITY);
                let holder = clip_frame_of_frame(doc, *shape);
                let s = any_mut(doc, *shape)?;
                // A new outline of the same object (nodes moved, an area
                // cropped off): its gradient fill and transparency stay
                // where they lie on the page (#1491). Text, groups,
                // tables and symbols place their paint their own way.
                let outline = |k: &ShapeKind| {
                    !matches!(
                        k,
                        ShapeKind::Text { .. }
                            | ShapeKind::Group { .. }
                            | ShapeKind::Table(_)
                            | ShapeKind::SymbolInstance { .. }
                    )
                };
                let keep = outline(&s.kind) && outline(kind);
                let before =
                    keep.then(|| crate::geometry::Shape::bounding_box(&(parent * s.page_path())));
                // A text with a mesh made over it: the mesh's box, to
                // follow the text's new one (#2892, #2894).
                let text_mesh_box = match (&s.kind, kind, &s.fill) {
                    (ShapeKind::Text { .. }, ShapeKind::Text { .. }, Fill::Mesh(m)) => {
                        let b = crate::geometry::Shape::bounding_box(&s.local_path());
                        m.fits(b).then_some(b)
                    }
                    _ => None,
                };
                // Chosen node types follow node indices: a curve that
                // gains or loses nodes drops them.
                if !s.node_types.is_empty() && node_count(&s.kind) != node_count(kind) {
                    s.node_types.clear();
                }
                // A B-spline given any other outline is an ordinary curve.
                s.spline = None;
                s.spline_fixed.clear();
                s.common_shape = None;
                s.kind = kind.clone();
                if let Some(before) = before {
                    let after = crate::geometry::Shape::bounding_box(&(parent * s.page_path()));
                    s.keep_paint_in_place(before, after);
                }
                // The text's mesh stretched from its old box to its new
                // one: typed over with a wider letter (a T made a C), the
                // part past the old box was left without fill, a block
                // shadow showed through it along the mesh's straight edge
                // and an inner shadow seemed to miss a piece.
                if let Some(from) = text_mesh_box {
                    let to = crate::geometry::Shape::bounding_box(&s.local_path());
                    if let (Fill::Mesh(m), Some(t)) = (&mut s.fill, box_to_box(from, to)) {
                        *m = m.transformed(t);
                    }
                }
                keep_clip_frame_paint(doc, holder);
            }
            Command::SetSpline {
                shape,
                points,
                fixed,
            } => {
                if points.len() < 2 || points.iter().any(|p| !p.is_finite()) {
                    return Err(Error::BadSpline);
                }
                let parent = doc.parent_transform(*shape).unwrap_or(Affine::IDENTITY);
                let holder = clip_frame_of_frame(doc, *shape);
                let s = any_mut(doc, *shape)?;
                let closed = matches!(s.kind, ShapeKind::Path { closed: true, .. });
                let before = crate::geometry::Shape::bounding_box(&(parent * s.page_path()));
                let mut flags = match fixed {
                    Some(f) => f.clone(),
                    None if s.spline.as_ref().map(Vec::len) == Some(points.len()) => {
                        s.spline_fixed.clone()
                    }
                    None => Vec::new(),
                };
                flags.resize(points.len(), false);
                if !flags.contains(&true) {
                    flags.clear();
                }
                s.kind = ShapeKind::Path {
                    path: crate::geometry::bspline_path_fixed(points, &flags, closed),
                    closed,
                };
                s.spline_fixed = flags;
                // Its gradients stay in place, as for any new outline.
                let after = crate::geometry::Shape::bounding_box(&(parent * s.page_path()));
                s.keep_paint_in_place(before, after);
                s.node_types.clear();
                s.common_shape = None;
                s.spline = Some(points.clone());
                keep_clip_frame_paint(doc, holder);
            }
            Command::SetCommonShape {
                shape,
                params,
                path,
            } => {
                let finite = crate::geometry::Shape::bounding_box(path).is_finite()
                    && params.rect.is_finite()
                    && params.values.iter().all(|v| v.is_finite());
                if !finite || path.elements().is_empty() {
                    return Err(Error::BadShape);
                }
                let parent = doc.parent_transform(*shape).unwrap_or(Affine::IDENTITY);
                let holder = clip_frame_of_frame(doc, *shape);
                let s = any_mut(doc, *shape)?;
                if !matches!(s.kind, ShapeKind::Path { .. }) {
                    return Err(Error::BadShape);
                }
                let before = crate::geometry::Shape::bounding_box(&(parent * s.page_path()));
                s.kind = ShapeKind::Path {
                    path: path.clone(),
                    closed: true,
                };
                // Its gradients stay in place, as for any new outline.
                let after = crate::geometry::Shape::bounding_box(&(parent * s.page_path()));
                s.keep_paint_in_place(before, after);
                s.node_types.clear();
                s.spline = None;
                s.spline_fixed.clear();
                s.common_shape = Some(params.clone());
                keep_clip_frame_paint(doc, holder);
            }
            Command::SetNodeTypes { shape, types } => {
                any_mut(doc, *shape)?.node_types = types.clone()
            }
            Command::SetShapeName { shape, name } => any_mut(doc, *shape)?.name = name.clone(),
            Command::SetTocLevel { shapes, level } => {
                let level = level.filter(|l| (1..=crate::toc::MAX_LEVEL).contains(l));
                for id in shapes {
                    any_mut(doc, *id)?.toc_level = level;
                }
            }
            Command::SetQrCode { shape, qr } => any_mut(doc, *shape)?.qr = qr.clone(),

            Command::Reorder {
                shape,
                layer,
                index,
            } => {
                let (from_layer, from_idx) = doc.locate(*shape)?;
                doc.layer(*layer)?;
                let s = doc.layer_mut(from_layer)?.shapes.remove(from_idx);
                let target = &mut doc.layer_mut(*layer)?.shapes;
                let index = (*index).min(target.len());
                target.insert(index, s);
            }

            Command::Group { shapes } => {
                if shapes.is_empty() {
                    return Ok(());
                }
                // Objects of one group (picked in the Objects panel or in
                // the group in focus) are grouped where they are: the new
                // group goes in their group, at the place of the lowest of
                // them (#6237: nothing happened).
                if let Some(parent) = one_group_holding(doc, shapes) {
                    let gid = doc.ids_mut().shape();
                    let ShapeKind::Group { children } = &mut any_mut(doc, parent)?.kind else {
                        return Err(Error::ShapeNotFound(parent));
                    };
                    let mut at: Vec<usize> = shapes
                        .iter()
                        .map(|id| {
                            children
                                .iter()
                                .position(|c| c.id == *id)
                                .ok_or(Error::ShapeNotFound(*id))
                        })
                        .collect::<Result<_>>()?;
                    at.sort_unstable();
                    at.dedup();
                    let insert_at = at[0];
                    let mut members: Vec<Shape> =
                        at.iter().rev().map(|i| children.remove(*i)).collect();
                    members.reverse();
                    let mut group = Shape::new(gid, ShapeKind::Group { children: members });
                    group.stroke = None;
                    children.insert(insert_at.min(children.len()), group);
                    return Ok(());
                }
                // The group lives in the layer of the topmost member, at the
                // position of the lowest member.
                let mut located: Vec<(ShapeId, LayerId, usize)> = shapes
                    .iter()
                    .map(|id| doc.locate(*id).map(|(l, i)| (*id, l, i)))
                    .collect::<Result<_>>()?;
                // Bottom to top: by layer (in drawing order), then by place
                // in the layer, so members from several layers keep the
                // order they were drawn in.
                let mut ranks: std::collections::HashMap<LayerId, usize> =
                    std::collections::HashMap::new();
                for (r, x) in doc
                    .pages
                    .iter()
                    .flat_map(|p| p.layers.iter())
                    .chain(doc.master.iter())
                    .enumerate()
                {
                    ranks.entry(x.id).or_insert(r);
                }
                let layer_rank = |l: LayerId| ranks.get(&l).copied().unwrap_or(usize::MAX);
                located.sort_by_key(|(_, l, i)| (layer_rank(*l), *i));
                // An id named twice lies at one place: group it once.
                located.dedup_by_key(|(id, _, _)| *id);
                let layer_id = located[0].1;
                let insert_at = located[0].2;
                let mut taken = take_out(doc, &located)?;
                let children = located
                    .iter()
                    .map(|(id, _, _)| taken.remove(id).ok_or(Error::ShapeNotFound(*id)))
                    .collect::<Result<Vec<_>>>()?;
                let gid = doc.ids_mut().shape();
                let mut group = Shape::new(gid, ShapeKind::Group { children });
                group.stroke = None;
                let target = &mut doc.layer_mut(layer_id)?.shapes;
                target.insert(insert_at.min(target.len()), group);
            }
            Command::SetOpacity { shapes, opacity } => {
                for id in shapes {
                    any(doc, *id)?;
                }
                for id in shapes {
                    any_mut(doc, *id)?.opacity = opacity.clamp(0.0, 1.0);
                }
            }
            Command::SetLocked { shapes, locked } => {
                for id in shapes {
                    any(doc, *id)?;
                }
                for id in shapes {
                    any_mut(doc, *id)?.locked = *locked;
                }
            }
            Command::SetVisible { shapes, visible } => {
                for id in shapes {
                    any(doc, *id)?;
                }
                for id in shapes {
                    any_mut(doc, *id)?.visible = *visible;
                }
            }
            Command::SetEffects { shape, effects } => {
                any_mut(doc, *shape)?.effects = effects.clone();
            }
            Command::SetEffectsAndOpacity { changes } => {
                // The last change of an object counts, as when applied
                // one after another.
                let wanted: std::collections::HashMap<ShapeId, &EffectsAndOpacity> =
                    changes.iter().map(|c| (c.shape, c)).collect();
                let mut found = std::collections::HashSet::with_capacity(wanted.len());
                each_shape(doc, &mut |s| {
                    if wanted.contains_key(&s.id) {
                        found.insert(s.id);
                    }
                });
                if let Some(c) = changes.iter().find(|c| !found.contains(&c.shape)) {
                    return Err(Error::ShapeNotFound(c.shape));
                }
                each_shape_mut(doc, &mut |s| {
                    if let Some(c) = wanted.get(&s.id) {
                        s.effects = c.effects.clone();
                        s.opacity = c.opacity.clamp(0.0, 1.0);
                    }
                });
            }
            Command::SetEffectStack {
                shape,
                effects,
                parked,
            } => {
                let s = any_mut(doc, *shape)?;
                s.effects = effects.clone();
                s.parked_effects = parked.clone();
            }
            Command::SetExtraPaint {
                shapes,
                fills,
                strokes,
                looks,
            } => {
                for id in shapes {
                    let s = any_mut(doc, *id)?;
                    s.extra_fills = fills.clone();
                    s.extra_strokes = strokes.clone();
                    let mut l = match looks {
                        Some(l) => l.clone(),
                        None => s.fill_looks.as_deref().cloned().unwrap_or_default(),
                    };
                    l.truncate(fills.len());
                    s.fill_looks = (!l.iter().all(|x| x.is_plain())).then(|| Box::new(l));
                }
            }
            Command::SetOverprint {
                shapes,
                fill,
                outline,
            } => {
                for id in shapes {
                    any(doc, *id)?;
                }
                for id in shapes {
                    let s = any_mut(doc, *id)?;
                    if let Some(f) = fill {
                        s.overprint_fill = *f;
                    }
                    if let Some(o) = outline {
                        s.overprint_outline = *o;
                    }
                }
            }
            Command::SetWrapText { shapes, wrap } => {
                for id in shapes {
                    any(doc, *id)?;
                }
                for id in shapes {
                    any_mut(doc, *id)?.wrap_text = *wrap;
                }
            }
            Command::LinkTextContent { shapes } => link_text_content(doc, shapes)?,
            Command::UnlinkTextContent { shapes } => {
                for id in shapes {
                    any(doc, *id)?;
                }
                let mut links = std::collections::BTreeSet::new();
                for id in shapes {
                    let s = any_mut(doc, *id)?;
                    if let Some(l) = s.content_link.take() {
                        links.insert(l);
                    }
                }
                // A text left alone in a link is linked to nothing.
                for l in links {
                    if let [last] = doc.content_link_members(l).as_slice() {
                        any_mut(doc, *last)?.content_link = None;
                    }
                }
            }
            Command::SetFillRule { shapes, rule } => {
                for id in shapes {
                    any(doc, *id)?;
                }
                for id in shapes {
                    any_mut(doc, *id)?.fill_rule = *rule;
                }
            }
            Command::SetWrapStyle { shapes, style } => {
                for id in shapes {
                    any(doc, *id)?;
                }
                let mut style = *style;
                if !style.offset.is_finite() {
                    style.offset = 0.0;
                }
                style.offset = style.offset.clamp(0.0, 1000.0);
                for id in shapes {
                    let s = any_mut(doc, *id)?;
                    s.wrap_text = true;
                    s.wrap_style = style;
                }
            }
            Command::SetLink { shapes, link } => {
                for id in shapes {
                    any(doc, *id)?;
                }
                for id in shapes {
                    any_mut(doc, *id)?.link = link.clone();
                }
            }
            Command::SetObjectData { shape, data } => {
                any_mut(doc, *shape)?.data = data.clone();
            }
            Command::SetPictureInks { shape, cmyk, inks } => {
                let s = any_mut(doc, *shape)?;
                if !matches!(s.kind, ShapeKind::Bitmap { .. }) {
                    return Err(Error::NotBitmap(*shape));
                }
                s.cmyk_bitmap = *cmyk;
                s.picture_inks = inks.clone();
            }
            Command::ConvertColors { shapes, to, spots } => {
                for id in shapes {
                    any(doc, *id)?;
                }
                crate::color_convert::convert_document(doc, shapes, *to, *spots);
            }
            Command::Recolor { shapes, recolor } => {
                for id in shapes {
                    any(doc, *id)?;
                }
                crate::recolor::recolor_document(doc, shapes, recolor);
            }
            Command::ReplaceFontFamily { from, to } => {
                doc.replace_font_family(from, to);
            }
            Command::ReplaceColors { pairs, shapes, parts } => {
                for id in shapes {
                    any(doc, *id)?;
                }
                crate::color_convert::replace_color_parts(doc, shapes, pairs, *parts);
            }
            Command::OrderRelative {
                shapes,
                reference,
                in_front,
            } => {
                let (layer, _) = doc.locate(*reference)?;
                let mut moved = Vec::new();
                for id in shapes {
                    if *id == *reference {
                        continue;
                    }
                    let (l, i) = doc.locate(*id)?;
                    if l != layer {
                        continue;
                    }
                    moved.push(doc.layer_mut(l)?.shapes.remove(i));
                }
                let (_, ri) = doc.locate(*reference)?;
                let at = if *in_front { ri + 1 } else { ri };
                let target = doc.layer_mut(layer)?;
                for (k, s) in moved.into_iter().enumerate() {
                    target.shapes.insert(at + k, s);
                }
            }
            Command::PlaceBeside {
                shapes,
                reference,
                in_front,
            } => {
                place_nested(doc, shapes, *reference, Some(*in_front))?;
            }
            Command::PlaceInGroup { shapes, group } => {
                place_nested(doc, shapes, *group, None)?;
            }
            Command::ReverseOrder { shapes } => {
                let mut slots: Vec<(LayerId, usize)> = Vec::new();
                for id in shapes {
                    slots.push(doc.locate(*id)?);
                }
                // Per layer, swap the shapes at the chosen indices in reverse.
                let mut by_layer: std::collections::BTreeMap<LayerId, Vec<usize>> =
                    Default::default();
                for (l, i) in slots {
                    by_layer.entry(l).or_default().push(i);
                }
                for (l, mut idx) in by_layer {
                    idx.sort_unstable();
                    let layer = doc.layer_mut(l)?;
                    let n = idx.len();
                    for k in 0..n / 2 {
                        layer.shapes.swap(idx[k], idx[n - 1 - k]);
                    }
                }
            }
            Command::Combine { shapes, style } => {
                if shapes.len() < 2 {
                    return Ok(());
                }
                let mut located: Vec<(ShapeId, LayerId, usize)> = shapes
                    .iter()
                    .map(|id| doc.locate(*id).map(|(l, i)| (*id, l, i)))
                    .collect::<Result<_>>()?;
                located.sort_by_key(|(_, _, i)| *i);
                // The result keeps the id of the topmost shape and takes the
                // attributes of `style` when it is one of the parts (the
                // last picked, #5826), else of the topmost.
                let top_id = located
                    .last()
                    .map(|(id, _, _)| *id)
                    .ok_or(Error::ShapeNotFound(shapes[0]))?;
                let look_id = style
                    .filter(|id| located.iter().any(|(l, _, _)| l == id))
                    .unwrap_or(top_id);
                let top = doc.shape(look_id)?.1.clone();
                let layer_id = located[0].1;
                let insert_at = located[0].2;
                // Open curves stay open (#1934): the result is an open
                // curve of several subpaths when any part is open, and the
                // parts that were closed keep a close of their own, so
                // they still fill and break apart as closed curves.
                let any_open = located.iter().any(|(id, _, _)| {
                    doc.shape(*id)
                        .is_ok_and(|(_, s)| matches!(s.kind, ShapeKind::Path { closed: false, .. }))
                });
                let mut path = BezPath::new();
                for (id, _, _) in &located {
                    let s = doc.shape(*id)?.1;
                    let part = s.page_path();
                    let open = matches!(s.kind, ShapeKind::Path { closed: false, .. });
                    if any_open && !open {
                        path.extend(close_subpaths(&part));
                    } else {
                        path.extend(part);
                    }
                }
                take_out(doc, &located)?;
                // The parts lie in page space: a mesh fill goes there too,
                // or becomes its mean colour where it would not cover them
                // all (a live test of 0.41: the colour was lost).
                let fill = top.fill.for_result(top.transform, &path);
                let mut combined = Shape::new(
                    top_id,
                    ShapeKind::Path {
                        path,
                        closed: !any_open,
                    },
                );
                combined.fill = fill;
                combined.stroke = top.stroke;
                combined.opacity = top.opacity;
                let target = &mut doc.layer_mut(layer_id)?.shapes;
                target.insert(insert_at.min(target.len()), combined);
            }
            Command::BreakApart { shape } | Command::BreakApartKeepHoles { shape } => {
                let keep_holes = matches!(self, Command::BreakApartKeepHoles { .. });
                let (layer_id, idx) = doc.locate(*shape)?;
                let s = doc.shape(*shape)?.1.clone();
                // A brush stroke: its band becomes a group of plain filled
                // curves where it was, and its path a plain line right
                // above it, keeping the object (a live test of 0.41: the
                // stroke stayed one object).
                if let (Some(parts), Some(st)) = (s.brush_band_parts(), s.stroke.as_ref()) {
                    let fill = st.fill.as_deref().cloned().unwrap_or(Fill::Solid(st.color));
                    let children: Vec<Shape> = parts
                        .into_iter()
                        .map(|path| {
                            let mut c = Shape::new(
                                doc.ids_mut().shape(),
                                ShapeKind::Path { path, closed: true },
                            );
                            c.fill = fill.clone();
                            c.stroke = None;
                            c
                        })
                        .collect();
                    let mut band = Shape::new(doc.ids_mut().shape(), ShapeKind::Group { children });
                    band.opacity = s.opacity;
                    band.name = s.name.clone();
                    let mut line = s.clone();
                    line.stroke = Some(Stroke {
                        width: Stroke::HAIRLINE,
                        widths: Vec::new(),
                        stretch: 1.0,
                        fill: None,
                        ..st.clone()
                    });
                    let layer = doc.layer_mut(layer_id)?;
                    if let Some(slot) = layer.shapes.get_mut(idx) {
                        *slot = line;
                    }
                    layer.shapes.insert(idx.min(layer.shapes.len()), band);
                    return Ok(());
                }
                // A clip frame breaks apart through its frame: each part
                // of the frame becomes a clip frame holding the contents
                // (#1607).
                let (path, closed, clip) = match &s.kind {
                    ShapeKind::Path { path, closed } => (path, closed, None),
                    ShapeKind::ClipFrame { frame, contents } => match &frame.kind {
                        ShapeKind::Path { path, closed } => (path, closed, Some((frame, contents))),
                        _ => return Ok(()),
                    },
                    _ => return Ok(()),
                };
                let mut parts: Vec<BezPath> = Vec::new();
                let mut cur = BezPath::new();
                for el in path.elements() {
                    if let PathEl::MoveTo(_) = el {
                        if !cur.elements().is_empty() {
                            parts.push(std::mem::take(&mut cur));
                        }
                    }
                    cur.push(*el);
                }
                if !cur.elements().is_empty() {
                    parts.push(cur);
                }
                if keep_holes {
                    parts = crate::shaping::islands_with_holes(parts);
                }
                if parts.len() < 2 {
                    return Ok(());
                }
                doc.layer_mut(layer_id)?.shapes.remove(idx);
                let pieces: Vec<Shape> = match clip {
                    None => {
                        let n = parts.len();
                        let mut ids: Vec<ShapeId> = (1..n).map(|_| doc.ids_mut().shape()).collect();
                        ids.insert(0, *shape);
                        parts
                            .into_iter()
                            .zip(ids)
                            .map(|(p, id)| {
                                // A closed part of an open curve (Combine
                                // of open and closed curves) comes out
                                // closed (#1934).
                                let closed =
                                    *closed || p.elements().last() == Some(&PathEl::ClosePath);
                                let mut piece = Shape::new(id, ShapeKind::Path { path: p, closed });
                                piece.transform = s.transform;
                                piece.fill = s.fill.clone();
                                piece.stroke = s.stroke.clone();
                                piece.opacity = s.opacity;
                                piece
                            })
                            .collect()
                    }
                    Some((frame, contents)) => {
                        let frames: Vec<Shape> = parts
                            .into_iter()
                            .map(|p| {
                                let mut f = (**frame).clone();
                                f.kind = ShapeKind::Path {
                                    path: p,
                                    closed: *closed,
                                };
                                f.node_types.clear();
                                f.spline = None;
                                f.spline_fixed.clear();
                                f.common_shape = None;
                                f
                            })
                            .collect();
                        clip_frame_pieces(doc, &s, contents, frames)
                    }
                };
                let layer = doc.layer_mut(layer_id)?;
                for (k, piece) in pieces.into_iter().enumerate() {
                    layer.shapes.insert(idx + k, piece);
                }
            }
            Command::PlaceInside { contents, frame } => {
                if contents.contains(frame) {
                    return Ok(());
                }
                // A clip frame inside another one (#4227): the objects
                // join its contents where it lies, brought into its space.
                if doc.shape(*frame).is_err() {
                    let plain = doc
                        .find_shape(*frame)
                        .filter(|f| !matches!(f.kind, ShapeKind::ClipFrame { .. } | ShapeKind::Group { .. }))
                        .is_some();
                    if plain {
                        return place_inside_grouped(doc, contents, *frame);
                    }
                    let nested = doc
                        .find_shape(*frame)
                        .filter(|f| matches!(f.kind, ShapeKind::ClipFrame { .. }))
                        .map(|f| f.transform)
                        .ok_or(Error::ShapeNotFound(*frame))?;
                    let top = doc.top_level_of(*frame).ok_or(Error::ShapeNotFound(*frame))?;
                    if contents.contains(&top) {
                        return Ok(());
                    }
                    let space = doc.parent_transform(*frame).unwrap_or(Affine::IDENTITY) * nested;
                    if space.determinant().abs() < 1e-12 {
                        return Ok(());
                    }
                    let back = space.inverse();
                    let mut ordered = Vec::with_capacity(contents.len());
                    for id in contents {
                        if !ordered.iter().any(|(_, o)| o == id) {
                            let (lid, i) = doc.locate(*id)?;
                            let li = doc.all_layers().position(|l| l.id == lid).unwrap_or(0);
                            ordered.push(((li, i), *id));
                        }
                    }
                    ordered.sort_by_key(|(at, _)| *at);
                    let mut inner = Vec::new();
                    for (_, id) in &ordered {
                        let (lid, i) = doc.locate(*id)?;
                        let mut s = doc.layer_mut(lid)?.shapes.remove(i);
                        s.transform_by(back);
                        inner.push(s);
                    }
                    if let Some(ShapeKind::ClipFrame { contents, .. }) =
                        doc.find_shape_mut(*frame).map(|f| &mut f.kind)
                    {
                        contents.extend(inner);
                    }
                    return Ok(());
                }
                doc.shape(*frame)?;
                for id in contents {
                    doc.shape(*id)?;
                }
                // The objects keep their stacking order inside the frame,
                // the lowest first, whatever order they were picked in: a
                // selection lists objects clicked one by one in the order
                // of the clicks, and objects picked front first came out
                // turned over (#2310).
                let place = |id: &ShapeId| -> Result<(usize, usize)> {
                    let (lid, i) = doc.locate(*id)?;
                    let li = doc.all_layers().position(|l| l.id == lid).unwrap_or(0);
                    Ok((li, i))
                };
                let mut ordered = Vec::with_capacity(contents.len());
                for id in contents {
                    if !ordered.iter().any(|(_, o)| o == id) {
                        ordered.push((place(id)?, *id));
                    }
                }
                ordered.sort_by_key(|(at, _)| *at);
                let mut inner = Vec::new();
                for (_, id) in &ordered {
                    let (lid, i) = doc.locate(*id)?;
                    inner.push(doc.layer_mut(lid)?.shapes.remove(i));
                }
                let (flid, fi) = doc.locate(*frame)?;
                let mut frame_shape = doc.layer_mut(flid)?.shapes.remove(fi);
                // A clip frame already: the objects join its contents,
                // over the ones it holds, brought into its space where it
                // was moved or sized since it was made (#6755: they landed
                // as far off as the frame had moved, out of sight).
                if let ShapeKind::ClipFrame { contents, .. } = &mut frame_shape.kind {
                    let space = frame_shape.transform;
                    if space != Affine::IDENTITY && space.determinant().abs() > 1e-12 {
                        let back = space.inverse();
                        for s in &mut inner {
                            s.transform_by(back);
                        }
                    }
                    contents.extend(inner);
                    let target = &mut doc.layer_mut(flid)?.shapes;
                    target.insert(fi.min(target.len()), frame_shape);
                    return Ok(());
                }
                // The clip frame keeps the object's id; the frame inside
                // it gets one of its own, so it can be found, painted and
                // reshaped (Extract Contents gives it the id back).
                frame_shape.id = doc.ids_mut().shape();
                let mut clip = Shape::new(
                    *frame,
                    ShapeKind::ClipFrame {
                        frame: Box::new(frame_shape.clone()),
                        contents: inner,
                    },
                );
                clip.name = frame_shape.name.clone();
                // Its object data stays with the object too (a Print Merge
                // placeholder keeps its Align and scale there).
                clip.data = frame_shape.data.clone();
                clip.opacity = frame_shape.opacity;
                let target = &mut doc.layer_mut(flid)?.shapes;
                target.insert(fi.min(target.len()), clip);
            }
            Command::ExtractFromClip { clip, shapes } => {
                extract_from_clip(doc, *clip, shapes)?;
            }
            Command::ExtractContents { clip } => {
                // A clip frame inside a group (a template's): its contents
                // come out onto the layer above the group, where they show,
                // and the frame stays in the group, empty, so that Place
                // Inside puts them back there (#4792: the contents stayed
                // clipped and the edit misplaced them).
                if doc.shape(*clip).is_err() {
                    let nested = doc
                        .find_shape(*clip)
                        .filter(|f| matches!(f.kind, ShapeKind::ClipFrame { .. }))
                        .map(|f| f.transform)
                        .ok_or(Error::ShapeNotFound(*clip))?;
                    let space = doc.parent_transform(*clip).unwrap_or(Affine::IDENTITY) * nested;
                    let top = doc.top_level_of(*clip).ok_or(Error::ShapeNotFound(*clip))?;
                    let (lid, i) = doc.locate(top)?;
                    let taken = match doc.find_shape_mut(*clip).map(|f| &mut f.kind) {
                        Some(ShapeKind::ClipFrame { contents, .. }) => std::mem::take(contents),
                        _ => Vec::new(),
                    };
                    let layer = doc.layer_mut(lid)?;
                    for (k, mut c) in taken.into_iter().enumerate() {
                        c.transform_by(space);
                        layer.shapes.insert(i + 1 + k, c);
                    }
                    return Ok(());
                }
                let (lid, i) = doc.locate(*clip)?;
                let s = doc.layer_mut(lid)?.shapes.remove(i);
                match s.kind {
                    ShapeKind::ClipFrame { frame, contents } => {
                        // The frame and the contents sit in the clip
                        // frame's own space: a clip frame moved, turned or
                        // resized since it was made carries that in its
                        // own transform, which goes onto each of them so
                        // they stay where they show (#1562).
                        let carried = s.transform;
                        let layer = doc.layer_mut(lid)?;
                        let mut f = *frame;
                        f.id = *clip;
                        f.transform_by(carried);
                        layer.shapes.insert(i, f);
                        for (k, mut c) in contents.into_iter().enumerate() {
                            c.transform_by(carried);
                            layer.shapes.insert(i + 1 + k, c);
                        }
                    }
                    other => doc
                        .layer_mut(lid)?
                        .shapes
                        .insert(i, Shape { kind: other, ..s }),
                }
            }
            Command::RenamePage { page, name } => doc.page_mut(*page)?.name = name.clone(),
            Command::DuplicatePage {
                page,
                before,
                contents,
            } => {
                let idx = doc
                    .pages
                    .iter()
                    .position(|p| p.id == *page)
                    .ok_or(Error::PageNotFound(*page))?;
                let src = doc.pages[idx].clone();
                let new_id = doc.ids_mut().page();
                let mut layers = Vec::with_capacity(src.layers.len());
                for l in &src.layers {
                    let lid = doc.ids_mut().layer();
                    let mut nl = Layer::new(lid, l.name.clone());
                    nl.visible = l.visible;
                    nl.printable = l.printable;
                    nl.locked = l.locked;
                    if *contents {
                        for s in &l.shapes {
                            nl.shapes.push(reid_shape(s, doc));
                        }
                    }
                    layers.push(nl);
                }
                let copy = Page {
                    id: new_id,
                    name: format!("{} (copy)", src.name),
                    size: src.size,
                    layers,
                    guides: src.guides.clone(),
                    background: src.background.clone(),
                };
                let at = if *before { idx } else { idx + 1 };
                doc.pages.insert(at, copy);
                inherit_master_page(doc, src.id, new_id);
            }
            Command::RenameLayer { layer, name } => doc.layer_mut(*layer)?.name = name.clone(),
            Command::ReorderLayer { layer, index } => {
                let (layers, _) = layer_list_mut(doc, *layer)?;
                let i = layers
                    .iter()
                    .position(|l| l.id == *layer)
                    .ok_or(Error::LayerNotFound(*layer))?;
                let l = layers.remove(i);
                let index = (*index).min(layers.len());
                layers.insert(index, l);
            }
            Command::MoveLayerToPage { layer, page, index } => {
                // Validate both ends before touching the source, including malformed
                // requests naming a master layer or a missing destination page.
                doc.page(*page)?;
                let source = doc
                    .pages
                    .iter()
                    .find(|p| p.layers.iter().any(|l| l.id == *layer))
                    .map(|p| p.id)
                    .ok_or(Error::LayerNotFound(*layer))?;
                if source == *page {
                    Command::ReorderLayer {
                        layer: *layer,
                        index: *index,
                    }
                    .apply(doc)?;
                } else {
                    let replacement = if doc.page(source)?.layers.len() == 1 {
                        Some(Layer::new(
                            doc.ids_mut().layer(),
                            doc.layer(*layer)?.name.clone(),
                        ))
                    } else {
                        None
                    };
                    let layers = &mut doc.page_mut(source)?.layers;
                    let at = layers
                        .iter()
                        .position(|l| l.id == *layer)
                        .ok_or(Error::LayerNotFound(*layer))?;
                    let moved = layers.remove(at);
                    if let Some(empty) = replacement {
                        layers.push(empty);
                    }
                    let layers = &mut doc.page_mut(*page)?.layers;
                    layers.insert((*index).min(layers.len()), moved);
                }
            }
            Command::ScaleEffects { shapes, factor } => {
                for id in shapes {
                    any(doc, *id)?;
                }
                for id in shapes {
                    any_mut(doc, *id)?.scale_effects(*factor);
                }
            }
            Command::SetShadow { shapes, shadow } => {
                for id in shapes {
                    any(doc, *id)?;
                }
                for id in shapes {
                    any_mut(doc, *id)?.shadow = *shadow;
                }
            }
            Command::AddGuide { page, guide } => doc.page_mut(*page)?.guides.push(guide.clone()),
            Command::MoveGuide { page, index, guide } => {
                let p = doc.page_mut(*page)?;
                if let Some(g) = p.guides.get_mut(*index) {
                    *g = guide.clone();
                }
            }
            Command::DeleteGuide { page, index } => {
                let p = doc.page_mut(*page)?;
                if *index < p.guides.len() {
                    p.guides.remove(*index);
                }
            }
            Command::SetGuides { page, guides } => doc.page_mut(*page)?.guides = guides.clone(),
            Command::SetMasterGuides { guides } => doc.master_guides = guides.clone(),
            Command::SetGuidesShown { page, shown } => match page {
                None => doc.master_guides_hidden = !*shown,
                Some(p) => {
                    doc.page(*p)?;
                    doc.page_guides_hidden.retain(|q| q != p);
                    if !*shown {
                        doc.page_guides_hidden.push(*p);
                    }
                }
            },
            Command::Ungroup { group } => {
                let (layer_id, idx) = doc.locate(*group)?;
                let g = doc.layer_mut(layer_id)?.shapes.remove(idx);
                // The group's perspective and envelopes stay on each of its
                // objects, which are drawn as they were (#674, #3714); its
                // other effects go.
                let group_path = g.local_path();
                let group_effects = g.effects.clone();
                let pieces: Vec<Shape> = match g.kind {
                    ShapeKind::Group { children } => children
                        .into_iter()
                        .map(|mut c| {
                            crate::live::take_group_perspectives(
                                &mut c,
                                &group_path,
                                &group_effects,
                            );
                            // And its envelopes, so text stays bent (#3714).
                            crate::live::take_group_envelopes(&mut c, &group_path, &group_effects);
                            c.absorb(g.transform);
                            // The group's uniform transparency stays on
                            // each of its objects.
                            c.absorb_opacity(g.opacity);
                            c
                        })
                        .collect(),
                    // A clip frame whose frame is a group comes apart into
                    // the group's objects, each a clip frame holding the
                    // contents, where it shows (#1605).
                    ShapeKind::ClipFrame { frame, contents }
                        if matches!(frame.kind, ShapeKind::Group { .. }) =>
                    {
                        let frame = *frame;
                        let (frame_transform, frame_opacity) = (frame.transform, frame.opacity);
                        let children = match frame.kind {
                            ShapeKind::Group { children } => children,
                            _ => Vec::new(),
                        };
                        let frames: Vec<Shape> = children
                            .into_iter()
                            .map(|mut c| {
                                c.absorb(frame_transform);
                                c.absorb_opacity(frame_opacity);
                                c
                            })
                            .collect();
                        let clip = Shape {
                            kind: ShapeKind::Group {
                                children: Vec::new(),
                            },
                            ..g
                        };
                        clip_frame_pieces(doc, &clip, &contents, frames)
                    }
                    // Not a group: put it back untouched.
                    other => vec![Shape { kind: other, ..g }],
                };
                let layer = doc.layer_mut(layer_id)?;
                for (k, piece) in pieces.into_iter().enumerate() {
                    layer.shapes.insert(idx + k, piece);
                }
            }
        }
        Ok(())
    }
}

/// [`Command::PlaceInside`] into `frame`, an object (no group, no clip
/// frame) inside a group (#5391): it becomes a clip frame where it lies
/// in the group, keeping its id, and the objects, taken from their
/// layers in stacking order, go inside it brought into the group's space,
/// so everything stays where it shows.
fn place_inside_grouped(doc: &mut Document, contents: &[ShapeId], frame: ShapeId) -> Result<()> {
    let top = doc.top_level_of(frame).ok_or(Error::ShapeNotFound(frame))?;
    if contents.contains(&top) || contents.contains(&frame) {
        return Ok(());
    }
    let space = doc.parent_transform(frame).unwrap_or(Affine::IDENTITY);
    if space.determinant().abs() < 1e-12 {
        return Ok(());
    }
    let back = space.inverse();
    let mut ordered = Vec::with_capacity(contents.len());
    for id in contents {
        if !ordered.iter().any(|(_, o)| o == id) {
            let (lid, i) = doc.locate(*id)?;
            let li = doc.all_layers().position(|l| l.id == lid).unwrap_or(0);
            ordered.push(((li, i), *id));
        }
    }
    ordered.sort_by_key(|(at, _)| *at);
    let mut inner = Vec::new();
    for (_, id) in &ordered {
        let (lid, i) = doc.locate(*id)?;
        let mut s = doc.layer_mut(lid)?.shapes.remove(i);
        s.transform_by(back);
        inner.push(s);
    }
    let new_id = doc.ids_mut().shape();
    let Some(slot) = doc.find_shape_mut(frame) else {
        return Err(Error::ShapeNotFound(frame));
    };
    let mut frame_shape = slot.clone();
    frame_shape.id = new_id;
    let mut clip = Shape::new(
        frame,
        ShapeKind::ClipFrame {
            frame: Box::new(frame_shape.clone()),
            contents: inner,
        },
    );
    clip.name = frame_shape.name.clone();
    clip.data = frame_shape.data.clone();
    clip.opacity = frame_shape.opacity;
    *slot = clip;
    Ok(())
}

/// Deep copy of a shape with fresh ids (groups included).
/// Any object, nested ones too.
fn any(doc: &Document, id: ShapeId) -> Result<&Shape> {
    doc.find_shape(id).ok_or(Error::ShapeNotFound(id))
}

/// Every object of the drawing, nested ones too (the objects of groups,
/// the frames and contents of clip frames), as [`any`] finds them.
fn each_shape(doc: &Document, f: &mut dyn FnMut(&Shape)) {
    fn walk(s: &Shape, f: &mut dyn FnMut(&Shape)) {
        f(s);
        match &s.kind {
            ShapeKind::Group { children } => children.iter().for_each(|c| walk(c, f)),
            ShapeKind::ClipFrame { frame, contents } => {
                walk(frame, f);
                contents.iter().for_each(|c| walk(c, f));
            }
            _ => {}
        }
    }
    for s in doc.all_layers().flat_map(|l| &l.shapes) {
        walk(s, f);
    }
}

/// [`each_shape`], to change them.
fn each_shape_mut(doc: &mut Document, f: &mut dyn FnMut(&mut Shape)) {
    fn walk(s: &mut Shape, f: &mut dyn FnMut(&mut Shape)) {
        f(s);
        match &mut s.kind {
            ShapeKind::Group { children } => children.iter_mut().for_each(|c| walk(c, f)),
            ShapeKind::ClipFrame { frame, contents } => {
                walk(frame, f);
                contents.iter_mut().for_each(|c| walk(c, f));
            }
            _ => {}
        }
    }
    for s in doc.all_layers_mut().flat_map(|l| &mut l.shapes) {
        walk(s, f);
    }
}

/// Any object to change, nested ones too.
/// The page box of the object `id`, nested ones too.
fn page_box(doc: &Document, id: ShapeId) -> Option<crate::geometry::Rect> {
    let parent = doc.parent_transform(id)?;
    let s = doc.find_shape(id)?;
    Some(crate::geometry::Shape::bounding_box(
        &(parent * s.page_path()),
    ))
}

/// When `id` is the frame of a clip frame: that clip frame and its page
/// box. A clip frame's gradient transparency is placed on its frame's
/// box, so a new outline of the frame must keep it in place (#1491).
fn clip_frame_of_frame(doc: &Document, id: ShapeId) -> Option<(ShapeId, crate::geometry::Rect)> {
    let holder = *doc.ancestors(id).last()?;
    match &doc.find_shape(holder)?.kind {
        ShapeKind::ClipFrame { frame, .. } if frame.id == id => {
            Some((holder, page_box(doc, holder)?))
        }
        _ => None,
    }
}

/// Keep the paint of the clip frame found by [`clip_frame_of_frame`]
/// where it lay on the page, now that its frame has a new outline.
fn keep_clip_frame_paint(doc: &mut Document, holder: Option<(ShapeId, crate::geometry::Rect)>) {
    let Some((id, before)) = holder else {
        return;
    };
    if let Some(after) = page_box(doc, id) {
        if let Some(s) = doc.find_shape_mut(id) {
            s.keep_paint_in_place(before, after);
        }
    }
}

/// [`Command::LinkTextContent`]: every text of `shapes`, and every text
/// linked with one of them already, under one key; the characters of the
/// first given to the others.
fn link_text_content(doc: &mut Document, shapes: &[ShapeId]) -> Result<()> {
    let mut ids: Vec<ShapeId> = Vec::new();
    for id in shapes {
        if !matches!(any(doc, *id)?.kind, ShapeKind::Text { .. }) {
            return Err(Error::NotText(*id));
        }
        if !ids.contains(id) {
            ids.push(*id);
        }
    }
    let Some(&first) = ids.first() else {
        return Ok(());
    };
    // The links the texts are in already join the new one.
    let old: std::collections::BTreeSet<u64> = ids
        .iter()
        .filter_map(|id| doc.find_shape(*id).and_then(|s| s.content_link))
        .collect();
    for l in &old {
        for m in doc.content_link_members(*l) {
            if !ids.contains(&m) {
                ids.push(m);
            }
        }
    }
    if ids.len() < 2 {
        return Ok(());
    }
    let first_shape = any(doc, first)?;
    let key = match old.iter().next() {
        Some(l) => *l,
        None => {
            let seed = first_shape
                .uid
                .map(|u| (u.0 as u64) ^ ((u.0 >> 64) as u64))
                .unwrap_or(first.raw());
            doc.fresh_content_link(seed)
        }
    };
    let text = crate::linked_text::text_of(first_shape).unwrap_or_default();
    for id in ids {
        let s = any_mut(doc, id)?;
        s.content_link = Some(key);
        if let ShapeKind::Text { spans, .. } = &mut s.kind {
            crate::linked_text::retext_spans(spans, &text);
        }
    }
    Ok(())
}

/// The group all of `shapes` lie in directly, when they are not on a
/// layer of their own (#6237); `None` for objects on a layer, in
/// different groups, or in a clip frame.
fn one_group_holding(doc: &Document, shapes: &[ShapeId]) -> Option<ShapeId> {
    let mut parent = None;
    for id in shapes {
        let p = *doc.ancestors(*id).last()?;
        if parent.is_some_and(|q| q != p) {
            return None;
        }
        parent = Some(p);
    }
    let parent = parent?;
    let ShapeKind::Group { children } = &doc.find_shape(parent)?.kind else {
        return None;
    };
    shapes
        .iter()
        .all(|id| children.iter().any(|c| c.id == *id))
        .then_some(parent)
}

fn any_mut(doc: &mut Document, id: ShapeId) -> Result<&mut Shape> {
    doc.find_shape_mut(id).ok_or(Error::ShapeNotFound(id))
}

/// The list holding `layer`: the master layers (then true) or the layers
/// of its page.
fn layer_list_mut(doc: &mut Document, layer: LayerId) -> Result<(&mut Vec<Layer>, bool)> {
    if doc.master.iter().any(|l| l.id == layer) {
        return Ok((&mut doc.master, true));
    }
    doc.pages
        .iter_mut()
        .map(|p| &mut p.layers)
        .find(|layers| layers.iter().any(|l| l.id == layer))
        .map(|layers| (layers, false))
        .ok_or(Error::LayerNotFound(layer))
}

/// Where an object lies: on a layer, or in a group, at that index.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Holder {
    Layer(LayerId),
    Group(ShapeId),
}

/// The list holding `id` in `shapes` (a layer's or a group's): the
/// group's id, or `None` for `shapes` itself, with the index. Objects in
/// clip frames are not found.
fn holder_in(shapes: &[Shape], id: ShapeId) -> Option<(Option<ShapeId>, usize)> {
    if let Some(i) = shapes.iter().position(|s| s.id == id) {
        return Some((None, i));
    }
    shapes.iter().find_map(|s| match &s.kind {
        ShapeKind::Group { children } => {
            holder_in(children, id).map(|(g, i)| (Some(g.unwrap_or(s.id)), i))
        }
        _ => None,
    })
}

fn holder_of(doc: &Document, id: ShapeId) -> Option<(Holder, usize)> {
    doc.all_layers().find_map(|l| {
        holder_in(&l.shapes, id).map(|(g, i)| (g.map_or(Holder::Layer(l.id), Holder::Group), i))
    })
}

/// The list of `holder`, to change it.
fn holder_list(doc: &mut Document, holder: Holder) -> Result<&mut Vec<Shape>> {
    match holder {
        Holder::Layer(l) => Ok(&mut doc.layer_mut(l)?.shapes),
        Holder::Group(g) => match &mut any_mut(doc, g)?.kind {
            ShapeKind::Group { children } => Ok(children),
            _ => Err(Error::ShapeNotFound(g)),
        },
    }
}

/// Groups left with no objects, at any depth, go.
fn drop_empty_groups(shapes: &mut Vec<Shape>) {
    shapes.retain_mut(|s| match &mut s.kind {
        ShapeKind::Group { children } => {
            drop_empty_groups(children);
            !children.is_empty()
        }
        ShapeKind::ClipFrame { contents, .. } => {
            drop_empty_groups(contents);
            true
        }
        _ => true,
    });
}

/// [`Command::PlaceBeside`] (`in_front` given) and
/// [`Command::PlaceInGroup`] (`None`: into the group `target`, on top).
/// Take `id` out of `shapes` or the groups and clip frame contents in
/// them (not out of a frame's own outline).
fn take_nested(shapes: &mut Vec<Shape>, id: ShapeId) -> Option<Shape> {
    if let Some(i) = shapes.iter().position(|s| s.id == id) {
        return Some(shapes.remove(i));
    }
    shapes.iter_mut().find_map(|s| match &mut s.kind {
        ShapeKind::Group { children } => take_nested(children, id),
        ShapeKind::ClipFrame { contents, .. } => take_nested(contents, id),
        _ => None,
    })
}

/// [`Command::ExtractFromClip`]: each of `shapes` inside the contents of
/// `clip` comes out with its place on the page, in drawing order, just
/// above the top object holding the frame.
fn extract_from_clip(doc: &mut Document, clip: ShapeId, shapes: &[ShapeId]) -> Result<()> {
    if !matches!(
        doc.find_shape(clip).ok_or(Error::ShapeNotFound(clip))?.kind,
        ShapeKind::ClipFrame { .. }
    ) {
        return Err(Error::ShapeNotFound(clip));
    }
    let top = doc.top_level_of(clip).ok_or(Error::ShapeNotFound(clip))?;
    let mut moving: Vec<Shape> = Vec::new();
    for id in shapes {
        let inside = doc.ancestors(*id);
        // Only the contents of this frame, each once, and not one whose
        // holder also comes out.
        if !inside.contains(&clip) || inside.iter().any(|a| shapes.contains(a)) {
            continue;
        }
        if moving.iter().any(|m| m.id == *id) {
            continue;
        }
        let space = doc.parent_transform(*id).unwrap_or(Affine::IDENTITY);
        let taken = match doc.find_shape_mut(clip).map(|f| &mut f.kind) {
            Some(ShapeKind::ClipFrame { contents, .. }) => take_nested(contents, *id),
            _ => None,
        };
        if let Some(mut s) = taken {
            s.transform_by(space);
            moving.push(s);
        }
    }
    if moving.is_empty() {
        return Ok(());
    }
    if let Some(ShapeKind::ClipFrame { contents, .. }) = doc.find_shape_mut(clip).map(|f| &mut f.kind) {
        drop_empty_groups(contents);
    }
    let (lid, i) = doc.locate(top)?;
    let layer = doc.layer_mut(lid)?;
    for (k, s) in moving.into_iter().enumerate() {
        layer.shapes.insert(i + 1 + k, s);
    }
    Ok(())
}

fn place_nested(
    doc: &mut Document,
    shapes: &[ShapeId],
    target: ShapeId,
    in_front: Option<bool>,
) -> Result<()> {
    // Where the objects go: beside the reference, in its holder, or in
    // the group.
    let into = match in_front {
        Some(_) => {
            holder_of(doc, target)
                .ok_or(Error::ShapeNotFound(target))?
                .0
        }
        None => {
            if !matches!(
                doc.find_shape(target)
                    .ok_or(Error::ShapeNotFound(target))?
                    .kind,
                ShapeKind::Group { .. }
            ) {
                return Err(Error::ShapeNotFound(target));
            }
            if holder_of(doc, target).is_none() {
                return Err(Error::ShapeNotFound(target));
            }
            Holder::Group(target)
        }
    };
    // The target and the groups holding it cannot go inside it.
    let mut above = doc.ancestors(target);
    above.push(target);
    // Bottom first, as they are drawn, each once; with its place on the
    // page.
    // (object, its parent's transform to the page)
    let mut moving: Vec<(Shape, Affine)> = Vec::new();
    let mut seen = Vec::new();
    for id in shapes {
        if above.contains(id) || seen.contains(id) {
            continue;
        }
        let Some((holder, _)) = holder_of(doc, *id) else {
            continue;
        };
        // An object inside one that also moves goes with it.
        if doc.ancestors(*id).iter().any(|a| shapes.contains(a)) {
            continue;
        }
        let parent = doc.parent_transform(*id).unwrap_or(Affine::IDENTITY);
        let list = holder_list(doc, holder)?;
        let Some(i) = list.iter().position(|s| s.id == *id) else {
            continue;
        };
        let s = list.remove(i);
        seen.push(*id);
        moving.push((s, parent));
    }
    if moving.is_empty() {
        return Ok(());
    }
    let into_space = match into {
        Holder::Layer(_) => Affine::IDENTITY,
        Holder::Group(g) => {
            let parent = doc.parent_transform(g).unwrap_or(Affine::IDENTITY);
            parent * doc.find_shape(g).map_or(Affine::IDENTITY, |s| s.transform)
        }
    };
    let det = into_space.determinant();
    if !det.is_finite() || det.abs() < 1e-12 {
        return Err(Error::ShapeNotFound(target));
    }
    let to_local = into_space.inverse();
    let list = holder_list(doc, into)?;
    let at = match in_front {
        Some(front) => {
            let ri = list
                .iter()
                .position(|s| s.id == target)
                .ok_or(Error::ShapeNotFound(target))?;
            if front {
                ri + 1
            } else {
                ri
            }
        }
        None => list.len(),
    };
    for (k, (mut s, parent)) in moving.into_iter().enumerate() {
        // From the space it was in to the one it goes into: the same
        // place on the page, its effects carried along.
        let change = to_local * parent;
        if change != Affine::IDENTITY {
            s.transform_by(change);
        }
        list.insert(at + k, s);
    }
    for layer in doc.all_layers_mut() {
        drop_empty_groups(&mut layer.shapes);
    }
    Ok(())
}

/// Take the objects `ids` out of `shapes`, inside groups and clip frames
/// too; a group left with nothing by it goes as well.
fn remove_shapes(shapes: &mut Vec<Shape>, ids: &[ShapeId]) {
    shapes.retain(|s| !ids.contains(&s.id));
    shapes.retain_mut(|s| match &mut s.kind {
        ShapeKind::Group { children } if !children.is_empty() => {
            remove_shapes(children, ids);
            !children.is_empty()
        }
        ShapeKind::ClipFrame { contents, .. } => {
            remove_shapes(contents, ids);
            true
        }
        _ => true,
    });
}

/// A copy of `s` with new ids all through it: in groups, and in clip
/// frames' frames and contents (a page copy whose clip frames kept their
/// ids had two objects of one id, and a change to the copy went to the
/// original, #377).
/// The clip frame `clip` taken apart into one clip frame per frame in
/// `frames` (each in the clip frame's space, as its frame was), every one
/// holding `contents`, so the picture stays as it was: the first keeps
/// the clip frame's id (and its frame the frame's), the others get ids of
/// their own and copies of the contents with fresh ids (#1605, #1607).
fn clip_frame_pieces(
    doc: &mut Document,
    clip: &Shape,
    contents: &[Shape],
    frames: Vec<Shape>,
) -> Vec<Shape> {
    let frame_id = match &clip.kind {
        ShapeKind::ClipFrame { frame, .. } => Some(frame.id),
        _ => None,
    };
    frames
        .into_iter()
        .enumerate()
        .map(|(k, mut frame)| {
            let mut piece = clip.clone();
            let contents = if k == 0 {
                if let Some(id) = frame_id {
                    frame.id = id;
                }
                contents.to_vec()
            } else {
                piece.id = doc.ids_mut().shape();
                piece.uid = None;
                frame = frame.with_fresh_ids(&mut || doc.ids_mut().shape());
                contents
                    .iter()
                    .map(|c| c.with_fresh_ids(&mut || doc.ids_mut().shape()))
                    .collect()
            };
            piece.kind = ShapeKind::ClipFrame {
                frame: Box::new(frame),
                contents,
            };
            piece
        })
        .collect()
}

/// `path` with every subpath that has a segment ended by a close.
pub fn close_subpaths(path: &BezPath) -> BezPath {
    let mut out = BezPath::new();
    // Whether the subpath being copied has a segment and no close yet.
    let mut open = false;
    for el in path.elements() {
        match el {
            PathEl::MoveTo(_) => {
                if open {
                    out.close_path();
                }
                open = false;
            }
            PathEl::ClosePath => open = false,
            _ => open = true,
        }
        out.push(*el);
    }
    if open {
        out.close_path();
    }
    out
}

fn reid_shape(s: &Shape, doc: &mut Document) -> Shape {
    let mut c = s.clone();
    c.id = doc.ids_mut().shape();
    match &mut c.kind {
        ShapeKind::Group { children } => {
            let copies: Vec<Shape> = children.iter().map(|ch| reid_shape(ch, doc)).collect();
            *children = copies;
        }
        ShapeKind::ClipFrame { frame, contents } => {
            **frame = reid_shape(frame, doc);
            let copies: Vec<Shape> = contents.iter().map(|ch| reid_shape(ch, doc)).collect();
            *contents = copies;
        }
        _ => {}
    }
    c
}

/// Give every object linked to an object style the style's parts again,
/// inside groups and clip frames too; links to missing styles go.
fn restyle(doc: &mut Document) {
    fn walk(shape: &mut Shape, styles: &[ObjectStyle]) {
        if let Some(id) = shape.style {
            match styles.iter().find(|s| s.id == id) {
                Some(st) => st.apply_to(shape),
                None => shape.style = None,
            }
        }
        match &mut shape.kind {
            ShapeKind::Group { children } => {
                for c in children {
                    walk(c, styles);
                }
            }
            ShapeKind::ClipFrame { frame, contents } => {
                walk(frame, styles);
                for c in contents {
                    walk(c, styles);
                }
            }
            _ => {}
        }
    }
    let styles = doc.object_styles.clone();
    for layer in doc.all_layers_mut() {
        for shape in &mut layer.shapes {
            walk(shape, &styles);
        }
    }
}

/// Run `f` on `shape` and, when it is a group, on everything inside it
/// (groups within groups too), as a fill or outline given to a group
/// reaches its objects.
/// `f` on `shape` and on everything a group holds; on a clip frame also on
/// its frame (the object that is drawn), not on its contents.
/// Swap Colors: swap the colours of the objects of `wanted` under
/// `shape` (nested ones too; `on`: `shape` is inside one of them), each
/// once, noting the ones met in `found`. A group's objects swap each on
/// their own; a clip frame swaps its own colours (and its frame's, as a
/// fill given to it would), and objects in it swap only when named.
fn swap_colors_under(
    shape: &mut Shape,
    wanted: &std::collections::HashSet<ShapeId>,
    found: &mut std::collections::HashSet<ShapeId>,
    on: bool,
) {
    let named = wanted.contains(&shape.id);
    if named {
        found.insert(shape.id);
    }
    let on = on || named;
    if on && !matches!(shape.kind, ShapeKind::Group { .. }) {
        swap_own_colors(shape);
    }
    match &mut shape.kind {
        ShapeKind::Group { children } => {
            for c in children {
                swap_colors_under(c, wanted, found, on);
            }
        }
        ShapeKind::ClipFrame { frame, contents } => {
            if on {
                // Swapped with the clip frame already.
                note_wanted(frame, wanted, found);
            } else {
                swap_colors_under(frame, wanted, found, false);
            }
            for c in contents {
                swap_colors_under(c, wanted, found, false);
            }
        }
        _ => {}
    }
}

/// Note `shape` and the objects in it that are in `wanted`.
fn note_wanted(
    shape: &Shape,
    wanted: &std::collections::HashSet<ShapeId>,
    found: &mut std::collections::HashSet<ShapeId>,
) {
    if wanted.contains(&shape.id) {
        found.insert(shape.id);
    }
    match &shape.kind {
        ShapeKind::Group { children } => {
            children.iter().for_each(|c| note_wanted(c, wanted, found))
        }
        ShapeKind::ClipFrame { frame, contents } => {
            note_wanted(frame, wanted, found);
            contents.iter().for_each(|c| note_wanted(c, wanted, found));
        }
        _ => {}
    }
}

/// Swap the fill and outline colours of one object (not a group).
fn swap_own_colors(shape: &mut Shape) {
    let fill_color = shape.fill.preview_color();
    let outline_color = shape.stroke.as_ref().map(|st| st.color);
    if fill_color.is_none() && outline_color.is_none() {
        return;
    }
    let fill = outline_color.map_or(Fill::None, Fill::Solid);
    let paint = fill_color.map(|color| Stroke {
        color,
        ..Stroke::default()
    });
    let fields = [crate::patch::StrokeField::Paint];
    // As a fill and an outline set on the object: a clip frame's frame
    // takes them too.
    for_group_deep(shape, &mut |s| {
        s.fill = fill.clone();
        s.stroke = paint
            .as_ref()
            .map(|p| crate::patch::patch_stroke(s.stroke.as_ref(), p, &fields));
    });
}

fn for_group_deep(shape: &mut Shape, f: &mut dyn FnMut(&mut Shape)) {
    f(shape);
    match &mut shape.kind {
        ShapeKind::Group { children } => {
            for c in children {
                for_group_deep(c, f);
            }
        }
        ShapeKind::ClipFrame { frame, .. } => for_group_deep(frame, f),
        _ => {}
    }
}

/// The map taking box `from` onto box `to`, each side onto its side;
/// `None` when either box has no width or height, or they are the same.
fn box_to_box(
    from: crate::geometry::Rect,
    to: crate::geometry::Rect,
) -> Option<crate::geometry::Affine> {
    use crate::geometry::Affine;
    let ok = |r: crate::geometry::Rect| {
        r.width() > 1e-9 && r.height() > 1e-9 && r.x0.is_finite() && r.y0.is_finite()
    };
    if !(ok(from) && ok(to)) || from == to {
        return None;
    }
    Some(
        Affine::translate((to.x0, to.y0))
            * Affine::scale_non_uniform(to.width() / from.width(), to.height() / from.height())
            * Affine::translate((-from.x0, -from.y0)),
    )
}

/// Take the objects `located` names (id, layer, place) off their layers,
/// walking each layer once: taking them one at a time, each a
/// `Vec::remove`, made Group and Combine of tens of thousands of objects
/// take a minute. An object not on its layer is left out.
fn take_out(
    doc: &mut Document,
    located: &[(ShapeId, LayerId, usize)],
) -> Result<std::collections::HashMap<ShapeId, Shape>> {
    let mut by_layer: Vec<(LayerId, std::collections::HashSet<ShapeId>)> = Vec::new();
    for (id, l, _) in located {
        match by_layer.iter_mut().find(|(x, _)| x == l) {
            Some((_, ids)) => {
                ids.insert(*id);
            }
            None => by_layer.push((*l, std::collections::HashSet::from([*id]))),
        }
    }
    let mut out = std::collections::HashMap::with_capacity(located.len());
    for (l, ids) in by_layer {
        let layer = doc.layer_mut(l)?;
        let all = std::mem::take(&mut layer.shapes);
        layer.shapes.reserve(all.len().saturating_sub(ids.len()));
        for s in all {
            if ids.contains(&s.id) && !out.contains_key(&s.id) {
                out.insert(s.id, s);
            } else {
                layer.shapes.push(s);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    /// Master pages (#4733): A for every page with facing left and right
    /// layers, B based on A; a page shows only its own master page's
    /// layers and the master layers of no master page; pages added after
    /// a page take its master page; deleting a master page takes its
    /// layers away.
    #[test]
    fn master_pages_show_only_on_their_pages() {
        let mut e = crate::Engine::new(Document::new("t", Size::new(100.0, 100.0)));
        for _ in 0..3 {
            e.run(&Command::AddPage {
                name: None,
                size: Size::new(100.0, 100.0),
                layer: None,
            })
            .unwrap();
        }
        e.run(&Command::AddMasterLayer {
            name: "Everywhere".into(),
            scope: MasterScope::All,
        })
        .unwrap();
        e.run(&Command::AddMasterPage {
            prefix: "A".into(),
            name: "Master".into(),
            facing: true,
            based_on: None,
        })
        .unwrap();
        let doc = e.document();
        let a = doc.metadata.master_pages[0].clone();
        assert_eq!(a.title(), "A-Master");
        assert_eq!(a.layers.len(), 2);
        let names: Vec<&str> = a
            .layers
            .iter()
            .map(|id| doc.master.iter().find(|l| l.id == *id).unwrap().name.as_str())
            .collect();
        assert_eq!(names, ["A-Master (left)", "A-Master (right)"]);
        // Same name taken, or empty: refused.
        assert!(e
            .run(&Command::AddMasterPage {
                prefix: "A".into(),
                name: String::new(),
                facing: false,
                based_on: None,
            })
            .is_err());
        e.run(&Command::AddMasterPage {
            prefix: "B".into(),
            name: "Master".into(),
            facing: false,
            based_on: Some("A".into()),
        })
        .unwrap();
        let pages: Vec<PageId> = e.document().pages.iter().map(|p| p.id).collect();
        e.run(&Command::ApplyMasterPage {
            pages: pages[0..2].to_vec(),
            prefix: Some("A".into()),
        })
        .unwrap();
        e.run(&Command::ApplyMasterPage {
            pages: vec![pages[3]],
            prefix: Some("B".into()),
        })
        .unwrap();
        let names_on = |e: &crate::Engine, i: usize| -> Vec<String> {
            let doc = e.document();
            doc.layers_for_page(doc.pages[i].id)
                .unwrap()
                .iter()
                .filter(|l| doc.master.iter().any(|m| m.id == l.id) && !l.desktop)
                .map(|l| l.name.clone())
                .collect()
        };
        assert_eq!(names_on(&e, 0), ["Everywhere", "A-Master (right)"]);
        assert_eq!(names_on(&e, 1), ["Everywhere", "A-Master (left)"]);
        assert_eq!(names_on(&e, 2), ["Everywhere"]);
        assert_eq!(names_on(&e, 3), ["Everywhere", "B-Master (left)"]);
        // Moving page 4's master to A takes it from B.
        e.run(&Command::ApplyMasterPage {
            pages: vec![pages[3]],
            prefix: Some("A".into()),
        })
        .unwrap();
        assert!(e.document().metadata.master_pages[1].pages.is_empty());
        // A page inserted after page 1 takes A.
        e.run(&Command::InsertPage {
            at: 1,
            name: None,
            size: Size::new(100.0, 100.0),
            layer: None,
            shapes: Vec::new(),
        })
        .unwrap();
        let new = e.document().pages[1].id;
        assert_eq!(e.document().master_page_on(new).unwrap().prefix, "A");
        // Rename follows into the layer names; delete takes the layers.
        e.run(&Command::RenameMasterPage {
            prefix: "A".into(),
            new_prefix: "C".into(),
            name: "Body".into(),
        })
        .unwrap();
        assert!(e.document().master.iter().any(|l| l.name == "C-Body (left)"));
        let before = e.document().master.len();
        e.run(&Command::DeleteMasterPage { prefix: "C".into() }).unwrap();
        assert_eq!(e.document().master.len(), before - 2);
        assert_eq!(names_on(&e, 0), ["Everywhere"]);
        e.undo().unwrap();
        assert_eq!(names_on(&e, 0), ["Everywhere", "C-Body (right)"]);
    }

    /// The Objects docker's moves (#2672): objects go next to an object
    /// inside a group, into a group on top, change places inside one and
    /// come out of one, staying where they show on the page; a group
    /// cannot go inside itself, an emptied group goes, one undo step each.
    #[test]
    fn objects_move_into_out_of_and_inside_groups() {
        use crate::document::ShapeKind;
        let mut e = crate::Engine::default();
        let layer = e.document().pages[0].layers[0].id;
        let rect = |e: &mut crate::Engine, x: f64| {
            let id = e.new_shape_id();
            let shape = Shape::new(
                id,
                ShapeKind::Rect {
                    rect: crate::Rect::new(x, 0.0, x + 10.0, 10.0),
                    radius: 0.0,
                    corners: None,
                },
            );
            e.run(&Command::AddShape { layer, shape }).unwrap();
            id
        };
        let a = rect(&mut e, 0.0);
        let b = rect(&mut e, 20.0);
        let c = rect(&mut e, 40.0);
        let d = rect(&mut e, 60.0);
        e.run(&Command::Group { shapes: vec![c, d] }).unwrap();
        let g = e.document().pages[0].layers[0].shapes[2].id;
        // The group moved: its objects sit in its own space.
        e.run(&Command::TransformShapes {
            shapes: vec![g],
            transform: Affine::translate((5.0, 7.0)),
        })
        .unwrap();
        let top = |e: &crate::Engine| -> Vec<ShapeId> {
            e.document().pages[0].layers[0]
                .shapes
                .iter()
                .map(|s| s.id)
                .collect()
        };
        let kids = |e: &crate::Engine| -> Vec<ShapeId> {
            match &e.document().find_shape(g).map(|s| &s.kind) {
                Some(ShapeKind::Group { children }) => children.iter().map(|s| s.id).collect(),
                _ => Vec::new(),
            }
        };
        let on_page = |e: &crate::Engine, id| e.document().shape_on_page(id).unwrap().bounds();
        let a_was = on_page(&e, a);
        assert_eq!(top(&e), vec![a, b, g]);
        assert_eq!(kids(&e), vec![c, d]);
        // a goes in front of c, inside the group, where it was on the page.
        e.run(&Command::PlaceBeside {
            shapes: vec![a],
            reference: c,
            in_front: true,
        })
        .unwrap();
        assert_eq!(top(&e), vec![b, g]);
        assert_eq!(kids(&e), vec![c, a, d]);
        let a_now = on_page(&e, a);
        assert!((a_now.x0 - a_was.x0).abs() < 1e-9 && (a_now.y0 - a_was.y0).abs() < 1e-9);
        // b into the group, on top.
        e.run(&Command::PlaceInGroup {
            shapes: vec![b],
            group: g,
        })
        .unwrap();
        assert_eq!(top(&e), vec![g]);
        assert_eq!(kids(&e), vec![c, a, d, b]);
        // d behind c: the order inside the group changes.
        e.run(&Command::PlaceBeside {
            shapes: vec![d],
            reference: c,
            in_front: false,
        })
        .unwrap();
        assert_eq!(kids(&e), vec![d, c, a, b]);
        // The group cannot go into itself or next to its own objects.
        e.run(&Command::PlaceInGroup {
            shapes: vec![g],
            group: g,
        })
        .unwrap();
        e.run(&Command::PlaceBeside {
            shapes: vec![g],
            reference: c,
            in_front: true,
        })
        .unwrap();
        assert_eq!(top(&e), vec![g]);
        assert_eq!(kids(&e), vec![d, c, a, b]);
        // a comes out, in front of the group, where it was on the page.
        e.run(&Command::PlaceBeside {
            shapes: vec![a],
            reference: g,
            in_front: true,
        })
        .unwrap();
        assert_eq!(top(&e), vec![g, a]);
        let a_out = on_page(&e, a);
        assert!((a_out.x0 - a_was.x0).abs() < 1e-9 && (a_out.y0 - a_was.y0).abs() < 1e-9);
        assert_eq!(
            e.document().find_shape(a).unwrap().transform,
            Affine::IDENTITY,
            "back on the layer, in page space"
        );
        // One undo step each.
        e.undo().unwrap();
        assert_eq!(kids(&e), vec![d, c, a, b]);
        // Emptied, the group goes.
        e.run(&Command::PlaceBeside {
            shapes: vec![d, c, a, b],
            reference: g,
            in_front: false,
        })
        .unwrap();
        assert_eq!(top(&e), vec![d, c, a, b]);
        assert!(e.document().find_shape(g).is_none());
    }

    /// Fill winding (#1211): the command sets the objects' fill rule in
    /// one undo step, an unknown object changes nothing, and the rule
    /// survives a `.tdraw`-style round trip through serde.
    #[test]
    fn set_fill_rule_sets_the_rule_and_undoes() {
        use crate::document::ShapeKind;
        use crate::shaping::FillRule;
        let mut e = crate::Engine::default();
        let layer = e.document().pages[0].layers[0].id;
        let id = e.new_shape_id();
        let shape = Shape::new(
            id,
            ShapeKind::Rect {
                rect: crate::Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            },
        );
        e.run(&Command::AddShape { layer, shape }).unwrap();
        let rule = |e: &crate::Engine| e.document().find_shape(id).unwrap().fill_rule;
        assert_eq!(rule(&e), FillRule::EvenOdd);
        e.run(&Command::SetFillRule {
            shapes: vec![id],
            rule: FillRule::NonZero,
        })
        .unwrap();
        assert_eq!(rule(&e), FillRule::NonZero);
        let json = serde_json::to_string(e.document().find_shape(id).unwrap()).unwrap();
        let back: Shape = serde_json::from_str(&json).unwrap();
        assert_eq!(back.fill_rule, FillRule::NonZero);
        e.undo().unwrap();
        assert_eq!(rule(&e), FillRule::EvenOdd);
        let json = serde_json::to_string(e.document().find_shape(id).unwrap()).unwrap();
        assert!(!json.contains("fill_rule"), "even-odd is left out");
        assert!(e
            .run(&Command::SetFillRule {
                shapes: vec![crate::ShapeId(4242)],
                rule: FillRule::NonZero,
            })
            .is_err());
    }

    /// Swap Colors: fill and outline colours change places on each
    /// object, inside groups each on its own; an object selected with its
    /// group swaps once; others stay; one undo step; an unknown object
    /// changes nothing.
    #[test]
    fn swap_colors_swaps_each_object_once() {
        use crate::document::ShapeKind;
        use crate::{Color, Fill};
        let red = Color::rgb8(200, 0, 0);
        let blue = Color::rgb8(0, 0, 200);
        let green = Color::rgb8(0, 200, 0);
        let mut doc = Document::new("t", Size::new(100.0, 100.0));
        let mut ids = doc.ids().clone();
        let mut rect = |fill: Option<Color>, stroke: Option<Color>| {
            let mut s = Shape::new(
                ids.shape(),
                ShapeKind::Rect {
                    rect: crate::Rect::new(0.0, 0.0, 10.0, 10.0),
                    radius: 0.0,
                    corners: None,
                },
            );
            s.fill = fill.map_or(Fill::None, Fill::Solid);
            s.stroke = stroke.map(|color| Stroke {
                color,
                width: 2.0,
                ..Stroke::default()
            });
            s
        };
        let a = rect(Some(red), Some(blue));
        let b = rect(Some(blue), None);
        let c = rect(None, Some(green));
        let d = rect(None, None);
        let e = rect(Some(red), Some(blue));
        let (a_id, b_id, c_id, d_id, e_id) = (a.id, b.id, c.id, d.id, e.id);
        let group = Shape::new(
            ids.shape(),
            ShapeKind::Group {
                children: vec![b, c, d],
            },
        );
        let g_id = group.id;
        doc.set_ids(ids);
        doc.pages[0].layers[0].shapes = vec![a, group, e];
        let mut engine = crate::Engine::new(doc);
        let before = engine.document().clone();
        let paint = |e: &crate::Engine, id| {
            let s = e.document().find_shape(id).unwrap();
            (
                s.fill.clone(),
                s.stroke.as_ref().map(|st| (st.color, st.width)),
            )
        };
        engine
            .run(&Command::SwapColors {
                shapes: vec![a_id, g_id, b_id],
            })
            .unwrap();
        // The outline keeps its width, only its colour changes.
        assert_eq!(paint(&engine, a_id), (Fill::Solid(blue), Some((red, 2.0))));
        let hairline = Stroke::default().width;
        assert_eq!(paint(&engine, b_id), (Fill::None, Some((blue, hairline))));
        assert_eq!(paint(&engine, c_id), (Fill::Solid(green), None));
        assert_eq!(paint(&engine, d_id), (Fill::None, None));
        assert_eq!(paint(&engine, e_id), (Fill::Solid(red), Some((blue, 2.0))));
        assert!(engine.undo().is_ok());
        assert_eq!(engine.document(), &before);
        assert!(engine
            .run(&Command::SwapColors {
                shapes: vec![a_id, crate::ShapeId(9999)],
            })
            .is_err());
        assert_eq!(engine.document(), &before);
    }

    /// Swap Colors on many objects is one walk of the drawing: twenty
    /// thousand objects swap in one command (a search of the drawing per
    /// object made this take minutes).
    #[test]
    fn swap_colors_handles_many_objects() {
        use crate::document::ShapeKind;
        use crate::{Color, Fill};
        let mut doc = Document::new("t", Size::new(100.0, 100.0));
        let mut ids = doc.ids().clone();
        let shapes: Vec<Shape> = (0..20_000)
            .map(|_| {
                let mut s = Shape::new(
                    ids.shape(),
                    ShapeKind::Rect {
                        rect: crate::Rect::new(0.0, 0.0, 1.0, 1.0),
                        radius: 0.0,
                        corners: None,
                    },
                );
                s.fill = Fill::Solid(Color::WHITE);
                s.stroke = Some(Stroke::default());
                s
            })
            .collect();
        let all: Vec<_> = shapes.iter().map(|s| s.id).collect();
        doc.set_ids(ids);
        doc.pages[0].layers[0].shapes = shapes;
        let mut engine = crate::Engine::new(doc);
        engine.run(&Command::SwapColors { shapes: all }).unwrap();
        assert!(engine.document().pages[0].layers[0]
            .shapes
            .iter()
            .all(|s| s.fill == Fill::Solid(Color::BLACK)
                && s.stroke.as_ref().map(|st| st.color) == Some(Color::WHITE)));
    }

    /// A missing font replaced for good (#936): every span in that family,
    /// in groups and symbols too, takes the new family; one undo step
    /// brings the old one back; other spans are left alone.
    #[test]
    fn a_font_family_is_replaced_throughout_the_drawing() {
        use crate::document::{ShapeKind, TextSpan};
        use crate::geometry::Point;
        let text = |spans: Vec<TextSpan>| {
            Shape::new(
                crate::ShapeId(0),
                ShapeKind::Text {
                    spans,
                    origin: Point::new(1.0, 1.0),
                    frame: None,
                    align: Default::default(),
                    para: Default::default(),
                    on_path: None,
                },
            )
        };
        let mut doc = Document::new("t", Size::new(100.0, 100.0));
        let mut ids = doc.ids().clone();
        let mut a = text(vec![
            TextSpan::new("Old", "Gone Sans", 12.0),
            TextSpan::new("Kept", "Other", 12.0),
        ]);
        a.id = ids.shape();
        let mut inner = text(vec![TextSpan::new("In", "Gone Sans", 12.0)]);
        inner.id = ids.shape();
        let mut group = Shape::new(
            ids.shape(),
            ShapeKind::Group {
                children: vec![inner],
            },
        );
        group.fill = crate::Fill::None;
        let mut sym = text(vec![TextSpan::new("Sym", "Gone Sans", 12.0)]);
        sym.id = ids.shape();
        doc.set_ids(ids);
        doc.pages[0].layers[0].shapes = vec![a, group];
        doc.symbols.push(crate::document::Symbol {
            name: "s".into(),
            shape: sym,
        });
        let mut engine = crate::Engine::new(doc);
        engine
            .run(&Command::ReplaceFontFamily {
                from: "Gone Sans".into(),
                to: "Liberation Sans".into(),
            })
            .unwrap();
        let fams = engine.document().font_families_used();
        assert_eq!(
            fams,
            vec!["Liberation Sans".to_string(), "Other".to_string()]
        );
        assert!(engine.undo().is_ok());
        assert!(engine
            .document()
            .font_families_used()
            .contains(&"Gone Sans".to_string()));
        // Nothing to replace with: nothing changes.
        let mut d = engine.document().clone();
        assert_eq!(d.replace_font_family("Gone Sans", ""), 0);
        assert_eq!(d.replace_font_family("Gone Sans", "Other"), 3);
    }

    #[test]
    fn comments_get_free_ids_and_go_with_their_page() {
        use crate::document::{Comment, CommentMark};
        use crate::geometry::Point;
        let mut engine = crate::Engine::new(Document::new("t", Size::new(100.0, 100.0)));
        engine
            .run(&Command::AddPage {
                name: None,
                size: Size::new(100.0, 100.0),
                layer: None,
            })
            .unwrap();
        let (p1, p2) = (engine.document().pages[0].id, engine.document().pages[1].id);
        let note = |id: u32, page: PageId, text: &str| Comment {
            id,
            page,
            mark: CommentMark::Pin {
                at: Point::new(10.0, 10.0),
            },
            author: "Ana".into(),
            time: 1_700_000_000,
            text: text.into(),
            replies: Vec::new(),
            resolved: false,
        };
        engine
            .run(&Command::SetComments {
                comments: vec![note(4, p1, "a"), note(4, p2, "b"), note(0, p2, "c")],
            })
            .unwrap();
        let ids: Vec<u32> = engine.document().comments.iter().map(|c| c.id).collect();
        assert_eq!(ids, vec![4, 5, 6]);
        assert_eq!(engine.undo_label(), Some("Comments"));
        // Deleting a page takes its comments with it; undo brings them back.
        engine.run(&Command::DeletePage { page: p2 }).unwrap();
        assert_eq!(engine.document().comments.len(), 1);
        engine.undo().unwrap();
        assert_eq!(engine.document().comments.len(), 3);
        // A comment on a page that does not exist is not kept.
        engine
            .run(&Command::SetComments {
                comments: vec![note(1, PageId(9999), "x")],
            })
            .unwrap();
        assert!(engine.document().comments.is_empty());
    }

    /// A picture read back from a CMYK file takes its colour mode and
    /// its ink channels (#1834); undo puts them back; other objects are
    /// refused.
    #[test]
    fn a_picture_takes_its_ink_channels() {
        use crate::picture_inks::PictureInks;
        let mut doc = Document::default();
        let page = doc.pages[0].id;
        let layer = doc.page(page).expect("page").layers[0].id;
        let pic = doc.ids_mut().shape();
        let path = doc.ids_mut().shape();
        let mut eng = crate::Engine::new(doc);
        let bitmap = Shape::new(
            pic,
            ShapeKind::Bitmap {
                rect: crate::geometry::Rect::new(0.0, 0.0, 10.0, 10.0),
                width_px: 1,
                height_px: 1,
                png: crate::SharedBytes::from(b"pixels".to_vec()),
                fx: None,
            },
        );
        eng.run(&Command::AddShape {
            layer,
            shape: bitmap,
        })
        .expect("added");
        let curve = Shape::new(
            path,
            ShapeKind::Path {
                path: BezPath::new(),
                closed: false,
            },
        );
        eng.run(&Command::AddShape {
            layer,
            shape: curve,
        })
        .expect("added");
        let inks = PictureInks::cmyk(b"pixels", crate::SharedBytes::from(b"planes".to_vec()));
        eng.run(&Command::SetPictureInks {
            shape: pic,
            cmyk: true,
            inks: Some(Box::new(inks.clone())),
        })
        .expect("inks");
        let s = eng.document().find_shape(pic).expect("picture");
        assert!(s.cmyk_bitmap);
        assert_eq!(s.picture_inks.as_deref(), Some(&inks));
        eng.undo().expect("undo");
        let s = eng.document().find_shape(pic).expect("picture");
        assert!(!s.cmyk_bitmap && s.picture_inks.is_none());
        assert!(eng
            .run(&Command::SetPictureInks {
                shape: path,
                cmyk: true,
                inks: None,
            })
            .is_err());
    }

    /// A text with a mesh made over it keeps the mesh over it when its
    /// text changes: typed over with a wider letter (a T made a C), the
    /// part past the old mesh had no fill and the shadows showed through
    /// it (#2892, #2894). A mesh moved off its text's box stays put.
    #[test]
    fn a_texts_mesh_follows_the_text_when_it_is_typed_over() {
        use crate::geometry::Point;
        let text = |s: &str| ShapeKind::Text {
            spans: vec![crate::TextSpan::new(s, "Any", 72.0)],
            origin: Point::ZERO,
            frame: None,
            align: Default::default(),
            para: Default::default(),
            on_path: None,
        };
        let mesh_box = |m: &crate::Mesh| {
            m.nodes.iter().fold(
                crate::geometry::Rect::from_points(m.nodes[0].pos, m.nodes[0].pos),
                |r, n| r.union_pt(n.pos),
            )
        };
        for over in [true, false] {
            let mut doc = Document::new("t", Size::new(200.0, 100.0));
            let page = doc.pages[0].id;
            let layer = doc.page(page).expect("page").layers[0].id;
            let id = doc.ids_mut().shape();
            let mut shape = Shape::new(id, text("T"));
            let b = crate::geometry::Shape::bounding_box(&shape.local_path());
            let grid = if over {
                b
            } else {
                crate::geometry::Rect::new(b.x0, b.y0, b.x0 + b.width() / 2.0, b.y1)
            };
            shape.fill = Fill::Mesh(crate::Mesh::new(grid, 2, 2, Color::BLACK));
            let mut eng = crate::Engine::new(doc);
            eng.run(&Command::AddShape { layer, shape }).expect("added");
            eng.run(&Command::SetShapeKind {
                shape: id,
                kind: text("CC"),
            })
            .expect("typed");
            let s = eng.document().find_shape(id).expect("shape");
            let wide = crate::geometry::Shape::bounding_box(&s.local_path());
            assert!(wide.width() > b.width() * 1.5, "{wide:?} vs {b:?}");
            let Fill::Mesh(m) = &s.fill else {
                panic!("{:?}", s.fill)
            };
            let got = mesh_box(m);
            let want = if over { wide } else { grid };
            for (g, w) in [
                (got.x0, want.x0),
                (got.x1, want.x1),
                (got.y0, want.y0),
                (got.y1, want.y1),
            ] {
                assert!((g - w).abs() < 1e-9, "over {over}: {got:?} vs {want:?}");
            }
        }
    }

    /// #4045: a common shape keeps its settings with its outline, one
    /// undo step each time; any other outline, a B-spline or Convert To
    /// Curves makes it an ordinary curve; broken input is refused.
    #[test]
    fn a_common_shape_keeps_its_settings_until_the_outline_is_changed_otherwise() {
        use crate::document::CommonShapeParams;
        use crate::geometry::{Point, Rect};
        let mut doc = Document::default();
        let page = doc.pages[0].id;
        let layer = doc.page(page).expect("page").layers[0].id;
        let id = doc.ids_mut().shape();
        let square = |w: f64| {
            let mut p = BezPath::new();
            p.move_to(Point::new(0.0, 0.0));
            p.line_to(Point::new(w, 0.0));
            p.line_to(Point::new(w, 10.0));
            p.close_path();
            p
        };
        let shape = Shape::new(
            id,
            ShapeKind::Path {
                path: square(10.0),
                closed: true,
            },
        );
        let mut eng = crate::Engine::new(doc);
        eng.run(&Command::AddShape { layer, shape }).expect("added");
        let params = Box::new(CommonShapeParams {
            shape: "shape.trapezoid".into(),
            rect: Rect::new(0.0, 0.0, 20.0, 10.0),
            values: vec![0.3],
        });
        eng.run(&Command::SetCommonShape {
            shape: id,
            params: params.clone(),
            path: square(20.0),
        })
        .expect("set");
        assert_eq!(eng.undo_label(), Some("Edit Shape"));
        let s = eng.document().find_shape(id).expect("shape").clone();
        assert_eq!(s.common_shape.as_ref(), Some(&params));
        assert_eq!(
            s.kind,
            ShapeKind::Path {
                path: square(20.0),
                closed: true
            }
        );
        // Kept in the file.
        let back: Shape = serde_json::from_str(&serde_json::to_string(&s).expect("save"))
            .expect("open");
        assert_eq!(back.common_shape, s.common_shape);
        // Undone in one step.
        eng.undo().expect("undo");
        assert!(eng.document().find_shape(id).expect("shape").common_shape.is_none());
        eng.redo().expect("redo");
        // Another outline: an ordinary curve.
        eng.run(&Command::SetShapeKind {
            shape: id,
            kind: ShapeKind::Path {
                path: square(30.0),
                closed: true,
            },
        })
        .expect("kind");
        assert!(eng.document().find_shape(id).expect("shape").common_shape.is_none());
        eng.undo().expect("undo");
        let s = eng.document().find_shape(id).expect("shape").clone();
        assert!(s.converts_to_curves());
        let mut ids = || ShapeId(999);
        let curve = s.converted_to_curves(&[], &mut ids).expect("converted");
        assert!(curve.common_shape.is_none());
        assert_eq!(curve.kind, s.kind);
        // Broken input changes nothing.
        let mut bad = params.clone();
        bad.values = vec![f64::NAN];
        assert!(eng
            .run(&Command::SetCommonShape {
                shape: id,
                params: bad,
                path: square(5.0),
            })
            .is_err());
        assert_eq!(eng.document().find_shape(id).expect("shape").common_shape, Some(params));
    }

    #[test]
    fn a_spline_follows_its_control_points_until_the_outline_is_changed_otherwise() {
        use crate::geometry::Point;
        let mut doc = Document::default();
        let page = doc.pages[0].id;
        let layer = doc.page(page).expect("page").layers[0].id;
        let id = doc.ids_mut().shape();
        let shape = Shape::new(
            id,
            ShapeKind::Path {
                path: BezPath::new(),
                closed: false,
            },
        );
        let mut eng = crate::Engine::new(doc);
        eng.run(&Command::AddShape { layer, shape }).expect("added");
        let pts = vec![
            Point::new(0.0, 0.0),
            Point::new(10.0, 20.0),
            Point::new(30.0, 20.0),
            Point::new(40.0, 0.0),
        ];
        eng.run(&Command::SetSpline {
            shape: id,
            points: pts.clone(),
            fixed: None,
        })
        .expect("spline");
        let s = eng.document().find_shape(id).expect("shape");
        assert_eq!(s.spline.as_deref(), Some(pts.as_slice()));
        assert_eq!(
            s.kind,
            ShapeKind::Path {
                path: crate::geometry::bspline_path(&pts, false),
                closed: false,
            }
        );
        // The native format keeps the control points.
        let json = serde_json::to_string(eng.document()).expect("json");
        let back: Document = serde_json::from_str(&json).expect("parsed");
        assert_eq!(back.find_shape(id).expect("shape").spline, s.spline);
        // A point made fixed: the curve goes through it; a move of the
        // points keeps it fixed, a new number of points with no flags
        // given floats them all; the native format keeps the flags (#1758).
        eng.run(&Command::SetSpline {
            shape: id,
            points: pts.clone(),
            fixed: Some(vec![false, true]),
        })
        .expect("fixed");
        let s = eng.document().find_shape(id).expect("shape");
        assert_eq!(s.spline_fixed, vec![false, true, false, false]);
        assert_eq!(
            s.kind,
            ShapeKind::Path {
                path: crate::geometry::bspline_path_fixed(&pts, &[false, true], false),
                closed: false,
            }
        );
        let json = serde_json::to_string(eng.document()).expect("json");
        let back: Document = serde_json::from_str(&json).expect("parsed");
        assert_eq!(
            back.find_shape(id).expect("shape").spline_fixed,
            s.spline_fixed
        );
        let mut moved = pts.clone();
        moved[2].x += 5.0;
        eng.run(&Command::SetSpline {
            shape: id,
            points: moved.clone(),
            fixed: None,
        })
        .expect("moved");
        let s = eng.document().find_shape(id).expect("shape");
        assert_eq!(s.spline_fixed, vec![false, true, false, false]);
        eng.run(&Command::SetSpline {
            shape: id,
            points: moved[..3].to_vec(),
            fixed: None,
        })
        .expect("fewer");
        assert!(eng
            .document()
            .find_shape(id)
            .expect("shape")
            .spline_fixed
            .is_empty());
        eng.run(&Command::SetSpline {
            shape: id,
            points: pts.clone(),
            fixed: Some(Vec::new()),
        })
        .expect("back");
        // Fewer than two points, or a point that is not finite: refused.
        assert!(eng
            .run(&Command::SetSpline {
                shape: id,
                points: vec![Point::new(0.0, 0.0)],
                fixed: None,
            })
            .is_err());
        assert!(eng
            .run(&Command::SetSpline {
                shape: id,
                points: vec![Point::new(0.0, 0.0), Point::new(f64::NAN, 0.0)],
                fixed: None,
            })
            .is_err());
        // Any other outline makes it an ordinary curve.
        let mut line = BezPath::new();
        line.move_to((0.0, 0.0));
        line.line_to((40.0, 0.0));
        eng.run(&Command::SetShapeKind {
            shape: id,
            kind: ShapeKind::Path {
                path: line,
                closed: false,
            },
        })
        .expect("kind");
        assert_eq!(eng.document().find_shape(id).expect("shape").spline, None);
        eng.undo().expect("undo");
        assert!(eng
            .document()
            .find_shape(id)
            .expect("shape")
            .spline
            .is_some());
        // So does Convert To Curves, keeping the outline.
        let s = eng.document().find_shape(id).expect("shape").clone();
        assert!(s.converts_to_curves());
        let mut next = || ShapeId(0);
        assert_eq!(s.curves_kind(&[], &mut next), Some(s.kind.clone()));
    }

    #[test]
    fn chosen_node_types_are_kept_until_the_node_count_changes() {
        use crate::nodes::NodeType;
        let mut doc = Document::default();
        let page = doc.pages[0].id;
        let layer = doc.page(page).expect("page").layers[0].id;
        let mut path = BezPath::new();
        path.move_to((0.0, 0.0));
        path.curve_to((5.0, 0.0), (10.0, 0.0), (15.0, 0.0));
        path.curve_to((20.0, 0.0), (25.0, 5.0), (30.0, 10.0));
        let id = doc.ids_mut().shape();
        let shape = Shape::new(
            id,
            ShapeKind::Path {
                path: path.clone(),
                closed: false,
            },
        );
        let mut eng = crate::Engine::new(doc);
        eng.run(&Command::AddShape { layer, shape }).expect("added");
        // The middle node has aligned handles of equal length: it reads
        // symmetrical, yet it is kept cusp once chosen so.
        let mid = crate::nodes::nodes(&path)[1].index;
        assert_eq!(crate::nodes::node_type(&path, mid), NodeType::Symmetrical);
        let mut types = std::collections::BTreeMap::new();
        types.insert(mid, NodeType::Cusp);
        eng.run(&Command::SetNodeTypes { shape: id, types })
            .expect("types");
        let s = eng.document().find_shape(id).expect("shape");
        assert_eq!(
            crate::nodes::node_type_with(&path, mid, &s.node_types),
            NodeType::Cusp
        );
        // Saved and read back.
        let json = serde_json::to_string(eng.document()).expect("saved");
        let back: Document = serde_json::from_str(&json).expect("read");
        assert_eq!(back.find_shape(id).expect("shape").node_types.len(), 1);
        // A node moved: the curve keeps its node count, and the type.
        let moved = crate::nodes::move_node(&path, mid, crate::geometry::Vec2::new(0.0, 2.0));
        eng.run(&Command::SetShapeKind {
            shape: id,
            kind: ShapeKind::Path {
                path: moved.clone(),
                closed: false,
            },
        })
        .expect("moved");
        assert_eq!(
            eng.document()
                .find_shape(id)
                .expect("shape")
                .node_types
                .len(),
            1
        );
        // A node more: the types no longer match their nodes and go.
        let added = crate::nodes::add_node(&moved, mid, 0.5);
        eng.run(&Command::SetShapeKind {
            shape: id,
            kind: ShapeKind::Path {
                path: added,
                closed: false,
            },
        })
        .expect("added node");
        assert!(eng
            .document()
            .find_shape(id)
            .expect("shape")
            .node_types
            .is_empty());
    }

    #[test]
    fn selection_groups_are_kept_saved_and_undone() {
        let mut eng = crate::Engine::new(Document::default());
        let a = crate::id::ShapeId(7);
        eng.run(&Command::SetSelectionGroup {
            number: 3,
            shapes: vec![a],
        })
        .expect("group 3");
        assert_eq!(eng.document().selection_groups.get(&3), Some(&vec![a]));
        // Saved with the drawing and read back.
        let json = serde_json::to_string(eng.document()).expect("saved");
        let back: Document = serde_json::from_str(&json).expect("read");
        assert_eq!(back.selection_groups.get(&3), Some(&vec![a]));
        // Undone like any change; no shapes removes a group; 10 is refused.
        eng.undo().expect("undo");
        assert!(eng.document().selection_groups.is_empty());
        eng.redo().expect("redo");
        eng.run(&Command::SetSelectionGroup {
            number: 3,
            shapes: Vec::new(),
        })
        .expect("cleared");
        assert!(eng.document().selection_groups.is_empty());
        assert!(eng
            .run(&Command::SetSelectionGroup {
                number: 10,
                shapes: vec![a],
            })
            .is_err());
    }

    use super::*;

    #[test]
    fn effects_switched_off_keep_their_place_in_the_stack() {
        use crate::live::Effect;
        let a = Effect::Perspective {
            corners: [crate::geometry::Point::ZERO; 4],
        };
        let b = Effect::BlockShadow {
            offset: crate::geometry::Vec2::new(1.0, 1.0),
            color: Color::BLACK,
            gap: 0.0,
            expand: 0.0,
        };
        let c = Effect::BlockShadow {
            offset: crate::geometry::Vec2::new(2.0, 2.0),
            color: Color::BLACK,
            gap: 0.0,
            expand: 0.0,
        };
        let stack = vec![(a.clone(), true), (b.clone(), false), (c.clone(), true)];
        let (effects, parked) = Shape::split_stack(stack.clone());
        assert_eq!(effects, vec![a.clone(), c.clone()]);
        assert_eq!(parked.len(), 1);
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let mut s = Shape::new(
            doc.ids_mut().shape(),
            ShapeKind::Rect {
                rect: crate::geometry::Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            },
        );
        let id = s.id;
        s.effects = vec![a.clone()];
        doc.layer_mut(layer).unwrap().shapes.push(s);
        Command::SetEffectStack {
            shape: id,
            effects,
            parked,
        }
        .apply(&mut doc)
        .unwrap();
        let s = doc.find_shape(id).unwrap();
        assert_eq!(s.effect_stack(), stack);
        assert_eq!(s.effects.len(), 2, "only the effects that are on are drawn");
        // A parked index past the end still comes back, at the end.
        let mut odd = s.clone();
        odd.parked_effects[0].index = 99;
        assert_eq!(odd.effect_stack().len(), 3);
        assert_eq!(odd.effect_stack()[2], (b, false));
    }

    #[test]
    fn only_clip_frames_take_an_opacity_mask() {
        use crate::document::OpacityMask;
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let r = Shape::new(
            doc.ids_mut().shape(),
            ShapeKind::Rect {
                rect: crate::geometry::Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            },
        );
        let rid = r.id;
        let clip = Shape::new(
            doc.ids_mut().shape(),
            ShapeKind::ClipFrame {
                frame: Box::new(r.clone()),
                contents: Vec::new(),
            },
        );
        let cid = clip.id;
        doc.layer_mut(layer).unwrap().shapes.extend([r, clip]);
        let mask = Some(OpacityMask { invert: true });
        assert!(Command::SetOpacityMask { shape: rid, mask }
            .apply(&mut doc)
            .is_err());
        Command::SetOpacityMask { shape: cid, mask }
            .apply(&mut doc)
            .unwrap();
        assert_eq!(doc.find_shape(cid).unwrap().opacity_mask, mask);
        let back = Document::from_json(&doc.to_json().unwrap()).unwrap();
        assert_eq!(back.find_shape(cid).unwrap().opacity_mask, mask);
        Command::SetOpacityMask {
            shape: cid,
            mask: None,
        }
        .apply(&mut doc)
        .unwrap();
        assert!(doc.find_shape(cid).unwrap().opacity_mask.is_none());
    }
    #[test]
    fn only_groups_take_a_look() {
        use crate::document::GroupLook;
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let r = Shape::new(
            doc.ids_mut().shape(),
            ShapeKind::Rect {
                rect: crate::geometry::Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            },
        );
        let rid = r.id;
        let group = Shape::new(
            doc.ids_mut().shape(),
            ShapeKind::Group {
                children: vec![r.clone()],
            },
        );
        let gid = group.id;
        doc.layer_mut(layer).unwrap().shapes.push(group);
        let look = Some(GroupLook {
            as_one: false,
            knockout: true,
        });
        assert!(Command::SetGroupLook { shape: rid, look }
            .apply(&mut doc)
            .is_err());
        Command::SetGroupLook { shape: gid, look }
            .apply(&mut doc)
            .unwrap();
        assert_eq!(doc.find_shape(gid).unwrap().group_look, look);
        let back = Document::from_json(&doc.to_json().unwrap()).unwrap();
        assert_eq!(back.find_shape(gid).unwrap().group_look, look);
        // Nothing set is no look.
        Command::SetGroupLook {
            shape: gid,
            look: Some(GroupLook::default()),
        }
        .apply(&mut doc)
        .unwrap();
        assert!(doc.find_shape(gid).unwrap().group_look.is_none());
    }
    use crate::geometry::Rect;

    /// #1491: nodes moved so the object loses its left half: its gradient
    /// fill and transparency stay where they were on the page (cut), not
    /// squeezed into the new box; undo puts the outline back.
    #[test]
    fn a_new_outline_keeps_gradients_in_place() {
        use crate::geometry::Point;
        use crate::style::{Fountain, FountainKind};
        let mut eng = crate::Engine::new(Document::new("t", Size::new(200.0, 200.0)));
        let layer = eng.document().pages[0].layers[0].id;
        let id = eng.new_shape_id();
        let mut s = Shape::new(
            id,
            ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 100.0, 50.0),
                radius: 0.0,
                corners: None,
            },
        );
        let ramp = Fill::Fountain(Fountain::two(
            FountainKind::Linear,
            Color::BLACK,
            Color::WHITE,
            0.0,
        ));
        s.fill = ramp.clone();
        s.effects.push(crate::live::Effect::Transparency {
            mask: ramp,
            merge: Default::default(),
            target: 2,
        });
        eng.run(&Command::AddShape { layer, shape: s }).unwrap();
        let mut path = BezPath::new();
        path.move_to((50.0, 0.0));
        path.line_to((100.0, 0.0));
        path.line_to((100.0, 50.0));
        path.line_to((50.0, 50.0));
        path.close_path();
        eng.run(&Command::SetShapeKind {
            shape: id,
            kind: ShapeKind::Path { path, closed: true },
        })
        .unwrap();
        let s = eng.document().find_shape(id).unwrap().clone();
        let b = crate::geometry::Shape::bounding_box(&s.page_path());
        assert!((b.x0 - 50.0).abs() < 1e-9);
        // Three quarters of the way along the ramp at x = 75, as before.
        let at = |f: &Fill| match f {
            Fill::Fountain(f) => f.param_at(b, Point::new(75.0, 25.0)).unwrap(),
            other => panic!("{other:?}"),
        };
        assert!((at(&s.fill) - 0.75).abs() < 1e-9, "{}", at(&s.fill));
        let Some(crate::live::Effect::Transparency { mask, .. }) = s.effects.first() else {
            panic!("a transparency");
        };
        assert!((at(mask) - 0.75).abs() < 1e-9, "{}", at(mask));
        eng.undo().unwrap();
        let s = eng.document().find_shape(id).unwrap();
        assert!(matches!(s.kind, ShapeKind::Rect { .. }));
        assert!(matches!(&s.fill, Fill::Fountain(f) if f.handles.is_none()));
    }

    /// #1491: a picture cropped with the Shape tool is a clip frame whose
    /// frame gets the moved nodes. The clip frame's gradient transparency
    /// lies on the frame's box, so it stays where it was on the page when
    /// the frame takes a new outline, as it does for any other object.
    #[test]
    fn a_new_frame_outline_keeps_the_clip_frames_gradient_in_place() {
        use crate::geometry::Point;
        use crate::style::{Fountain, FountainKind};
        let mut eng = crate::Engine::new(Document::new("t", Size::new(200.0, 200.0)));
        let layer = eng.document().pages[0].layers[0].id;
        let square = |x0: f64| {
            let mut p = BezPath::new();
            p.move_to((x0, 0.0));
            p.line_to((100.0, 0.0));
            p.line_to((100.0, 50.0));
            p.line_to((x0, 50.0));
            p.close_path();
            ShapeKind::Path {
                path: p,
                closed: true,
            }
        };
        let frame_id = eng.new_shape_id();
        let mut frame = Shape::new(frame_id, square(0.0));
        frame.fill = Fill::None;
        let inner = Shape::new(eng.new_shape_id(), square(0.0));
        let id = eng.new_shape_id();
        let mut clip = Shape::new(
            id,
            ShapeKind::ClipFrame {
                frame: Box::new(frame),
                contents: vec![inner],
            },
        );
        clip.effects.push(crate::live::Effect::Transparency {
            mask: Fill::Fountain(Fountain::two(
                FountainKind::Linear,
                Color::BLACK,
                Color::WHITE,
                0.0,
            )),
            merge: Default::default(),
            target: 2,
        });
        eng.run(&Command::AddShape { layer, shape: clip }).unwrap();
        eng.run(&Command::SetShapeKind {
            shape: frame_id,
            kind: square(50.0),
        })
        .unwrap();
        let s = eng.document().find_shape(id).unwrap().clone();
        let b = crate::geometry::Shape::bounding_box(&s.page_path());
        assert!((b.x0 - 50.0).abs() < 1e-9, "{b:?}");
        let Some(crate::live::Effect::Transparency {
            mask: Fill::Fountain(f),
            ..
        }) = s.effects.first()
        else {
            panic!("a gradient transparency");
        };
        // Three quarters of the way along the ramp at x = 75, as before.
        let t = f.param_at(b, Point::new(75.0, 25.0)).unwrap();
        assert!((t - 0.75).abs() < 1e-9, "{t}");
        eng.undo().unwrap();
        let s = eng.document().find_shape(id).unwrap();
        assert!(matches!(
            s.effects.first(),
            Some(crate::live::Effect::Transparency { mask: Fill::Fountain(f), .. })
                if f.handles.is_none()
        ));
    }

    fn rect(doc: &mut Document, x: f64) -> Shape {
        let id = doc.ids_mut().shape();
        Shape::new(
            id,
            ShapeKind::Rect {
                rect: Rect::new(x, 0.0, x + 10.0, 10.0),
                radius: 0.0,
                corners: None,
            },
        )
    }

    /// Group and Combine of objects named in any order (they now come off
    /// their layer in one walk): the members keep their drawing order, the other objects
    /// stay where they were, and lookups stay right after objects move.
    #[test]
    fn group_and_combine_of_shuffled_objects_keep_order_and_the_rest() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let mut ids = Vec::new();
        for k in 0..60 {
            let s = rect(&mut doc, k as f64 * 20.0);
            ids.push(s.id);
            Command::AddShape { layer, shape: s }
                .apply(&mut doc)
                .unwrap();
        }
        // Every third object, named back to front and one named twice.
        let mut pick: Vec<ShapeId> = ids.iter().copied().step_by(3).collect();
        pick.reverse();
        pick.push(pick[0]);
        Command::Group {
            shapes: pick.clone(),
        }
        .apply(&mut doc)
        .unwrap();
        let g = doc.top_level_of(ids[0]).unwrap();
        let ShapeKind::Group { children } = &doc.find_shape(g).unwrap().kind else {
            panic!("not a group");
        };
        let got: Vec<ShapeId> = children.iter().map(|c| c.id).collect();
        let want: Vec<ShapeId> = ids.iter().copied().step_by(3).collect();
        assert_eq!(got, want);
        let shapes = &doc.pages[0].layers[0].shapes;
        assert_eq!(shapes.len(), 60 - 20 + 1);
        assert_eq!(shapes[0].id, g);
        let rest: Vec<ShapeId> = shapes[1..].iter().map(|s| s.id).collect();
        let want_rest: Vec<ShapeId> = ids
            .iter()
            .enumerate()
            .filter(|(k, _)| k % 3 != 0)
            .map(|(_, id)| *id)
            .collect();
        assert_eq!(rest, want_rest);
        // Lookups of nested and moved objects after the change.
        assert_eq!(doc.ancestors(ids[3]), vec![g]);
        assert!(doc.ancestors(ids[1]).is_empty());
        for id in &ids {
            assert!(doc.find_shape(*id).is_some(), "{id:?} lost");
        }
        // An object put in front moves every other one: still found.
        let front = rect(&mut doc, -50.0);
        let fid = front.id;
        doc.pages[0].layers[0].shapes.insert(0, front);
        assert_eq!(doc.locate(ids[59]).unwrap().1, 41);
        assert_eq!(doc.locate(fid).unwrap().1, 0);
        // Combine of the loose ones, named back to front.
        let mut loose = want_rest.clone();
        loose.reverse();
        Command::Combine {
            shapes: loose,
            style: None,
        }
        .apply(&mut doc)
        .unwrap();
        let shapes = &doc.pages[0].layers[0].shapes;
        assert_eq!(shapes.len(), 3, "front, group and the combined curve");
        assert_eq!(shapes[0].id, fid);
        assert_eq!(shapes[1].id, g);
    }

    /// #6237: objects picked inside a group (in the Objects panel) are
    /// grouped there: a new group in their group, at the place of the
    /// lowest of them, the others staying where they were.
    #[test]
    fn objects_inside_a_group_are_grouped_inside_it() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let mut ids = Vec::new();
        for k in 0..6 {
            let s = rect(&mut doc, k as f64 * 20.0);
            ids.push(s.id);
            Command::AddShape { layer, shape: s }.apply(&mut doc).unwrap();
        }
        Command::Group { shapes: ids[..5].to_vec() }.apply(&mut doc).unwrap();
        let outer = doc.pages[0].layers[0].shapes[0].id;
        Command::Group { shapes: vec![ids[3], ids[1], ids[2]] }
            .apply(&mut doc)
            .unwrap();
        let ShapeKind::Group { children } = &doc.find_shape(outer).unwrap().kind else {
            panic!("the outer group");
        };
        assert_eq!(children.len(), 3);
        assert_eq!(children[0].id, ids[0]);
        assert_eq!(children[2].id, ids[4]);
        let ShapeKind::Group { children: inner } = &children[1].kind else {
            panic!("the new group in the outer one");
        };
        let inner: Vec<ShapeId> = inner.iter().map(|c| c.id).collect();
        assert_eq!(inner, vec![ids[1], ids[2], ids[3]]);
        // The layer keeps the outer group and the loose object.
        assert_eq!(doc.pages[0].layers[0].shapes.len(), 2);
        // An object of the group with one on the layer is not grouped.
        assert!(Command::Group { shapes: vec![ids[0], ids[5]] }.apply(&mut doc).is_err());
    }

    /// Keeping only the objects still there checks nested ones and drops
    /// missing ones, with a long list (one walk) as with a short one.
    #[test]
    fn retain_existing_keeps_nested_drops_gone_in_order() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let mut ids = Vec::new();
        for k in 0..40 {
            let s = rect(&mut doc, k as f64 * 20.0);
            ids.push(s.id);
            Command::AddShape { layer, shape: s }
                .apply(&mut doc)
                .unwrap();
        }
        Command::Group {
            shapes: ids[..5].to_vec(),
        }
        .apply(&mut doc)
        .unwrap();
        let gone: Vec<ShapeId> = (0..30).map(|_| doc.ids_mut().shape()).collect();
        let mut long: Vec<ShapeId> = Vec::new();
        for (k, id) in ids.iter().enumerate() {
            long.push(*id);
            if k < gone.len() {
                long.push(gone[k]);
            }
        }
        doc.retain_existing(&mut long);
        assert_eq!(long, ids);
        let mut short = vec![gone[0], ids[2], gone[1], ids[30]];
        doc.retain_existing(&mut short);
        assert_eq!(short, vec![ids[2], ids[30]]);
    }

    /// #5007: a long list of objects nested in groups (turned and moved)
    /// is found in one walk, the same as one by one, in its order with
    /// repeated and missing ones, also after a reorder and a delete.
    #[test]
    fn many_nested_objects_are_found_as_one_by_one() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let mut ids = Vec::new();
        for k in 0..500 {
            let s = rect(&mut doc, (k % 50) as f64 * 20.0);
            ids.push(s.id);
            Command::AddShape { layer, shape: s }.apply(&mut doc).unwrap();
        }
        let turn = Affine::rotate(0.3).then_translate(kurbo::Vec2::new(5.0, -7.0));
        let mut groups = Vec::new();
        for chunk in ids[..400].chunks(10) {
            Command::Group { shapes: chunk.to_vec() }.apply(&mut doc).unwrap();
            let g = doc.ancestors(chunk[0])[0];
            Command::TransformShapes { shapes: vec![g], transform: turn }
                .apply(&mut doc)
                .unwrap();
            groups.push(g);
        }
        for pair in groups.chunks(2) {
            Command::Group { shapes: pair.to_vec() }.apply(&mut doc).unwrap();
        }
        let check = |doc: &Document, wanted: &[ShapeId]| {
            let one: Vec<Option<Shape>> = wanted.iter().map(|id| doc.shape_on_page(*id)).collect();
            let all = doc.shapes_on_page(wanted);
            assert_eq!(all.len(), wanted.len());
            for (a, b) in all.iter().zip(&one) {
                assert_eq!(a.as_ref().map(|s| (s.id, s.transform)), b.as_ref().map(|s| (s.id, s.transform)));
            }
            all
        };
        let gone = doc.ids_mut().shape();
        let mut wanted: Vec<ShapeId> = ids.iter().rev().copied().collect();
        wanted.insert(3, gone);
        wanted.push(ids[7]);
        wanted.push(groups[1]);
        let all = check(&doc, &wanted);
        assert!(all[3].is_none(), "missing");
        assert_eq!(all[wanted.len() - 2].as_ref().map(|s| s.id), Some(ids[7]), "repeated");
        assert!(all.iter().filter(|s| s.is_some()).count() == wanted.len() - 1);
        let top = doc.ancestors(ids[0])[0];
        Command::Reorder { shape: top, layer, index: 0 }.apply(&mut doc).unwrap();
        Command::DeleteShapes { shapes: vec![ids[11], ids[450]] }.apply(&mut doc).unwrap();
        let all = check(&doc, &wanted);
        assert_eq!(all.iter().filter(|s| s.is_none()).count(), 3);
    }

    /// Objects inside a group take page-space transforms, fills and
    /// outlines, and can be deleted; a group left empty goes too.
    #[test]
    fn fills_and_outlines_given_to_a_group_reach_its_objects() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let a = rect(&mut doc, 0.0);
        let b = rect(&mut doc, 20.0);
        let (ia, ib) = (a.id, b.id);
        for shape in [a, b] {
            Command::AddShape { layer, shape }.apply(&mut doc).unwrap();
        }
        Command::Group { shapes: vec![ia] }.apply(&mut doc).unwrap();
        let inner = doc.top_level_of(ia).unwrap();
        Command::Group {
            shapes: vec![inner, ib],
        }
        .apply(&mut doc)
        .unwrap();
        let outer = doc.top_level_of(ib).unwrap();
        let red = Fill::Solid(Color::rgb8(255, 0, 0));
        Command::SetFill {
            shapes: vec![outer],
            fill: red.clone(),
        }
        .apply(&mut doc)
        .unwrap();
        Command::SetStroke {
            shapes: vec![outer],
            stroke: None,
        }
        .apply(&mut doc)
        .unwrap();
        for id in [ia, ib] {
            let s = doc.find_shape(id).unwrap();
            assert_eq!(s.fill, red);
            assert!(s.stroke.is_none());
        }
    }

    /// #4131: a fill given to a whole text reaches every character, also
    /// the ones that had a colour of their own.
    #[test]
    fn a_fill_given_to_a_text_colours_every_character() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let id = doc.ids_mut().shape();
        use crate::document::TextSpan;
        use crate::geometry::Point;
        let mut black = TextSpan::new("6\n13", "Arial", 24.0);
        black.fill = Some(Fill::Solid(Color::BLACK));
        let shape = Shape::new(
            id,
            ShapeKind::Text {
                spans: vec![black, TextSpan::new("20", "Arial", 24.0)],
                origin: Point::new(1.0, 1.0),
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            },
        );
        Command::AddShape { layer, shape }.apply(&mut doc).unwrap();
        let red = Fill::Solid(Color::rgb8(255, 0, 0));
        Command::SetFill {
            shapes: vec![id],
            fill: red.clone(),
        }
        .apply(&mut doc)
        .unwrap();
        let s = doc.find_shape(id).unwrap();
        assert_eq!(s.fill, red);
        let ShapeKind::Text { spans, .. } = &s.kind else {
            panic!("text")
        };
        assert!(spans.iter().all(|sp| sp.fill.is_none()), "{spans:?}");
    }

    /// #5463: an outline given to a whole text reaches the characters
    /// that had an outline of their own.
    #[test]
    fn an_outline_given_to_a_text_reaches_every_character() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let id = doc.ids_mut().shape();
        use crate::document::TextSpan;
        use crate::geometry::Point;
        let grey = Stroke {
            color: Color::rgb8(128, 128, 128),
            width: 0.5,
            ..Stroke::default()
        };
        let mut outlined = TextSpan::new("Grey", "Arial", 24.0);
        outlined.outline = Some(grey.clone());
        let shape = Shape::new(
            id,
            ShapeKind::Text {
                spans: vec![outlined],
                origin: Point::new(1.0, 1.0),
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            },
        );
        Command::AddShape { layer, shape }.apply(&mut doc).unwrap();
        let span_outline = |doc: &Document| {
            let ShapeKind::Text { spans, .. } = &doc.find_shape(id).unwrap().kind else {
                panic!("text")
            };
            spans[0].outline.clone()
        };
        // A colour only: the characters turn black and keep their width.
        let black = Stroke {
            color: Color::BLACK,
            ..Stroke::default()
        };
        Command::PatchStroke {
            shapes: vec![id],
            stroke: black.clone(),
            fields: vec![crate::patch::StrokeField::Paint],
        }
        .apply(&mut doc)
        .unwrap();
        let o = span_outline(&doc).expect("own outline kept");
        assert_eq!(o.color, Color::BLACK);
        assert_eq!(o.width, 0.5);
        // A whole outline (or none) replaces the characters' own.
        Command::SetStroke {
            shapes: vec![id],
            stroke: None,
        }
        .apply(&mut doc)
        .unwrap();
        assert!(span_outline(&doc).is_none());
        assert!(doc.find_shape(id).unwrap().stroke.is_none());
    }

    #[test]
    fn objects_inside_groups_can_be_changed_and_deleted() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let a = rect(&mut doc, 0.0);
        let b = rect(&mut doc, 20.0);
        let (ia, ib) = (a.id, b.id);
        for shape in [a, b] {
            Command::AddShape { layer, shape }.apply(&mut doc).unwrap();
        }
        Command::Group {
            shapes: vec![ia, ib],
        }
        .apply(&mut doc)
        .unwrap();
        let gid = doc.layer(layer).unwrap().shapes[0].id;
        // The group is turned and scaled, so the child's space is not the
        // page's.
        let g = Affine::translate((100.0, 50.0)) * Affine::rotate(0.5) * Affine::scale(2.0);
        Command::TransformShapes {
            shapes: vec![gid],
            transform: g,
        }
        .apply(&mut doc)
        .unwrap();
        assert!(doc.is_nested(ia) && !doc.is_nested(gid));
        assert_eq!(doc.top_level_of(ib), Some(gid));
        assert_eq!(doc.ancestors(ib), vec![gid]);
        assert!(doc.ancestors(gid).is_empty());
        let before = doc.shape_on_page(ia).unwrap().bounds();
        // A page-space move moves the child by exactly that on the page.
        Command::TransformShapes {
            shapes: vec![ia],
            transform: Affine::translate((7.0, -3.0)),
        }
        .apply(&mut doc)
        .unwrap();
        let after = doc.shape_on_page(ia).unwrap().bounds();
        assert!((after.x0 - before.x0 - 7.0).abs() < 1e-9);
        assert!((after.y0 - before.y0 + 3.0).abs() < 1e-9);
        assert!((after.width() - before.width()).abs() < 1e-9);
        // The other child stays where it was.
        let b_page = doc.shape_on_page(ib).unwrap().bounds();
        let expected = {
            use crate::geometry::Shape as _;
            (g * Rect::new(20.0, 0.0, 30.0, 10.0).to_path(0.01)).bounding_box()
        };
        assert!((b_page.x0 - expected.x0).abs() < 1e-6);
        // Fills and outlines reach the child.
        let red = Fill::Solid(Color::rgb8(255, 0, 0));
        Command::SetFill {
            shapes: vec![ia],
            fill: red.clone(),
        }
        .apply(&mut doc)
        .unwrap();
        assert_eq!(doc.find_shape(ia).unwrap().fill, red);
        Command::SetStroke {
            shapes: vec![ib],
            stroke: None,
        }
        .apply(&mut doc)
        .unwrap();
        assert!(doc.find_shape(ib).unwrap().stroke.is_none());
        // Deleting one child keeps the group; deleting the last one takes
        // the group away.
        Command::DeleteShapes { shapes: vec![ia] }
            .apply(&mut doc)
            .unwrap();
        assert!(doc.find_shape(ia).is_none());
        assert_eq!(doc.top_level_of(ib), Some(gid));
        Command::DeleteShapes { shapes: vec![ib] }
            .apply(&mut doc)
            .unwrap();
        assert!(doc.layer(layer).unwrap().shapes.is_empty());
        // Unknown objects are refused.
        assert!(Command::DeleteShapes { shapes: vec![ia] }
            .apply(&mut doc)
            .is_err());
    }

    /// A group's perspective stays on each object when it is ungrouped,
    /// drawn where it was in the group (#674): before the object's own
    /// effects (a contour rings the warped object, a distortion bends it),
    /// and folded into a perspective the object had, so it keeps one.
    #[test]
    fn ungrouping_keeps_the_perspective_on_each_object() {
        use crate::geometry::{Point, Shape as _};
        use crate::live::Effect;
        let contour = Effect::Contour {
            steps: 2,
            offset: 1.5,
            outside: true,
            to_center: false,
            both: false,
            fill_to: Color::WHITE,
            outline_to: None,
            fill_end_to: None,
            color_blend: 0,
            corners: None,
            accel_objects: 0.0,
            accel_colors: 0.0,
        };
        let distort = Effect::Distort(crate::effects::Distort::PushPull {
            amount: 30.0,
            center: None,
        });
        let own = Effect::Perspective {
            corners: [
                Point::new(1.0, 0.0),
                Point::new(10.0, 2.0),
                Point::new(9.0, 10.0),
                Point::new(0.0, 8.0),
            ],
        };
        for effects in [vec![], vec![contour], vec![distort], vec![own]] {
            let mut doc = Document::default();
            let layer = doc.pages[0].layers[0].id;
            let mut a = rect(&mut doc, 0.0);
            a.effects = effects.clone();
            let mut b = rect(&mut doc, 20.0);
            b.transform = Affine::translate((3.0, 4.0)) * Affine::scale_non_uniform(1.5, 0.5);
            let (ia, ib) = (a.id, b.id);
            for s in [a, b] {
                Command::AddShape { layer, shape: s }
                    .apply(&mut doc)
                    .unwrap();
            }
            Command::Group {
                shapes: vec![ia, ib],
            }
            .apply(&mut doc)
            .unwrap();
            let gid = doc.layer(layer).unwrap().shapes[0].id;
            Command::TransformShapes {
                shapes: vec![gid],
                transform: Affine::translate((5.0, 7.0)) * Affine::rotate(0.3),
            }
            .apply(&mut doc)
            .unwrap();
            let bb = doc.find_shape(gid).unwrap().local_path().bounding_box();
            Command::SetEffects {
                shape: gid,
                effects: vec![Effect::Perspective {
                    corners: [
                        Point::new(bb.x0 + 4.0, bb.y0),
                        Point::new(bb.x1 - 2.0, bb.y0 + 1.0),
                        Point::new(bb.x1, bb.y1),
                        Point::new(bb.x0, bb.y1 - 3.0),
                    ],
                }],
            }
            .apply(&mut doc)
            .unwrap();
            // Where each object is drawn in the group, its effects too.
            let main = crate::live::evaluate(doc.find_shape(gid).unwrap()).main;
            let ShapeKind::Group { children } = &main.kind else {
                panic!("a group: {:?}", main.kind);
            };
            let drawn: Vec<_> = children
                .iter()
                .map(|c| {
                    let mut c = c.clone();
                    c.transform_by(main.transform);
                    c.visual_bounds()
                })
                .collect();
            Command::Ungroup { group: gid }.apply(&mut doc).unwrap();
            for (id, want) in [ia, ib].into_iter().zip(drawn) {
                let s = doc.find_shape(id).unwrap();
                let perspectives = s
                    .effects
                    .iter()
                    .filter(|e| matches!(e, Effect::Perspective { .. }))
                    .count();
                assert_eq!(perspectives, 1, "{:?}", s.effects);
                assert!(
                    matches!(s.effects[0], Effect::Perspective { .. }),
                    "{:?}",
                    s.effects
                );
                // The member's own effects stay after it, an own
                // perspective folded in.
                let own_effects = if id == ia { effects.len() } else { 0 };
                let folded =
                    id == ia && matches!(effects.first(), Some(Effect::Perspective { .. }));
                assert_eq!(s.effects.len(), own_effects + usize::from(!folded));
                let got = s.visual_bounds();
                for (g, w) in [
                    (got.x0, want.x0),
                    (got.y0, want.y0),
                    (got.x1, want.x1),
                    (got.y1, want.y1),
                ] {
                    // Contours are fitted with curves within 0.05 mm (#821).
                    assert!((g - w).abs() < 0.05, "{effects:?}: {got:?} != {want:?}");
                }
            }
        }
    }

    /// A group's envelope stays on each of its objects when it is ungrouped
    /// (#3714), mapping the group's box, so each is drawn where it was in
    /// the group, and the envelope can still be edited.
    #[test]
    fn ungrouping_keeps_the_envelope_on_each_object() {
        use crate::geometry::Shape as _;
        use crate::live::Effect;
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let a = rect(&mut doc, 0.0);
        let mut b = rect(&mut doc, 20.0);
        b.transform = Affine::translate((3.0, 4.0)) * Affine::scale_non_uniform(1.5, 0.5);
        let (ia, ib) = (a.id, b.id);
        for s in [a, b] {
            Command::AddShape { layer, shape: s }
                .apply(&mut doc)
                .unwrap();
        }
        Command::Group {
            shapes: vec![ia, ib],
        }
        .apply(&mut doc)
        .unwrap();
        let gid = doc.layer(layer).unwrap().shapes[0].id;
        Command::TransformShapes {
            shapes: vec![gid],
            transform: Affine::translate((5.0, 7.0)) * Affine::rotate(0.3),
        }
        .apply(&mut doc)
        .unwrap();
        let bb = doc.find_shape(gid).unwrap().local_path().bounding_box();
        let mut nodes = crate::envelope::default_nodes(bb);
        nodes[1].y -= 6.0;
        nodes[5].y += 8.0;
        let envelope = Effect::Envelope {
            nodes,
            keep_lines: false,
            handles: Vec::new(),
            corners: Vec::new(),
            mapping: crate::envelope::Mapping::Putty,
            reference: None,
        };
        Command::SetEffects {
            shape: gid,
            effects: vec![envelope],
        }
        .apply(&mut doc)
        .unwrap();
        let main = crate::live::evaluate(doc.find_shape(gid).unwrap()).main;
        let ShapeKind::Group { children } = &main.kind else {
            panic!("a group: {:?}", main.kind);
        };
        let drawn: Vec<_> = children
            .iter()
            .map(|c| {
                let mut c = c.clone();
                c.transform_by(main.transform);
                c.visual_bounds()
            })
            .collect();
        Command::Ungroup { group: gid }.apply(&mut doc).unwrap();
        for (id, want) in [ia, ib].into_iter().zip(drawn) {
            let s = doc.find_shape(id).unwrap();
            assert!(
                matches!(
                    s.effects.as_slice(),
                    [Effect::Envelope {
                        reference: Some(_),
                        ..
                    }]
                ),
                "{:?}",
                s.effects
            );
            // The envelope tool edits it in the group's box.
            let Effect::Envelope {
                reference: Some(r), ..
            } = &s.effects[0]
            else {
                unreachable!()
            };
            assert_eq!(crate::live::warp_box(s, 0), *r);
            let got = s.visual_bounds();
            for (g, w) in [
                (got.x0, want.x0),
                (got.y0, want.y0),
                (got.x1, want.x1),
                (got.y1, want.y1),
            ] {
                assert!((g - w).abs() < 1e-6, "{got:?} != {want:?}");
            }
        }
    }

    /// Effects and opacity for many objects in one command (#1335): the
    /// objects of groups and clip frames too, the last change of an
    /// object counting, and nothing changed when one is missing.
    #[test]
    fn effects_and_opacity_reach_nested_objects_at_once() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let shapes: Vec<Shape> = (0..4).map(|i| rect(&mut doc, i as f64 * 20.0)).collect();
        let ids: Vec<ShapeId> = shapes.iter().map(|s| s.id).collect();
        for shape in shapes {
            Command::AddShape { layer, shape }.apply(&mut doc).unwrap();
        }
        Command::Group {
            shapes: vec![ids[1], ids[2]],
        }
        .apply(&mut doc)
        .unwrap();
        Command::PlaceInside {
            frame: ids[3],
            contents: vec![ids[0]],
        }
        .apply(&mut doc)
        .unwrap();
        let glow = vec![crate::live::Effect::Transparency {
            mask: Fill::Solid(Color::rgb8(128, 128, 128)),
            merge: crate::live::MergeMode::Normal,
            target: 2,
        }];
        let change =
            |shape: ShapeId, effects: Vec<crate::live::Effect>, opacity: f64| EffectsAndOpacity {
                shape,
                effects,
                opacity,
            };
        let before = doc.clone();
        let missing = Command::SetEffectsAndOpacity {
            changes: vec![
                change(ids[1], Vec::new(), 0.5),
                change(ShapeId(9999), Vec::new(), 0.5),
            ],
        };
        assert!(matches!(
            missing.apply(&mut doc),
            Err(Error::ShapeNotFound(ShapeId(9999)))
        ));
        assert_eq!(doc, before, "nothing changed");
        Command::SetEffectsAndOpacity {
            changes: vec![
                change(ids[0], glow.clone(), 1.0),
                change(ids[1], Vec::new(), 0.3),
                change(ids[2], Vec::new(), 2.0),
                change(ids[1], Vec::new(), 0.6),
                change(ids[3], glow.clone(), 0.25),
            ],
        }
        .apply(&mut doc)
        .unwrap();
        let get = |id: ShapeId| doc.find_shape(id).expect("shape");
        assert_eq!(get(ids[0]).effects, glow, "inside the clip frame");
        assert_eq!(get(ids[1]).opacity, 0.6, "the last change counts");
        assert_eq!(get(ids[2]).opacity, 1.0, "clamped");
        assert_eq!(get(ids[3]).opacity, 0.25, "the clip frame");
        assert_eq!(get(ids[3]).effects, glow);
        assert_eq!(
            Command::SetEffectsAndOpacity {
                changes: Vec::new()
            }
            .label(),
            "Transparency"
        );
    }

    #[test]
    fn group_and_ungroup_keep_page_positions() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let a = rect(&mut doc, 0.0);
        let b = rect(&mut doc, 20.0);
        let (ia, ib) = (a.id, b.id);
        Command::AddShape { layer, shape: a }
            .apply(&mut doc)
            .unwrap();
        Command::AddShape { layer, shape: b }
            .apply(&mut doc)
            .unwrap();
        Command::Group {
            shapes: vec![ia, ib],
        }
        .apply(&mut doc)
        .unwrap();
        assert_eq!(doc.layer(layer).unwrap().shapes.len(), 1);
        let gid = doc.layer(layer).unwrap().shapes[0].id;
        Command::TransformShapes {
            shapes: vec![gid],
            transform: Affine::translate((5.0, 5.0)),
        }
        .apply(&mut doc)
        .unwrap();
        Command::Ungroup { group: gid }.apply(&mut doc).unwrap();
        let shapes = &doc.layer(layer).unwrap().shapes;
        assert_eq!(shapes.len(), 2);
        let bb = shapes[1].bounds();
        assert!((bb.x0 - 25.0).abs() < 1e-9 && (bb.y0 - 5.0).abs() < 1e-9);
    }

    #[test]
    fn ungrouping_keeps_the_groups_uniform_transparency_on_each_object() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let mut a = rect(&mut doc, 0.0);
        a.opacity = 0.5;
        let b = rect(&mut doc, 20.0);
        let (ia, ib) = (a.id, b.id);
        Command::AddShape { layer, shape: a }
            .apply(&mut doc)
            .unwrap();
        Command::AddShape { layer, shape: b }
            .apply(&mut doc)
            .unwrap();
        Command::Group {
            shapes: vec![ia, ib],
        }
        .apply(&mut doc)
        .unwrap();
        let gid = doc.layer(layer).unwrap().shapes[0].id;
        Command::SetOpacity {
            shapes: vec![gid],
            opacity: 0.4,
        }
        .apply(&mut doc)
        .unwrap();
        Command::Ungroup { group: gid }.apply(&mut doc).unwrap();
        let shapes = &doc.layer(layer).unwrap().shapes;
        assert_eq!(shapes.len(), 2);
        assert!((shapes[0].opacity - 0.2).abs() < 1e-9);
        assert!((shapes[1].opacity - 0.4).abs() < 1e-9);
    }

    #[test]
    fn grouping_objects_of_several_layers_keeps_their_drawing_order() {
        let mut doc = Document::default();
        let page = doc.pages[0].id;
        let lower = doc.pages[0].layers[0].id;
        Command::AddLayer {
            page,
            name: "Upper".into(),
        }
        .apply(&mut doc)
        .unwrap();
        let upper = doc.pages[0].layers[1].id;
        // The lower layer holds two objects, the upper one one: the upper
        // object is drawn last although it is first in its layer.
        let a = rect(&mut doc, 0.0);
        let b = rect(&mut doc, 20.0);
        let c = rect(&mut doc, 40.0);
        let (ia, ib, ic) = (a.id, b.id, c.id);
        for (layer, s) in [(lower, a), (lower, b), (upper, c)] {
            Command::AddShape { layer, shape: s }
                .apply(&mut doc)
                .unwrap();
        }
        Command::Group {
            shapes: vec![ic, ib, ia],
        }
        .apply(&mut doc)
        .unwrap();
        let g = &doc.layer(lower).unwrap().shapes[0];
        let ShapeKind::Group { children } = &g.kind else {
            panic!("a group");
        };
        let order: Vec<_> = children.iter().map(|s| s.id).collect();
        assert_eq!(order, vec![ia, ib, ic]);
    }

    #[test]
    fn combine_then_break_apart_round_trips() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let a = rect(&mut doc, 0.0);
        let b = rect(&mut doc, 20.0);
        let (ia, ib) = (a.id, b.id);
        Command::AddShape { layer, shape: a }
            .apply(&mut doc)
            .unwrap();
        Command::AddShape { layer, shape: b }
            .apply(&mut doc)
            .unwrap();
        Command::Combine {
            shapes: vec![ia, ib],
            style: None,
        }
        .apply(&mut doc)
        .unwrap();
        assert_eq!(doc.layer(layer).unwrap().shapes.len(), 1);
        let combined = doc.layer(layer).unwrap().shapes[0].id;
        assert_eq!(combined, ib);
        Command::BreakApart { shape: combined }
            .apply(&mut doc)
            .unwrap();
        assert_eq!(doc.layer(layer).unwrap().shapes.len(), 2);
    }

    /// A live test of 0.41: Combine of objects with a mesh fill lost the
    /// colour (the mesh stayed in the object's own space while the result
    /// lies in page space). A mesh that covers the whole result goes to
    /// page space with it; one that would leave a part empty becomes its
    /// mean colour, never black or nothing.
    #[test]
    fn combine_keeps_a_mesh_fill_or_its_mean_colour() {
        use crate::geometry::{Affine, Point};
        use crate::style::Mesh;
        let red = Color::rgb8(255, 0, 0);
        let blue = Color::rgb8(0, 0, 255);
        // A 10 mm square moved 50 mm right, with a mesh red on the left
        // and blue on the right, in its own space.
        let meshed = |doc: &mut Document| {
            let mut s = rect(doc, 0.0);
            let mut m = Mesh::new(Rect::new(0.0, 0.0, 10.0, 10.0), 1, 1, red);
            for n in m.nodes.iter_mut().filter(|n| n.pos.x > 5.0) {
                n.color = blue;
            }
            s.fill = Fill::Mesh(m);
            s.transform = Affine::translate((50.0, 0.0));
            s
        };
        let combine = |under: Shape, top: Shape| {
            let mut doc = Document::default();
            let layer = doc.pages[0].layers[0].id;
            let ids = vec![under.id, top.id];
            for shape in [under, top] {
                Command::AddShape { layer, shape }.apply(&mut doc).unwrap();
            }
            Command::Combine {
                shapes: ids,
                style: None,
            }
            .apply(&mut doc)
            .unwrap();
            doc.layer(layer).unwrap().shapes[0].fill.clone()
        };
        // A part inside the mesh's square: the mesh, on the page.
        let mut doc = Document::default();
        let top = meshed(&mut doc);
        let mut inner = Shape::new(
            doc.ids_mut().shape(),
            ShapeKind::Rect {
                rect: Rect::new(52.0, 2.0, 54.0, 4.0),
                radius: 0.0,
                corners: None,
            },
        );
        inner.fill = Fill::Solid(Color::BLACK);
        let Fill::Mesh(m) = combine(inner, top) else {
            panic!("a mesh");
        };
        assert!(
            m.nodes.iter().any(|n| n.pos == Point::new(60.0, 10.0)),
            "{m:?}"
        );
        // A part elsewhere: the mesh's mean colour.
        let mut doc = Document::default();
        let top = meshed(&mut doc);
        let other = rect(&mut doc, 0.0);
        assert_eq!(combine(other, top), Fill::Solid(Color::rgb8(128, 0, 128)));
    }

    /// A live test of 0.41: Break Apart (Ctrl+K) on a brush stroke gives
    /// two objects, the stroke's band as a group of plain filled curves
    /// and its path as a plain line right above it, in one undo step.
    #[test]
    fn break_apart_sets_a_brush_stroke_apart_from_its_path() {
        use crate::geometry::{Point, Shape as _};
        use crate::style::WidthNode;
        let mut e = crate::Engine::default();
        let layer = e.document().pages[0].layers[0].id;
        let id = e.new_shape_id();
        let mut path = BezPath::new();
        path.move_to(Point::new(10.0, 50.0));
        path.curve_to(
            Point::new(40.0, 80.0),
            Point::new(70.0, 20.0),
            Point::new(100.0, 50.0),
        );
        let mut s = Shape::new(
            id,
            ShapeKind::Path {
                path: path.clone(),
                closed: false,
            },
        );
        s.fill = Fill::None;
        let red = Color::rgb8(200, 0, 0);
        let mut st = Stroke::new(red, 8.0);
        st.widths = vec![
            WidthNode::symmetric(0.0, 0.0),
            WidthNode::symmetric(0.5, 8.0),
            WidthNode::symmetric(1.0, 0.0),
        ];
        s.stroke = Some(st);
        s.name = Some("Brush stroke".into());
        e.run(&Command::AddShape { layer, shape: s }).unwrap();
        assert!(e.document().find_shape(id).unwrap().breaks_into_parts());
        let before = e.document().clone();
        e.run(&Command::BreakApart { shape: id }).unwrap();
        let shapes = &e.document().layer(layer).unwrap().shapes;
        assert_eq!(shapes.len(), 2);
        // Below: the band, a group of filled curves in the stroke's
        // colour with no outline, as wide as the brush in the middle.
        let ShapeKind::Group { children } = &shapes[0].kind else {
            panic!("a group: {:?}", shapes[0].kind);
        };
        assert!(!children.is_empty());
        for c in children {
            assert!(matches!(c.kind, ShapeKind::Path { closed: true, .. }));
            assert_eq!(c.fill, Fill::Solid(red));
            assert!(c.stroke.is_none());
        }
        let band = shapes[0].page_path();
        // The middle of the curve, where the brush is widest (4 mm each
        // way across it).
        let mid = Point::new(55.0, 50.0);
        assert!(band.contains(mid));
        assert!(band.contains(Point::new(mid.x, mid.y + 3.0)));
        assert!(!band.contains(Point::new(mid.x, mid.y + 5.0)));
        assert!(band.bounding_box().width() > 85.0);
        // Above: the path itself, the same object, now a plain line.
        let line = &shapes[1];
        assert_eq!(line.id, id);
        let ShapeKind::Path { path: kept, .. } = &line.kind else {
            panic!("a curve: {:?}", line.kind);
        };
        assert_eq!(kept.elements(), path.elements());
        let st = line.stroke.as_ref().unwrap();
        assert!(!st.is_brush());
        assert_eq!(st.color, red);
        assert!(!line.breaks_into_parts());
        assert!(!shapes[0].breaks_into_parts());
        // Breaking the line apart again changes nothing.
        e.run(&Command::BreakApart { shape: id }).unwrap();
        assert_eq!(e.document().layer(layer).unwrap().shapes.len(), 2);
        // One step back gives the brush stroke again.
        e.undo().unwrap();
        e.undo().unwrap();
        assert_eq!(
            serde_json::to_string(e.document().layer(layer).unwrap()).unwrap(),
            serde_json::to_string(before.layer(layer).unwrap()).unwrap()
        );
        // A calligraphic nib breaks apart the same way.
        let mut nib = Stroke::new(red, 6.0);
        nib.stretch = 0.2;
        let shape = e.document().find_shape(id).unwrap().clone();
        let mut shape = Shape {
            stroke: Some(nib),
            ..shape
        };
        shape.id = e.new_shape_id();
        let nib_id = shape.id;
        e.run(&Command::AddShape { layer, shape }).unwrap();
        e.run(&Command::BreakApart { shape: nib_id }).unwrap();
        let shapes = &e.document().layer(layer).unwrap().shapes;
        assert_eq!(shapes.len(), 3);
        assert!(matches!(shapes[1].kind, ShapeKind::Group { .. }));
        assert_eq!(shapes[2].id, nib_id);
    }

    /// Combine of open curves gives one open curve with a subpath for
    /// each; with a closed object among them, that part keeps its close
    /// (it still fills) and Break Apart gives it back closed (#1934).
    #[test]
    fn combining_open_curves_keeps_them_open() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let line = |doc: &mut Document, y: f64| {
            let mut p = BezPath::new();
            p.move_to((0.0, y));
            p.line_to((10.0, y));
            Shape::new(
                doc.ids_mut().shape(),
                ShapeKind::Path {
                    path: p,
                    closed: false,
                },
            )
        };
        let a = line(&mut doc, 0.0);
        let b = line(&mut doc, 5.0);
        let mut square = BezPath::new();
        square.move_to((20.0, 0.0));
        square.line_to((30.0, 0.0));
        square.line_to((30.0, 10.0));
        square.line_to((20.0, 0.0));
        let c = Shape::new(
            doc.ids_mut().shape(),
            ShapeKind::Path {
                path: square,
                closed: true,
            },
        );
        let (ia, ib, ic) = (a.id, b.id, c.id);
        for shape in [a, b, c] {
            Command::AddShape { layer, shape }.apply(&mut doc).unwrap();
        }
        Command::Combine {
            shapes: vec![ia, ib],
            style: None,
        }
        .apply(&mut doc)
        .unwrap();
        let ShapeKind::Path { path, closed } = &doc.find_shape(ib).unwrap().kind else {
            panic!("a curve");
        };
        assert!(!closed, "two lines combine into an open curve");
        let moves = |p: &BezPath| {
            p.elements()
                .iter()
                .filter(|e| matches!(e, PathEl::MoveTo(_)))
                .count()
        };
        assert_eq!(moves(path), 2);
        assert!(!path.elements().contains(&PathEl::ClosePath));
        Command::Combine {
            shapes: vec![ib, ic],
            style: None,
        }
        .apply(&mut doc)
        .unwrap();
        let ShapeKind::Path { path, closed } = &doc.find_shape(ic).unwrap().kind else {
            panic!("a curve");
        };
        assert!(!closed);
        assert_eq!(moves(path), 3);
        assert_eq!(path.elements().last(), Some(&PathEl::ClosePath));
        Command::BreakApart { shape: ic }.apply(&mut doc).unwrap();
        let shapes = &doc.layer(layer).unwrap().shapes;
        let closed: Vec<bool> = shapes
            .iter()
            .map(|s| matches!(s.kind, ShapeKind::Path { closed: true, .. }))
            .collect();
        assert_eq!(closed, vec![false, false, true]);
    }

    #[test]
    fn duplicate_page_copies_shapes_with_new_ids() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let page = doc.pages[0].id;
        let a = rect(&mut doc, 0.0);
        let ia = a.id;
        Command::AddShape { layer, shape: a }
            .apply(&mut doc)
            .unwrap();
        Command::duplicate_page(page).apply(&mut doc).unwrap();
        assert_eq!(doc.pages.len(), 2);
        let copy = &doc.pages[1];
        assert_eq!(copy.layers[0].shapes.len(), 1);
        assert_ne!(copy.layers[0].shapes[0].id, ia);
        assert_ne!(copy.layers[0].id, layer);
        // A clip frame's frame and contents get new ids too (#377).
        let f = rect(&mut doc, 10.0);
        let c = rect(&mut doc, 12.0);
        let (fid, cid) = (f.id, c.id);
        let clip_id = doc.ids_mut().shape();
        let clip = Shape::new(
            clip_id,
            ShapeKind::ClipFrame {
                frame: Box::new(f),
                contents: vec![c],
            },
        );
        Command::AddShape { layer, shape: clip }
            .apply(&mut doc)
            .unwrap();
        Command::duplicate_page(page).apply(&mut doc).unwrap();
        let copy = &doc.pages[1];
        let copied = copy.layers[0]
            .shapes
            .iter()
            .find(|s| matches!(s.kind, ShapeKind::ClipFrame { .. }))
            .expect("the clip frame copied");
        let ShapeKind::ClipFrame { frame, contents } = &copied.kind else {
            unreachable!()
        };
        assert_ne!(copied.id, clip_id);
        assert_ne!(frame.id, fid);
        assert_ne!(contents[0].id, cid);
    }

    #[test]
    fn duplicate_page_goes_before_or_after_with_or_without_contents() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let page = doc.pages[0].id;
        let a = rect(&mut doc, 0.0);
        Command::AddShape { layer, shape: a }
            .apply(&mut doc)
            .unwrap();
        let mut eng = crate::Engine::new(doc);
        eng.run(&Command::DuplicatePage {
            page,
            before: true,
            contents: false,
        })
        .unwrap();
        let d = eng.document();
        assert_eq!(d.pages.len(), 2);
        // The copy is in front of the original, with its layers but empty.
        assert_eq!(d.pages[1].id, page);
        let copy = &d.pages[0];
        assert_ne!(copy.id, page);
        assert_eq!(copy.layers.len(), d.pages[1].layers.len());
        assert_eq!(copy.layers[0].name, d.pages[1].layers[0].name);
        assert!(copy.layers.iter().all(|l| l.shapes.is_empty()));
        assert_eq!(d.pages[1].layers[0].shapes.len(), 1);
        // One undo step takes it away again.
        eng.undo().unwrap();
        assert_eq!(eng.document().pages.len(), 1);
        assert_eq!(eng.document().pages[0].id, page);
        eng.run(&Command::DuplicatePage {
            page,
            before: false,
            contents: true,
        })
        .unwrap();
        let d = eng.document();
        assert_eq!(d.pages[0].id, page);
        assert_eq!(d.pages[1].layers[0].shapes.len(), 1);
        // An unknown page is an error, not a panic.
        assert!(Command::duplicate_page(PageId(9999))
            .apply(&mut Document::default())
            .is_err());
    }

    /// Pages of another file go in after the current one with their own
    /// sizes, their objects under fresh ids, all in one undo step.
    #[test]
    fn inserted_pages_keep_their_sizes_and_undo_as_one_step() {
        let mut doc = Document::default();
        let first = doc.pages[0].id;
        let layer = doc.pages[0].layers[0].id;
        let a = rect(&mut doc, 0.0);
        let a_id = a.id;
        Command::AddShape {
            layer,
            shape: a.clone(),
        }
        .apply(&mut doc)
        .unwrap();
        Command::AddPage {
            name: Some("Last".into()),
            size: Size::new(100.0, 100.0),
            layer: None,
        }
        .apply(&mut doc)
        .unwrap();
        let mut eng = crate::Engine::new(doc);
        let landscape = Size::new(297.0, 210.0);
        let small = Size::new(70.56, 35.28);
        let cmds = vec![
            Command::InsertPage {
                at: 1,
                name: Some("A".into()),
                size: landscape,
                layer: Some("Layer".into()),
                shapes: vec![a.clone(), a.clone()],
            },
            Command::InsertPage {
                at: 2,
                name: Some("B".into()),
                size: small,
                layer: None,
                shapes: Vec::new(),
            },
        ];
        eng.run_batch("Import", &cmds).unwrap();
        let d = eng.document();
        let names: Vec<&str> = d.pages.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names[1..], ["A", "B", "Last"]);
        assert_eq!(d.pages[0].id, first);
        assert_eq!(d.pages[1].size, landscape);
        assert_eq!(d.pages[2].size, small);
        assert_eq!(d.pages[1].layers[0].name, "Layer");
        assert_eq!(d.pages[2].layers[0].name, "Layer 1");
        // The objects came with ids of their own.
        let ids: Vec<ShapeId> = d.pages[1].layers[0].shapes.iter().map(|s| s.id).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids[0] != ids[1] && !ids.contains(&a_id));
        assert_ne!(d.pages[1].layers[0].id, d.pages[2].layers[0].id);
        // One undo takes every page back.
        eng.undo().unwrap();
        assert_eq!(eng.document().pages.len(), 2);
        // An index past the end puts the page at the end.
        let mut d = eng.document().clone();
        Command::InsertPage {
            at: 99,
            name: None,
            size: small,
            layer: None,
            shapes: Vec::new(),
        }
        .apply(&mut d)
        .unwrap();
        assert_eq!(d.pages.last().map(|p| p.size), Some(small));
        assert_eq!(d.pages.last().map(|p| p.name.as_str()), Some("Page 3"));
    }

    #[test]
    fn a_saved_duplicate_page_without_options_copies_contents_after() {
        let page = Document::default().pages[0].id;
        let json = serde_json::json!({ "cmd": "duplicate_page", "page": page });
        let cmd: Command = serde_json::from_value(json).unwrap();
        assert_eq!(cmd, Command::duplicate_page(page));
    }

    /// #5391: objects placed inside an object that lies in a group: it
    /// becomes a clip frame where it lies in the group, keeping its id,
    /// the objects inside it where they showed, even with the group
    /// moved; one undo puts everything back.
    #[test]
    fn place_inside_an_object_in_a_group() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let a = rect(&mut doc, 0.0);
        let b = rect(&mut doc, 20.0);
        let c = rect(&mut doc, 3.0);
        let (ia, ib, ic) = (a.id, b.id, c.id);
        let mut e = crate::Engine::new(doc);
        for s in [a, b, c] {
            e.run(&Command::AddShape { layer, shape: s }).unwrap();
        }
        e.run(&Command::Group { shapes: vec![ia, ib] }).unwrap();
        let group = e.document().top_level_of(ia).unwrap();
        e.run(&Command::TransformShapes { shapes: vec![group], transform: Affine::translate((7.0, 0.0)) })
            .unwrap();
        let shown = e.document().shape_on_page(ic).unwrap().bounds();
        e.run(&Command::PlaceInside { contents: vec![ic], frame: ia }).unwrap();
        let d = e.document();
        assert!(d.shape(ic).is_err(), "off the layer");
        let clip = d.find_shape(ia).expect("clip frame keeps the id");
        assert!(matches!(&clip.kind, ShapeKind::ClipFrame { contents, .. } if contents.len() == 1));
        assert_eq!(d.top_level_of(ia), Some(group), "still in the group");
        let now = d.shape_on_page(ic).unwrap().bounds();
        assert!((now.x0 - shown.x0).abs() < 1e-9 && (now.y0 - shown.y0).abs() < 1e-9, "{now:?} {shown:?}");
        e.undo().unwrap();
        assert!(e.document().shape(ic).is_ok());
        assert!(matches!(e.document().find_shape(ia).map(|s| &s.kind), Some(ShapeKind::Rect { .. })));
        // The group itself can't go inside one of its own objects.
        let mut d = e.document().clone();
        Command::PlaceInside { contents: vec![group], frame: ib }.apply(&mut d).unwrap();
        assert!(matches!(d.find_shape(ib).map(|s| &s.kind), Some(ShapeKind::Rect { .. })));
        assert!(d.shape(group).is_ok());
    }

    /// #6755: an object put into a clip frame that already holds one, the
    /// frame moved and sized since it was made, stays where it showed; it
    /// landed as far off as the frame had moved, out of sight.
    #[test]
    fn a_second_object_placed_in_a_moved_clip_frame_stays_where_it_was() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let frame = rect(&mut doc, 0.0);
        let logo = rect(&mut doc, 2.0);
        let shape = rect(&mut doc, 40.0);
        let (fr, lg, sh) = (frame.id, logo.id, shape.id);
        let mut e = crate::Engine::new(doc);
        for s in [frame, logo, shape] {
            e.run(&Command::AddShape { layer, shape: s }).unwrap();
        }
        e.run(&Command::PlaceInside { contents: vec![lg], frame: fr }).unwrap();
        e.run(&Command::TransformShapes {
            shapes: vec![fr],
            transform: Affine::translate((30.0, 5.0)) * Affine::scale(1.5),
        })
        .unwrap();
        let logo_shown = e.document().shape_on_page(lg).unwrap().bounds();
        let shown = e.document().shape_on_page(sh).unwrap().bounds();
        e.run(&Command::PlaceInside { contents: vec![sh], frame: fr }).unwrap();
        let d = e.document();
        assert!(d.shape(sh).is_err(), "off the layer");
        let now = d.shape_on_page(sh).unwrap().bounds();
        assert!(
            (now.x0 - shown.x0).abs() < 1e-9 && (now.y0 - shown.y0).abs() < 1e-9 && (now.x1 - shown.x1).abs() < 1e-9,
            "{now:?} {shown:?}"
        );
        let logo_now = d.shape_on_page(lg).unwrap().bounds();
        assert!((logo_now.x0 - logo_shown.x0).abs() < 1e-9, "the first stays: {logo_now:?}");
    }

    #[test]
    fn clip_frame_place_and_extract() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let a = rect(&mut doc, 0.0);
        let b = rect(&mut doc, 5.0);
        let (ia, ib) = (a.id, b.id);
        Command::AddShape { layer, shape: a }
            .apply(&mut doc)
            .unwrap();
        Command::AddShape { layer, shape: b }
            .apply(&mut doc)
            .unwrap();
        Command::PlaceInside {
            contents: vec![ia],
            frame: ib,
        }
        .apply(&mut doc)
        .unwrap();
        assert_eq!(doc.layer(layer).unwrap().shapes.len(), 1);
        assert!(matches!(
            doc.shape(ib).unwrap().1.kind,
            ShapeKind::ClipFrame { .. }
        ));
        Command::ExtractContents { clip: ib }
            .apply(&mut doc)
            .unwrap();
        assert_eq!(doc.layer(layer).unwrap().shapes.len(), 2);
        assert!(doc.shape(ia).is_ok());
    }

    /// #5617: only the chosen contents come out of a clip frame, where
    /// they showed; the frame keeps the rest.
    #[test]
    fn extract_from_clip_takes_only_the_chosen_contents() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let a = rect(&mut doc, 0.0);
        let c = rect(&mut doc, 2.0);
        let b = rect(&mut doc, 5.0);
        let (ia, ic, ib) = (a.id, c.id, b.id);
        for shape in [a, c, b] {
            Command::AddShape { layer, shape }.apply(&mut doc).unwrap();
        }
        Command::PlaceInside {
            contents: vec![ia, ic],
            frame: ib,
        }
        .apply(&mut doc)
        .unwrap();
        // The clip frame moved after the contents went in.
        Command::TransformShapes {
            shapes: vec![ib],
            transform: Affine::translate((10.0, 0.0)),
        }
        .apply(&mut doc)
        .unwrap();
        let before = doc.shape_on_page(ia).unwrap().bounds();
        Command::ExtractFromClip {
            clip: ib,
            shapes: vec![ia],
        }
        .apply(&mut doc)
        .unwrap();
        let shapes = &doc.layer(layer).unwrap().shapes;
        assert_eq!(shapes.len(), 2);
        assert_eq!(shapes[1].id, ia, "just above the frame");
        assert!(doc.shape(ia).is_ok());
        match &doc.shape(ib).unwrap().1.kind {
            ShapeKind::ClipFrame { contents, .. } => {
                assert_eq!(contents.len(), 1);
                assert_eq!(contents[0].id, ic);
            }
            _ => panic!("still a clip frame"),
        }
        let after = doc.shape_on_page(ia).unwrap().bounds();
        assert!((before.x0 - after.x0).abs() < 1e-9 && (before.y1 - after.y1).abs() < 1e-9);
        // An object that is not in the frame is left alone.
        let mut d = doc.clone();
        Command::ExtractFromClip {
            clip: ib,
            shapes: vec![ia],
        }
        .apply(&mut d)
        .unwrap();
        assert_eq!(d.layer(layer).unwrap().shapes.len(), 2);
    }

    /// Objects placed inside a frame keep their stacking order, the
    /// lowest first, whatever order they were picked in (#2310).
    #[test]
    fn placing_inside_a_frame_keeps_the_stacking_order() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let shapes: Vec<Shape> = (0..4).map(|i| rect(&mut doc, i as f64 * 3.0)).collect();
        let ids: Vec<ShapeId> = shapes.iter().map(|s| s.id).collect();
        for shape in shapes {
            Command::AddShape { layer, shape }.apply(&mut doc).unwrap();
        }
        // Picked front first, one click after another.
        Command::PlaceInside {
            contents: vec![ids[2], ids[1], ids[0]],
            frame: ids[3],
        }
        .apply(&mut doc)
        .unwrap();
        let ShapeKind::ClipFrame { contents, .. } = &doc.shape(ids[3]).unwrap().1.kind else {
            panic!("a clip frame");
        };
        let inside: Vec<ShapeId> = contents.iter().map(|s| s.id).collect();
        assert_eq!(inside, vec![ids[0], ids[1], ids[2]]);
    }

    /// A clip frame moved (turned, resized) after it was made carries
    /// that in its own transform; Extract Contents and Edit Contents take
    /// it apart where it shows, not where it was made (#1562).
    #[test]
    fn extracting_a_moved_clip_frame_keeps_the_frame_and_contents_in_place() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let a = rect(&mut doc, 0.0);
        let b = rect(&mut doc, 5.0);
        let (ia, ib) = (a.id, b.id);
        Command::AddShape { layer, shape: a }
            .apply(&mut doc)
            .unwrap();
        Command::AddShape { layer, shape: b }
            .apply(&mut doc)
            .unwrap();
        Command::PlaceInside {
            contents: vec![ia],
            frame: ib,
        }
        .apply(&mut doc)
        .unwrap();
        let moved = Affine::translate((40.0, -25.0)) * Affine::scale(2.0);
        Command::TransformShapes {
            shapes: vec![ib],
            transform: moved,
        }
        .apply(&mut doc)
        .unwrap();
        let clip_box = doc.find_shape(ib).unwrap().bounds();
        let content_box = crate::geometry::transformed_bounds(
            &crate::geometry::rect_path(Rect::new(0.0, 0.0, 10.0, 10.0), 0.0),
            moved,
        );
        Command::ExtractContents { clip: ib }
            .apply(&mut doc)
            .unwrap();
        let frame_box = doc.find_shape(ib).unwrap().bounds();
        let a_box = doc.find_shape(ia).unwrap().bounds();
        let same = |p: Rect, q: Rect| {
            (p.x0 - q.x0).abs() < 1e-9
                && (p.y0 - q.y0).abs() < 1e-9
                && (p.x1 - q.x1).abs() < 1e-9
                && (p.y1 - q.y1).abs() < 1e-9
        };
        assert!(same(frame_box, clip_box), "{frame_box:?} vs {clip_box:?}");
        assert!(same(a_box, content_box), "{a_box:?} vs {content_box:?}");
        // Put back, the clip frame is where it was, and undo takes it
        // all back as it was.
        Command::PlaceInside {
            contents: vec![ia],
            frame: ib,
        }
        .apply(&mut doc)
        .unwrap();
        assert!(same(doc.find_shape(ib).unwrap().bounds(), clip_box));
    }

    /// Ungroup on a clip frame whose frame is a group: the clip frame
    /// comes apart into one clip frame per object of the group, each
    /// holding the contents where they show, the first keeping the clip
    /// frame's id and the others getting their own (#1605).
    #[test]
    fn a_clip_frame_of_a_group_ungroups_into_clip_frames_of_its_objects() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let a = rect(&mut doc, 0.0);
        let b = rect(&mut doc, 20.0);
        let c = rect(&mut doc, 5.0);
        let (ia, ib, ic) = (a.id, b.id, c.id);
        for shape in [a, b, c] {
            Command::AddShape { layer, shape }.apply(&mut doc).unwrap();
        }
        Command::Group {
            shapes: vec![ia, ib],
        }
        .apply(&mut doc)
        .unwrap();
        let group = doc.top_level_of(ia).unwrap();
        Command::PlaceInside {
            contents: vec![ic],
            frame: group,
        }
        .apply(&mut doc)
        .unwrap();
        let moved = Affine::translate((3.0, 4.0));
        Command::TransformShapes {
            shapes: vec![group],
            transform: moved,
        }
        .apply(&mut doc)
        .unwrap();
        assert!(doc.find_shape(group).unwrap().is_clip_frame_of_group());
        Command::Ungroup { group }.apply(&mut doc).unwrap();
        let shapes = &doc.layer(layer).unwrap().shapes;
        assert_eq!(shapes.len(), 2, "{shapes:#?}");
        assert_eq!(shapes[0].id, group, "the first keeps the id");
        assert_ne!(shapes[1].id, group);
        let mut content_ids = Vec::new();
        for (piece, x) in shapes.iter().zip([0.0, 20.0]) {
            let ShapeKind::ClipFrame { frame, contents } = &piece.kind else {
                panic!("not a clip frame: {:?}", piece.kind);
            };
            assert!(matches!(frame.kind, ShapeKind::Rect { .. }));
            let fb = crate::geometry::Shape::bounding_box(&(piece.transform * frame.page_path()));
            assert!(
                (fb.x0 - (x + 3.0)).abs() < 1e-9 && (fb.y0 - 4.0).abs() < 1e-9,
                "{fb:?}"
            );
            assert_eq!(contents.len(), 1);
            assert!(matches!(contents[0].kind, ShapeKind::Rect { .. }));
            content_ids.push(contents[0].id);
        }
        assert_eq!(content_ids[0], ic, "the first keeps its contents");
        assert_ne!(
            content_ids[0], content_ids[1],
            "the copy has ids of its own"
        );
        assert!(!doc.find_shape(group).unwrap().is_clip_frame_of_group());
    }

    /// Break Apart on a clip frame whose frame is a curve of several
    /// parts: each part becomes a clip frame holding the contents, the
    /// first keeping the clip frame's id and its frame's (#1607).
    #[test]
    fn a_clip_frame_of_a_combined_curve_breaks_into_clip_frames_of_its_parts() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let a = rect(&mut doc, 0.0);
        let b = rect(&mut doc, 20.0);
        let c = rect(&mut doc, 5.0);
        let (ia, ib, ic) = (a.id, b.id, c.id);
        for shape in [a, b, c] {
            Command::AddShape { layer, shape }.apply(&mut doc).unwrap();
        }
        Command::Combine {
            shapes: vec![ia, ib],
            style: None,
        }
        .apply(&mut doc)
        .unwrap();
        let combined = doc.layer(layer).unwrap().shapes[0].id;
        Command::PlaceInside {
            contents: vec![ic],
            frame: combined,
        }
        .apply(&mut doc)
        .unwrap();
        let clip = doc.find_shape(combined).unwrap().clone();
        assert!(clip.breaks_into_parts());
        let ShapeKind::ClipFrame { frame, .. } = &clip.kind else {
            panic!("not a clip frame");
        };
        let frame_id = frame.id;
        Command::BreakApart { shape: combined }
            .apply(&mut doc)
            .unwrap();
        let shapes = &doc.layer(layer).unwrap().shapes;
        assert_eq!(shapes.len(), 2, "{shapes:#?}");
        assert_eq!(shapes[0].id, combined);
        let mut xs = Vec::new();
        for piece in shapes {
            let ShapeKind::ClipFrame { frame, contents } = &piece.kind else {
                panic!("not a clip frame: {:?}", piece.kind);
            };
            let ShapeKind::Path { path, closed } = &frame.kind else {
                panic!("not a curve: {:?}", frame.kind);
            };
            assert!(*closed);
            let parts = path
                .elements()
                .iter()
                .filter(|e| matches!(e, PathEl::MoveTo(_)))
                .count();
            assert_eq!(parts, 1);
            xs.push(frame.bounds().x0);
            assert_eq!(contents.len(), 1);
            assert!(!piece.breaks_into_parts());
        }
        xs.sort_by(|a, b| a.total_cmp(b));
        assert!(
            (xs[0]).abs() < 1e-9 && (xs[1] - 20.0).abs() < 1e-9,
            "{xs:?}"
        );
        let ShapeKind::ClipFrame { frame, .. } = &shapes[0].kind else {
            panic!("not a clip frame");
        };
        assert_eq!(frame.id, frame_id, "the first frame keeps its id");
        // A clip frame whose frame is one part has nothing to break.
        let n = doc.layer(layer).unwrap().shapes.len();
        Command::BreakApart { shape: combined }
            .apply(&mut doc)
            .unwrap();
        assert_eq!(doc.layer(layer).unwrap().shapes.len(), n);
    }

    /// The frame inside a clip frame has an id of its own, so it can be
    /// found and reshaped; a fill or outline given to the clip frame goes
    /// to the frame (the object drawn), not to the contents; Extract
    /// Contents gives the frame the clip frame's id back.
    #[test]
    fn a_clip_frames_frame_is_found_and_painted() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let a = rect(&mut doc, 0.0);
        let b = rect(&mut doc, 5.0);
        let (ia, ib) = (a.id, b.id);
        Command::AddShape { layer, shape: a }
            .apply(&mut doc)
            .unwrap();
        Command::AddShape { layer, shape: b }
            .apply(&mut doc)
            .unwrap();
        Command::PlaceInside {
            contents: vec![ia],
            frame: ib,
        }
        .apply(&mut doc)
        .unwrap();
        let ShapeKind::ClipFrame { frame, .. } = &doc.shape(ib).unwrap().1.kind else {
            panic!("not a clip frame");
        };
        let fid = frame.id;
        assert_ne!(fid, ib);
        assert!(matches!(
            doc.find_shape(fid).unwrap().kind,
            ShapeKind::Rect { .. }
        ));
        let red = Fill::Solid(Color::rgb8(255, 0, 0));
        Command::SetFill {
            shapes: vec![ib],
            fill: red.clone(),
        }
        .apply(&mut doc)
        .unwrap();
        let stroke = Stroke {
            width: 2.0,
            ..Default::default()
        };
        Command::SetStroke {
            shapes: vec![ib],
            stroke: Some(stroke.clone()),
        }
        .apply(&mut doc)
        .unwrap();
        assert_eq!(doc.find_shape(fid).unwrap().fill, red);
        assert_eq!(doc.find_shape(fid).unwrap().stroke, Some(stroke));
        assert_ne!(
            doc.find_shape(ia).unwrap().fill,
            red,
            "the contents keep theirs"
        );
        // The frame can be reshaped by its id, and stays the frame.
        Command::SetShapeKind {
            shape: fid,
            kind: ShapeKind::Rect {
                rect: Rect::new(5.0, 5.0, 15.0, 15.0),
                radius: 2.0,
                corners: None,
            },
        }
        .apply(&mut doc)
        .unwrap();
        let ShapeKind::ClipFrame { frame, .. } = &doc.shape(ib).unwrap().1.kind else {
            panic!("not a clip frame any more");
        };
        assert!(matches!(frame.kind, ShapeKind::Rect { radius, .. } if radius == 2.0));
        Command::ExtractContents { clip: ib }
            .apply(&mut doc)
            .unwrap();
        assert_eq!(doc.shape(ib).unwrap().1.fill, red);
        assert!(doc.find_shape(fid).is_none());
    }

    #[test]
    fn styled_objects_follow_their_style() {
        use crate::document::{ObjectStyle, StyleParts};
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let a = rect(&mut doc, 0.0);
        let b = rect(&mut doc, 20.0);
        let c = rect(&mut doc, 40.0);
        let (ia, ib, ic) = (a.id, b.id, c.id);
        for shape in [a, b, c] {
            Command::AddShape { layer, shape }.apply(&mut doc).unwrap();
        }
        let red = Fill::Solid(Color::rgb8(255, 0, 0));
        let mut style = ObjectStyle::from_shape("Red", doc.shape(ia).unwrap().1);
        style.fill = red.clone();
        style.parts = StyleParts {
            fill: true,
            outline: false,
            transparency: true,
            ..StyleParts::default()
        };
        style.opacity = 0.5;
        // A style without an id gets one.
        Command::SetObjectStyles {
            styles: vec![style.clone()],
        }
        .apply(&mut doc)
        .unwrap();
        let id = doc.object_styles[0].id;
        assert_eq!(id, 1);
        let stroke_before = doc.shape(ia).unwrap().1.stroke.clone();
        Command::LinkObjectStyle {
            shapes: vec![ia, ib],
            style: Some(id),
        }
        .apply(&mut doc)
        .unwrap();
        let a = doc.shape(ia).unwrap().1;
        assert_eq!(
            (a.fill.clone(), a.opacity, a.style),
            (red.clone(), 0.5, Some(id))
        );
        // Parts the style leaves out stay as they were.
        assert_eq!(a.stroke, stroke_before);
        // Grouped objects stay linked and follow too.
        Command::Group {
            shapes: vec![ib, ic],
        }
        .apply(&mut doc)
        .unwrap();
        let blue = Fill::Solid(Color::rgb8(0, 0, 255));
        let mut styles = doc.object_styles.clone();
        styles[0].fill = blue.clone();
        Command::SetObjectStyles { styles }.apply(&mut doc).unwrap();
        assert_eq!(doc.shape(ia).unwrap().1.fill, blue);
        assert_eq!(doc.find_shape(ib).unwrap().fill, blue);
        // The unlinked one keeps its own fill.
        assert_ne!(doc.find_shape(ic).unwrap().fill, blue);
        // Breaking the link keeps the properties; later changes pass it by.
        Command::LinkObjectStyle {
            shapes: vec![ia],
            style: None,
        }
        .apply(&mut doc)
        .unwrap();
        let mut styles = doc.object_styles.clone();
        styles[0].fill = red.clone();
        Command::SetObjectStyles { styles }.apply(&mut doc).unwrap();
        let a = doc.shape(ia).unwrap().1;
        assert_eq!((a.fill.clone(), a.style), (blue, None));
        assert_eq!(doc.find_shape(ib).unwrap().fill, red);
        // Deleting the style drops the links; a missing style is an error.
        Command::SetObjectStyles { styles: Vec::new() }
            .apply(&mut doc)
            .unwrap();
        assert_eq!(doc.find_shape(ib).unwrap().style, None);
        assert!(Command::LinkObjectStyle {
            shapes: vec![ia],
            style: Some(7),
        }
        .apply(&mut doc)
        .is_err());
        // Older files: styles without parts set fill and outline.
        let mut json = serde_json::to_value(&style).unwrap();
        for key in ["id", "parts", "opacity"] {
            json.as_object_mut().unwrap().remove(key);
        }
        let old: ObjectStyle = serde_json::from_value(json).unwrap();
        assert_eq!(old.parts, StyleParts::default());
        assert_eq!((old.id, old.opacity), (0, 1.0));
    }

    /// An object style made from text keeps the character and paragraph
    /// parts and gives them to linked text, keeping each one's words; a
    /// rectangle linked to it takes only fill and outline (#4235).
    #[test]
    fn object_styles_carry_text_parts() {
        use crate::document::{ObjectStyle, TextAlign, TextSpan};
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let text = |doc: &mut Document, words: &str, font: &str, size: f64| {
            let id = doc.ids_mut().shape();
            Shape::new(
                id,
                ShapeKind::Text {
                    spans: vec![TextSpan::new(words, font, size)],
                    origin: crate::geometry::Point::new(0.0, 0.0),
                    frame: None,
                    align: TextAlign::Left,
                    para: Default::default(),
                    on_path: None,
                },
            )
        };
        let mut model = text(&mut doc, "Title", "Serif", 24.0);
        if let ShapeKind::Text { spans, align, para, .. } = &mut model.kind {
            spans[0].bold = true;
            spans[0].tracking_pct = 12.0;
            *align = TextAlign::Center;
            para.space_before = 4.0;
        }
        let other = text(&mut doc, "Body words", "Sans", 10.0);
        let square = rect(&mut doc, 0.0);
        let (io, is) = (other.id, square.id);
        let mut style = ObjectStyle::from_shape("Heading", &model);
        assert!(style.parts.character && style.parts.paragraph);
        assert!(style.text.is_some());
        style.id = 7;
        for shape in [other, square] {
            Command::AddShape { layer, shape }.apply(&mut doc).unwrap();
        }
        Command::SetObjectStyles {
            styles: vec![style.clone()],
        }
        .apply(&mut doc)
        .unwrap();
        Command::LinkObjectStyle {
            shapes: vec![io, is],
            style: Some(7),
        }
        .apply(&mut doc)
        .unwrap();
        let ShapeKind::Text { spans, align, para, .. } = &doc.shape(io).unwrap().1.kind else {
            panic!("text");
        };
        assert_eq!(spans[0].text, "Body words");
        assert_eq!(spans[0].font_family, "Serif");
        assert_eq!(spans[0].size_pt, 24.0);
        assert!(spans[0].bold);
        assert_eq!(spans[0].tracking_pct, 12.0);
        assert_eq!(*align, TextAlign::Center);
        assert_eq!(para.space_before, 4.0);
        assert!(matches!(doc.shape(is).unwrap().1.kind, ShapeKind::Rect { .. }));
        // The paragraph part off: a change of alignment no longer reaches
        // the text, the character part still does.
        let mut s = style.clone();
        s.parts.paragraph = false;
        if let Some(t) = s.text.as_deref_mut() {
            t.align = TextAlign::Right;
            t.character.size_pt = 30.0;
        }
        Command::SetObjectStyles { styles: vec![s] }.apply(&mut doc).unwrap();
        let ShapeKind::Text { spans, align, .. } = &doc.shape(io).unwrap().1.kind else {
            panic!("text");
        };
        assert_eq!(*align, TextAlign::Center);
        assert_eq!(spans[0].size_pt, 30.0);
        // Saved and read back.
        let json = serde_json::to_string(&style).unwrap();
        let back: ObjectStyle = serde_json::from_str(&json).unwrap();
        assert_eq!(back, style);
    }

    /// New graphics get their black outline in the drawing's primary
    /// colour mode, and a change of mode takes the black defaults along
    /// while a colour of the user's own stays (#1665).
    #[test]
    fn default_blacks_follow_the_drawings_colour_mode() {
        use crate::document::{ObjectDefaults, PrimaryColorMode};
        use crate::{Color, Fill, Stroke};
        let k100 = Color::cmyk_pct(0.0, 0.0, 0.0, 100.0);
        let outline = |d: &ObjectDefaults| d.graphic.stroke.as_ref().map(|k| (k.color, k.width));
        let cmyk = ObjectDefaults::for_mode(PrimaryColorMode::Cmyk);
        let rgb = ObjectDefaults::for_mode(PrimaryColorMode::Rgb);
        assert_eq!(outline(&cmyk), Some((k100, 0.2)));
        assert_eq!(outline(&rgb), Some((Color::BLACK, 0.2)));
        assert_eq!(rgb.graphic.fill, Fill::None);
        assert_eq!(rgb.artistic_text.fill, Fill::Solid(Color::BLACK));

        let mut doc = Document::default();
        let red = Fill::Solid(Color::rgb8(200, 0, 0));
        doc.defaults.paragraph_text.fill = red.clone();
        let mut md = doc.metadata.clone();
        md.primary_color_mode = PrimaryColorMode::Rgb;
        Command::SetMetadata { metadata: md }
            .apply(&mut doc)
            .unwrap();
        assert_eq!(outline(&doc.defaults), Some((Color::BLACK, 0.2)));
        assert_eq!(doc.defaults.artistic_text.fill, Fill::Solid(Color::BLACK));
        assert_eq!(doc.defaults.paragraph_text.fill, red, "the user's own");
        // Back to CMYK; other metadata changes leave the defaults alone.
        let mut md = doc.metadata.clone();
        md.primary_color_mode = PrimaryColorMode::Cmyk;
        Command::SetMetadata { metadata: md }
            .apply(&mut doc)
            .unwrap();
        assert_eq!(outline(&doc.defaults), Some((k100, 0.2)));
        doc.defaults.graphic.stroke = Some(Stroke {
            color: Color::BLACK,
            ..Stroke::default()
        });
        let mut md = doc.metadata.clone();
        md.resolution_dpi += 1.0;
        Command::SetMetadata { metadata: md }
            .apply(&mut doc)
            .unwrap();
        assert_eq!(
            doc.defaults.graphic.stroke.as_ref().map(|k| k.color),
            Some(Color::BLACK)
        );
    }

    /// Only the untouched default black follows the colour mode; a black
    /// the user picked stays exactly as picked, and Reset makes the
    /// default black follow again (#1665).
    #[test]
    fn chosen_blacks_stay_as_chosen_when_the_mode_changes() {
        use crate::document::{DefaultKind, ObjectDefaults, PrimaryColorMode};
        use crate::Color;
        let k100 = PrimaryColorMode::Cmyk.black();
        let outline = |d: &ObjectDefaults| d.graphic.stroke.as_ref().map(|k| k.color);
        let set_mode = |doc: &mut Document, mode| {
            let mut md = doc.metadata.clone();
            md.primary_color_mode = mode;
            Command::SetMetadata { metadata: md }.apply(doc).unwrap();
        };
        let set = |doc: &mut Document, d: ObjectDefaults| {
            Command::SetObjectDefaults { defaults: d }
                .apply(doc)
                .unwrap();
        };

        // Untouched defaults follow both ways, a width change keeps that.
        let mut doc = Document::default();
        let mut d = doc.defaults.clone();
        if let Some(k) = d.graphic.stroke.as_mut() {
            k.width = 0.5;
        }
        set(&mut doc, d);
        set_mode(&mut doc, PrimaryColorMode::Rgb);
        assert_eq!(outline(&doc.defaults), Some(Color::BLACK));
        set_mode(&mut doc, PrimaryColorMode::Cmyk);
        assert_eq!(outline(&doc.defaults), Some(k100));

        // A CMYK black picked for the outline (even the same colour)
        // stays CMYK in RGB.
        let mut d = doc.defaults.clone();
        d.graphic.choose_outline(DefaultKind::Graphic);
        set(&mut doc, d);
        set_mode(&mut doc, PrimaryColorMode::Rgb);
        assert_eq!(outline(&doc.defaults), Some(k100));
        assert_eq!(
            doc.defaults.artistic_text.fill,
            Fill::Solid(Color::BLACK),
            "the untouched text black still follows"
        );

        // Reset: the defaults of the mode, following again.
        let mut d = doc.defaults.clone();
        d.graphic = ObjectDefaults::for_mode(PrimaryColorMode::Rgb).graphic;
        set(&mut doc, d);
        set_mode(&mut doc, PrimaryColorMode::Cmyk);
        assert_eq!(outline(&doc.defaults), Some(k100));

        // A colour changed by editing the defaults (the mark copied
        // along) is chosen: going red and back to RGB black keeps the
        // RGB black in CMYK.
        for c in [Color::rgb8(200, 0, 0), Color::BLACK] {
            let mut d = doc.defaults.clone();
            if let Some(k) = d.graphic.stroke.as_mut() {
                k.color = c;
            }
            set(&mut doc, d);
        }
        set_mode(&mut doc, PrimaryColorMode::Rgb);
        set_mode(&mut doc, PrimaryColorMode::Cmyk);
        assert_eq!(outline(&doc.defaults), Some(Color::BLACK));

        // The marks are saved with the drawing.
        let back = Document::from_json(&doc.to_json().unwrap()).unwrap();
        assert_eq!(back.defaults, doc.defaults);
    }

    /// Drawings saved before the mark: the stock black outline of
    /// graphics and black text follow, any other black is chosen.
    #[test]
    fn older_drawings_work_out_which_blacks_follow() {
        use crate::document::{ObjectDefaults, PrimaryColorMode};
        use crate::Color;
        let k100 = PrimaryColorMode::Cmyk.black();
        let mut doc = Document::default();
        doc.defaults.graphic.fill = Fill::Solid(k100);
        let mut json: serde_json::Value = serde_json::from_str(&doc.to_json().unwrap()).unwrap();
        for kind in ["graphic", "artistic_text", "paragraph_text"] {
            json["defaults"][kind]
                .as_object_mut()
                .unwrap()
                .remove("follow");
        }
        let mut old = Document::from_json(&json.to_string()).unwrap();
        assert!(old.defaults.graphic.follow.is_none());
        let mut md = old.metadata.clone();
        md.primary_color_mode = PrimaryColorMode::Rgb;
        Command::SetMetadata { metadata: md }
            .apply(&mut old)
            .unwrap();
        let d: &ObjectDefaults = &old.defaults;
        assert_eq!(
            d.graphic.stroke.as_ref().map(|k| k.color),
            Some(Color::BLACK)
        );
        assert_eq!(d.artistic_text.fill, Fill::Solid(Color::BLACK));
        assert_eq!(
            d.graphic.fill,
            Fill::Solid(k100),
            "not where the default black goes"
        );
    }

    #[test]
    fn new_objects_take_the_defaults_of_their_kind() {
        use crate::document::{DefaultKind, ObjectDefaults};
        let mut doc = Document::default();
        let mut defaults = ObjectDefaults::default();
        defaults.paragraph_text.fill = Fill::Solid(Color::rgb8(0, 128, 0));
        Command::SetObjectDefaults {
            defaults: defaults.clone(),
        }
        .apply(&mut doc)
        .unwrap();
        assert_eq!(
            doc.defaults.paragraph_text.fill,
            defaults.paragraph_text.fill
        );
        assert_eq!(doc.defaults.graphic, defaults.graphic);
        let mut s = rect(&mut doc, 0.0);
        s.fill = Fill::Solid(Color::BLACK);
        doc.defaults.apply_to(&mut s);
        assert_eq!(s.fill, Fill::None);
        assert_eq!(s.stroke.as_ref().map(|k| k.width), Some(0.2));
        let text = |frame| ShapeKind::Text {
            spans: Vec::new(),
            origin: crate::geometry::Point::ZERO,
            frame,
            align: Default::default(),
            para: Default::default(),
            on_path: None,
        };
        assert_eq!(DefaultKind::of(&text(None)), DefaultKind::ArtisticText);
        let mut p = Shape::new(crate::id::ShapeId(99), text(Some(Size::new(10.0, 10.0))));
        doc.defaults.apply_to(&mut p);
        assert_eq!(p.fill, Fill::Solid(Color::rgb8(0, 128, 0)));
        assert!(p.stroke.is_none());
        // Paragraph layout defaults reach paragraph text, not artistic text.
        doc.defaults.paragraph.columns = 3;
        doc.defaults.paragraph.tabs = vec![crate::document::TabStop::left(10.0)];
        let mut p = Shape::new(crate::id::ShapeId(98), text(Some(Size::new(10.0, 10.0))));
        doc.defaults.apply_to(&mut p);
        let mut a = Shape::new(crate::id::ShapeId(97), text(None));
        doc.defaults.apply_to(&mut a);
        let cols = |s: &Shape| match &s.kind {
            ShapeKind::Text { para, .. } => (para.columns, para.tabs.clone()),
            _ => (0, Vec::new()),
        };
        assert_eq!(cols(&p), (3, vec![crate::document::TabStop::left(10.0)]));
        assert_eq!(cols(&a), (1, Vec::new()));
        // Older files have none: the defaults of a new drawing.
        let mut json: serde_json::Value = serde_json::from_str(&doc.to_json().unwrap()).unwrap();
        json.as_object_mut().unwrap().remove("defaults");
        let old = Document::from_json(&json.to_string()).unwrap();
        assert_eq!(old.defaults, ObjectDefaults::default());
    }

    #[test]
    fn delete_unknown_shape_fails_cleanly() {
        let mut doc = Document::default();
        let err = Command::DeleteShapes {
            shapes: vec![ShapeId(999)],
        }
        .apply(&mut doc)
        .unwrap_err();
        assert!(matches!(err, Error::ShapeNotFound(_)));
    }

    #[test]
    fn a_master_layer_in_front_is_drawn_over_the_page_layers() {
        let mut doc = Document::default();
        for name in ["Back", "Front"] {
            Command::AddMasterLayer {
                name: name.into(),
                scope: MasterScope::All,
            }
            .apply(&mut doc)
            .unwrap();
        }
        let page = doc.pages[0].id;
        let own = doc.pages[0].layers[0].id;
        let front = doc.master[1].id;
        let order = |doc: &Document| -> Vec<String> {
            doc.layers_for_page(page)
                .unwrap()
                .iter()
                .map(|l| l.name.clone())
                .collect()
        };
        let page_layer = doc.pages[0].layers[0].name.clone();
        assert_eq!(order(&doc), ["Back", "Front", page_layer.as_str()]);
        Command::SetLayerInFront {
            layer: front,
            in_front: true,
        }
        .apply(&mut doc)
        .unwrap();
        assert_eq!(order(&doc), ["Back", page_layer.as_str(), "Front"]);
        // Kept in the file; older files have it behind.
        let back = Document::from_json(&doc.to_json().unwrap()).unwrap();
        assert!(back.master[1].in_front && !back.master[0].in_front);
        // Only master layers go in front.
        assert!(Command::SetLayerInFront {
            layer: own,
            in_front: true,
        }
        .apply(&mut doc)
        .is_err());
    }

    #[test]
    fn master_layers_reorder_and_delete_down_to_none() {
        let mut doc = Document::default();
        for name in ["Back", "Front"] {
            Command::AddMasterLayer {
                name: name.into(),
                scope: MasterScope::All,
            }
            .apply(&mut doc)
            .unwrap();
        }
        let names =
            |doc: &Document| -> Vec<String> { doc.master.iter().map(|l| l.name.clone()).collect() };
        let back = doc.master[0].id;
        Command::ReorderLayer {
            layer: back,
            index: 1,
        }
        .apply(&mut doc)
        .unwrap();
        assert_eq!(names(&doc), ["Front", "Back"]);
        for l in doc.master.iter().map(|l| l.id).collect::<Vec<_>>() {
            Command::DeleteLayer { layer: l }.apply(&mut doc).unwrap();
        }
        assert!(doc.master.is_empty());
        // A page keeps its last layer.
        assert_eq!(doc.pages[0].layers.len(), 1);
        let last = doc.pages[0].layers[0].id;
        let err = Command::DeleteLayer { layer: last }
            .apply(&mut doc)
            .unwrap_err();
        assert!(matches!(err, Error::LastLayer));
        let err = Command::DeleteLayer { layer: back }
            .apply(&mut doc)
            .unwrap_err();
        assert!(matches!(err, Error::LayerNotFound(_)));
    }

    /// A gradient turns and mirrors with its object, also inside a group,
    /// and so does a gradient transparency; a move or a scale leaves the
    /// fill as it was (#775).
    #[test]
    fn gradients_turn_and_mirror_with_their_object() {
        use crate::color::Color;
        use crate::geometry::{Point, Rect};
        use crate::style::{Fill, Fountain, FountainKind};
        let mut doc = Document::default();
        let page = doc.pages[0].id;
        let layer = doc.page(page).expect("page").layers[0].id;
        let fountain = Fountain::two(FountainKind::Linear, Color::WHITE, Color::BLACK, 0.0);
        let rect = |doc: &mut Document| {
            let mut s = Shape::new(
                doc.ids_mut().shape(),
                ShapeKind::Rect {
                    rect: Rect::new(10.0, 10.0, 50.0, 30.0),
                    radius: 0.0,
                    corners: None,
                },
            );
            s.fill = Fill::Fountain(fountain.clone());
            s
        };
        let a = rect(&mut doc);
        let a_id = a.id;
        let mut b = rect(&mut doc);
        let b_id = b.id;
        b.fill = Fill::None;
        b.effects.push(crate::live::Effect::Transparency {
            mask: Fill::Fountain(fountain.clone()),
            merge: crate::live::MergeMode::Normal,
            target: 2,
        });
        let child = rect(&mut doc);
        let child_id = child.id;
        let group = Shape::new(
            doc.ids_mut().shape(),
            ShapeKind::Group {
                children: vec![child],
            },
        );
        let group_id = group.id;
        let mut eng = crate::Engine::new(doc);
        for shape in [a, b, group] {
            eng.run(&Command::AddShape { layer, shape }).expect("added");
        }
        // The fill's value at the left and right middle of an object.
        let ends = |eng: &crate::Engine, id: ShapeId, mask: bool| {
            let s = eng.document().find_shape(id).expect("shape");
            let f = if mask {
                match s.effects.first() {
                    Some(crate::live::Effect::Transparency { mask, .. }) => mask.clone(),
                    _ => panic!("no transparency"),
                }
            } else {
                s.fill.clone()
            };
            let Fill::Fountain(f) = f else {
                panic!("not a fountain")
            };
            // A fill placed by its angle, as its nodes would place it.
            let b = s.bounds();
            let mut g = f.clone();
            g.handles = Some(f.handles.unwrap_or_else(|| f.default_handles(b)));
            let c = b.center();
            (
                g.param_at(b, Point::new(b.x0, c.y)).expect("left"),
                g.param_at(b, Point::new(b.x1, c.y)).expect("right"),
            )
        };
        let close =
            |x: (f64, f64), y: (f64, f64)| (x.0 - y.0).abs() < 1e-9 && (x.1 - y.1).abs() < 1e-9;
        let start = ends(&eng, a_id, false);
        assert!(close(start, (0.0, 1.0)), "{start:?}");
        // A move and a scale: nothing changes in the fill.
        let moved = Affine::translate((5.0, 7.0)) * Affine::scale_non_uniform(2.0, 0.5);
        let ids = vec![a_id, b_id, group_id];
        eng.run(&Command::TransformShapes {
            shapes: ids.clone(),
            transform: moved,
        })
        .expect("moved");
        let s = eng.document().find_shape(a_id).expect("a");
        assert_eq!(s.fill, Fill::Fountain(fountain.clone()));
        // Half a turn about each centre: the gradient runs right to left.
        let turn = |eng: &crate::Engine, id: ShapeId| {
            let c = eng
                .document()
                .find_shape(id)
                .expect("shape")
                .bounds()
                .center();
            Affine::translate(c.to_vec2())
                * Affine::rotate(std::f64::consts::PI)
                * Affine::translate(-c.to_vec2())
        };
        for id in [a_id, b_id, group_id] {
            let t = turn(&eng, id);
            eng.run(&Command::TransformShapes {
                shapes: vec![id],
                transform: t,
            })
            .expect("turned");
        }
        for (id, mask) in [(a_id, false), (b_id, true), (child_id, false)] {
            let e = ends(&eng, id, mask);
            assert!(close(e, (1.0, 0.0)), "{id:?} {e:?}");
        }
        // Still placed by its angle, now half a turn round, so the angle
        // field of Edit Fill keeps turning it.
        let Fill::Fountain(f) = &eng.document().find_shape(a_id).expect("a").fill else {
            panic!("fountain")
        };
        assert!(f.handles.is_none());
        assert!((f.angle.abs() - 180.0).abs() < 1e-9, "{}", f.angle);
        // A mirror brings it back; undo goes back to the turned fill.
        let c = eng
            .document()
            .find_shape(a_id)
            .expect("a")
            .bounds()
            .center();
        let mirror = Affine::translate((c.x, 0.0))
            * Affine::scale_non_uniform(-1.0, 1.0)
            * Affine::translate((-c.x, 0.0));
        eng.run(&Command::TransformShapes {
            shapes: vec![a_id],
            transform: mirror,
        })
        .expect("mirrored");
        assert!(close(ends(&eng, a_id, false), (0.0, 1.0)));
        eng.undo().expect("undo");
        assert!(close(ends(&eng, a_id, false), (1.0, 0.0)));
        // A quarter turn: the gradient runs up or down, the same at the
        // left and the right.
        let c = eng
            .document()
            .find_shape(a_id)
            .expect("a")
            .bounds()
            .center();
        let quarter = Affine::translate(c.to_vec2())
            * Affine::rotate(std::f64::consts::FRAC_PI_2)
            * Affine::translate(-c.to_vec2());
        eng.run(&Command::TransformShapes {
            shapes: vec![a_id],
            transform: quarter,
        })
        .expect("quarter");
        let (l, r) = ends(&eng, a_id, false);
        assert!((l - r).abs() < 1e-9, "{l} {r}");
        // A turn of 30 degrees: the box changes shape, so the nodes are
        // placed freely, the gradient keeping its run across the object.
        let s = eng.document().find_shape(a_id).expect("a");
        let c = s.bounds().center();
        let Fill::Fountain(before) = s.fill.clone() else {
            panic!("fountain")
        };
        let b0 = s.bounds();
        let mut g = before.clone();
        g.handles = Some(before.handles.unwrap_or_else(|| before.default_handles(b0)));
        let p0 = Point::new(b0.x0 + 3.0, b0.y0 + 5.0);
        let t0 = g.param_at(b0, p0).expect("before");
        let thirty = Affine::translate(c.to_vec2())
            * Affine::rotate(30f64.to_radians())
            * Affine::translate(-c.to_vec2());
        eng.run(&Command::TransformShapes {
            shapes: vec![a_id],
            transform: thirty,
        })
        .expect("thirty");
        let s = eng.document().find_shape(a_id).expect("a");
        let Fill::Fountain(f) = &s.fill else {
            panic!("fountain")
        };
        assert!(f.handles.is_some());
        let t1 = f.param_at(s.bounds(), thirty * p0).expect("after");
        assert!((t0 - t1).abs() < 1e-9, "{t0} {t1}");
    }

    /// Replace Objects swaps each object where it stands: the order among
    /// its neighbours, on the layer and inside a group, stays; one undo
    /// puts the old objects back; an id that is not there is refused.
    #[test]
    fn replace_shapes_keep_the_place_and_the_order() {
        use crate::document::ShapeKind;
        let rect = |id: u64, x: f64| {
            Shape::new(
                ShapeId(id),
                ShapeKind::Rect {
                    rect: Rect::new(x, 0.0, x + 5.0, 5.0),
                    radius: 0.0,
                    corners: None,
                },
            )
        };
        let mut e = crate::Engine::default();
        let layer = e.document().pages[0].layers[0].id;
        for id in [1, 2, 3] {
            e.run(&Command::AddShape {
                layer,
                shape: rect(id, id as f64 * 10.0),
            })
            .unwrap();
        }
        let group = Shape::new(
            ShapeId(4),
            ShapeKind::Group {
                children: vec![rect(5, 0.0), rect(6, 10.0)],
            },
        );
        e.run(&Command::AddShape { layer, shape: group }).unwrap();
        let order = |e: &crate::Engine| -> Vec<u64> {
            e.document().pages[0].layers[0]
                .shapes
                .iter()
                .map(|s| s.id.raw())
                .collect()
        };
        assert_eq!(order(&e), vec![1, 2, 3, 4]);
        // The middle object and the group's second child swap in place.
        e.run(&Command::ReplaceShapes {
            replacements: vec![(ShapeId(2), rect(20, 20.0)), (ShapeId(6), rect(60, 10.0))],
        })
        .unwrap();
        assert_eq!(order(&e), vec![1, 20, 3, 4], "the layer order stays");
        let g = e.document().find_shape(ShapeId(4)).unwrap();
        let ShapeKind::Group { children } = &g.kind else {
            panic!("group")
        };
        assert_eq!(
            children.iter().map(|c| c.id.raw()).collect::<Vec<_>>(),
            vec![5, 60],
            "the group order stays"
        );
        assert!(
            (children[1].bounds().x0 - 10.0).abs() < 1e-9,
            "the new child keeps the place"
        );
        e.undo();
        assert_eq!(order(&e), vec![1, 2, 3, 4]);
        assert!(e
            .run(&Command::ReplaceShapes {
                replacements: vec![(ShapeId(99), rect(99, 0.0))],
            })
            .is_err());
        assert_eq!(order(&e), vec![1, 2, 3, 4]);
    }

    /// Rename Symbol changes the name, keeps the instances, and one undo
    /// puts the old name back; an index that is not there is refused.
    #[test]
    fn renaming_a_symbol_keeps_its_instances() {
        use crate::document::{ShapeKind, Symbol};
        let mut e = crate::Engine::default();
        let layer = e.document().pages[0].layers[0].id;
        e.run(&Command::AddSymbol {
            symbol: Symbol {
                name: "Old".into(),
                shape: Shape::new(
                    ShapeId(0),
                    ShapeKind::Rect {
                        rect: Rect::new(0.0, 0.0, 5.0, 5.0),
                        radius: 0.0,
                        corners: None,
                    },
                ),
            },
        })
        .unwrap();
        let id = e.new_shape_id();
        let mut inst = Shape::new(id, ShapeKind::SymbolInstance { index: 0 });
        inst.transform = Affine::translate((10.0, 10.0));
        e.run(&Command::AddShape { layer, shape: inst }).unwrap();
        e.run(&Command::SetSymbolName {
            index: 0,
            name: "New".into(),
        })
        .unwrap();
        assert_eq!(e.document().symbols[0].name, "New");
        assert!(matches!(
            e.document().find_shape(id).unwrap().kind,
            ShapeKind::SymbolInstance { index: 0 }
        ));
        e.undo();
        assert_eq!(e.document().symbols[0].name, "Old");
        assert!(e
            .run(&Command::SetSymbolName {
                index: 5,
                name: "X".into(),
            })
            .is_err());
    }

    /// Replace Symbol merges one symbol into another: every instance,
    /// nested in a group or inside another definition, follows; the source
    /// goes and the indices after it shift; one undo brings it all back.
    /// A merge into itself, or into a symbol that draws the source, is
    /// refused.
    #[test]
    fn merging_symbols_remaps_instances_and_shifts_indices() {
        use crate::document::{ShapeKind, Symbol};
        let rect = |w: f64| {
            Shape::new(
                ShapeId(0),
                ShapeKind::Rect {
                    rect: Rect::new(0.0, 0.0, w, 5.0),
                    radius: 0.0,
                    corners: None,
                },
            )
        };
        let instance = |id: u64, index: usize| {
            Shape::new(ShapeId(id), ShapeKind::SymbolInstance { index })
        };
        let mut e = crate::Engine::default();
        let layer = e.document().pages[0].layers[0].id;
        for (name, w) in [("A", 10.0), ("B", 20.0), ("C", 30.0)] {
            e.run(&Command::AddSymbol {
                symbol: Symbol {
                    name: name.into(),
                    shape: rect(w),
                },
            })
            .unwrap();
        }
        // C's definition draws an instance of A: merging A into C cycles.
        let c_def = Shape::new(
            ShapeId(0),
            ShapeKind::Group {
                children: vec![rect(30.0), instance(0, 0)],
            },
        );
        e.run(&Command::SetSymbolShape {
            index: 2,
            shape: c_def,
        })
        .unwrap();
        e.run(&Command::AddShape {
            layer,
            shape: instance(1, 0),
        })
        .unwrap();
        e.run(&Command::AddShape {
            layer,
            shape: instance(2, 2),
        })
        .unwrap();
        let nested = Shape::new(
            ShapeId(3),
            ShapeKind::Group {
                children: vec![instance(4, 0)],
            },
        );
        e.run(&Command::AddShape { layer, shape: nested }).unwrap();
        let index_of = |e: &crate::Engine, id: u64| -> usize {
            let s = e.document().find_shape(ShapeId(id)).unwrap();
            let ShapeKind::SymbolInstance { index } = s.kind else {
                panic!("instance")
            };
            index
        };
        // Into itself and into C (which draws A) are refused.
        assert!(e.run(&Command::MergeSymbols { from: 0, to: 0 }).is_err());
        assert!(e.run(&Command::MergeSymbols { from: 0, to: 2 }).is_err());
        assert_eq!(e.document().symbols.len(), 3);
        // A into B: the instances follow, C shifts down a place.
        e.run(&Command::MergeSymbols { from: 0, to: 1 }).unwrap();
        let names: Vec<&str> = e.document().symbols.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["B", "C"]);
        assert_eq!(index_of(&e, 1), 0, "the plain instance follows B");
        assert_eq!(index_of(&e, 4), 0, "the nested instance follows B");
        assert_eq!(index_of(&e, 2), 1, "C shifted down a place");
        let c = &e.document().symbols[1].shape;
        let ShapeKind::Group { children } = &c.kind else {
            panic!("group")
        };
        let ShapeKind::SymbolInstance { index } = children[1].kind else {
            panic!("instance")
        };
        assert_eq!(index, 0, "the instance inside C's definition follows too");
        e.undo();
        let names: Vec<&str> = e.document().symbols.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["A", "B", "C"]);
        assert_eq!(index_of(&e, 1), 0);
        assert_eq!(index_of(&e, 2), 2);
        assert_eq!(index_of(&e, 4), 0);
    }

    /// Edit Symbol (#1980): a new definition shows in every instance at
    /// once, keeps the symbol's name, and one undo puts the old objects
    /// back. A definition drawing the symbol itself, or a symbol that is
    /// not there, changes nothing.
    #[test]
    fn editing_a_symbol_updates_every_instance_and_undoes() {
        use crate::document::{ShapeKind, Symbol};
        let rect = |w: f64| {
            Shape::new(
                ShapeId(0),
                ShapeKind::Rect {
                    rect: Rect::new(0.0, 0.0, w, 5.0),
                    radius: 0.0,
                    corners: None,
                },
            )
        };
        let instance = |index: usize| Shape::new(ShapeId(0), ShapeKind::SymbolInstance { index });
        let mut e = crate::Engine::default();
        let layer = e.document().pages[0].layers[0].id;
        e.run(&Command::AddSymbol {
            symbol: Symbol {
                name: "Logo".into(),
                shape: rect(10.0),
            },
        })
        .unwrap();
        let mut ids = Vec::new();
        for x in [0.0, 50.0] {
            let id = e.new_shape_id();
            let mut inst = instance(0);
            inst.id = id;
            inst.transform = Affine::translate((x, 20.0));
            e.run(&Command::AddShape { layer, shape: inst }).unwrap();
            ids.push(id);
        }
        let widths = |e: &crate::Engine| -> Vec<f64> {
            ids.iter()
                .map(|id| {
                    let s = e.document().find_shape(*id).unwrap();
                    let parts = s.expand(&e.document().symbols);
                    assert_eq!(parts.len(), 1);
                    parts[0].bounds().width()
                })
                .collect()
        };
        assert_eq!(widths(&e), vec![10.0, 10.0]);
        e.run(&Command::SetSymbolShape {
            index: 0,
            shape: rect(30.0),
        })
        .unwrap();
        assert_eq!(e.undo_label(), Some("Edit Symbol"));
        assert_eq!(widths(&e), vec![30.0, 30.0]);
        assert_eq!(e.document().symbols[0].name, "Logo");
        e.undo().unwrap();
        assert_eq!(widths(&e), vec![10.0, 10.0]);
        e.redo().unwrap();
        assert_eq!(widths(&e), vec![30.0, 30.0]);

        // An instance of the symbol inside its own definition, directly
        // or through another symbol, is refused.
        let mut own = Shape::new(
            ShapeId(0),
            ShapeKind::Group {
                children: vec![rect(4.0), instance(0)],
            },
        );
        own.fill = Fill::None;
        assert!(matches!(
            e.run(&Command::SetSymbolShape {
                index: 0,
                shape: own
            }),
            Err(Error::SymbolCycle(0))
        ));
        e.run(&Command::AddSymbol {
            symbol: Symbol {
                name: "Holder".into(),
                shape: instance(0),
            },
        })
        .unwrap();
        assert!(matches!(
            e.run(&Command::SetSymbolShape {
                index: 0,
                shape: instance(1)
            }),
            Err(Error::SymbolCycle(0))
        ));
        assert!(matches!(
            e.run(&Command::SetSymbolShape {
                index: 7,
                shape: rect(1.0)
            }),
            Err(Error::SymbolNotFound(7))
        ));
        assert_eq!(widths(&e), vec![30.0, 30.0]);
    }
}
