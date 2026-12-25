//! tracedraw-core: the pure-data heart of TraceDraw.
//!
//! Everything in this crate is independent of any UI or file format.
//! The UI, the CLI and the importers all talk to the engine through
//! [`Command`]s applied to a [`Document`] via an [`Engine`].
//!
//! Units: all geometry is stored in millimetres, with the origin at the
//! bottom-left corner of the page and the Y axis pointing up. Renderers flip to screen space as needed.

#![allow(clippy::should_implement_trait)]
pub mod alpha_outline;
pub mod bitmap_warp;
pub mod bytes;
pub mod color;
pub mod color_convert;
pub mod command;
pub mod data_format;
pub mod corner_cut;
pub mod distort;
pub mod document;
pub mod effect_scale;
pub mod effects;
pub mod engine;
pub mod envelope;
pub mod extrude;
pub mod extrude3d;
pub mod find;
pub mod finite;
pub mod fit;
pub mod geometry;
pub mod icc;
pub mod id;
pub mod file_preview;
pub mod jpeg_source;
pub mod join;
pub mod linked_text;
pub mod live;
pub mod live_paint;
pub mod nodes;
pub mod outline_fx;
pub mod page_range;
pub mod painterly;
pub mod paragraphs;
pub mod parallel;
pub mod patch;
pub mod path_pattern;
pub mod picture_inks;
pub mod png_repair;
mod press;
pub mod procedural;
pub mod rough;
pub mod recolor;
pub mod scale_grid;
pub mod select_same;
pub mod shadow;
pub mod shaping;
pub mod spreads;
pub mod style;
pub mod surface_map;
pub mod symbols;
pub mod table;
pub mod text_flow;
pub mod text_path;
pub mod tiles;
pub mod toc;
pub mod workers;

pub use bytes::SharedBytes;
pub use color::Color;
pub use command::Command;
pub use document::{
    bullet_numbers, default_tab_step, merge_equal_spans, normalized_tabs, set_default_tab_step,
    spans_apply, spans_char_count, spans_delete, spans_insert, spans_text, split_spans_at,
    Baseline, BitmapEffect, BitmapFxStack, BulletStyle, ColorStyle, CornerKind, Corners,
    DefaultKind, DefaultProperties, Document, DocumentFont, DocumentProfile, EllipseArc,
    FollowBlack, FontVariation, Layer, LeadingUnit, LineStyle, UnderlineAdjust, MasterScope, Metadata, Numbering,
    ObjectDefaults, ObjectStyle, Page, ParagraphStyle, PathTextOrientation, PathTextVertical,
    EmbeddedFile, QrCode, QrEc, QrEyeStyle, QrFrame, QrKind, QrLogo, QrModuleStyle, QrSymbol, Shadow, Shape, ShapeKind, StyleParts, StyleText, Symbol, TabKind, TabStop, Table,
    TableCell, TextAlign, TextDirection, Kashida, Digits, TextOnPath, CurvePreset, TextPosition, TextSpan, TimeTracker,
    TrackedTask, VerticalAlign, VerticalColumns, DEFAULT_TAB_STEP,
};
pub use document::{BulletPart, CommonShapeParams, LiveArea, MasterPage, MAX_LIST_LEVEL};
pub use engine::Engine;
pub use geometry::{Affine, BezPath, Point, Rect, Size, Vec2};
pub use icc::{Intent as RenderingIntent, Profile as IccProfile, Transform as IccTransform};
pub use id::{LayerId, PageId, ShapeId};
pub use page_range::PageRanges;
pub use paragraphs::ParagraphFormat;
pub use style::{
    arrowhead_paths, arrowhead_stroke_path, Arrowhead, ArrowheadPlacement, ColorBlend, Fill,
    Fountain, FountainKind, FountainRepeat, LineCap, LineJoin, Mesh, MeshHandle, MeshNode,
    OutlinePosition, Pattern, PatternTile, Procedural, ProceduralParam, ProceduralParams,
    ProceduralPattern, Stop, Stroke, Texture, TextureKind, WidthNode,
};
pub use table::{
    BorderSet, CellBorders, CellMargins, CellSide, EdgeBorder, RoundCorners, TableHit, TableRounding,
};
pub use text_flow::{TextWrap, WrapMode, WrapSide};

/// Forget every picture and outline the core keeps between frames (when
/// the last drawing closes, so the memory goes back, #5513).
pub fn forget_kept() {
    alpha_outline::forget_kept();
    bitmap_warp::forget_kept();
    live::forget_kept_cast();
    shaping::forget_kept_bands();
}

/// Convenience result type for the core crate.
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("page not found: {0:?}")]
    PageNotFound(PageId),
    #[error("layer not found: {0:?}")]
    LayerNotFound(LayerId),
    #[error("shape not found: {0:?}")]
    ShapeNotFound(ShapeId),
    #[error("cannot delete the last page")]
    LastPage,
    #[error("cannot delete the last layer of a page")]
    LastLayer,
    #[error("page range must include at least one positive page number")]
    InvalidPageRange,
    #[error("page width and height must be finite and positive")]
    InvalidPageSize,
    #[error("nothing to undo")]
    NothingToUndo,
    #[error("nothing to redo")]
    NothingToRedo,
    #[error("object style not found: {0}")]
    StyleNotFound(u32),
    #[error("selection group {0} is not 0 to 9")]
    SelectionGroup(u8),
    #[error("object {0:?} is not a clip frame")]
    NotClipFrame(ShapeId),
    #[error("object {0:?} is not a group")]
    NotGroup(ShapeId),
    #[error("object {0:?} is not a bitmap")]
    NotBitmap(ShapeId),
    #[error("object {0:?} is not a text")]
    NotText(ShapeId),
    #[error("a B-spline needs two finite control points or more")]
    BadSpline,
    #[error("a shape needs a finite outline and settings on a curve")]
    BadShape,
    #[error("selection size tolerance must be finite and non-negative")]
    BadSelectionTolerance,
    #[error("a selection query must run on its own, outside a document edit batch")]
    SelectionQueryInBatch,
    #[error("symbol {0} not found")]
    SymbolNotFound(usize),
    #[error("master page {0:?}: no such master page, or the name is taken or empty")]
    MasterPage(String),
    #[error("symbol {0} cannot hold an instance of itself")]
    SymbolCycle(usize),
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),
}
