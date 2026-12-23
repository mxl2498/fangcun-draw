//! The toolbox: 18 groups, one button per group, each group a flyout of
//! related tools. Shortcuts can be changed in Options > Shortcuts.

use egui::Key;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tool {
    // Pick group
    Pick,
    FreeformPick,
    FreeTransform,
    // Edit shape group
    Shape,
    Smooth,
    Smear,
    Twirl,
    AttractRepel,
    Smudge,
    Roughen,
    VariableOutline,
    Join,
    // Crop group
    Crop,
    Knife,
    SegmentDelete,
    Eraser,
    ShapeBuilder,
    // Zoom group
    Zoom,
    Pan,
    // Curve group
    Freehand,
    TwoPointLine,
    Bezier,
    Pen,
    BSpline,
    CurvaturePen,
    Polyline,
    ThreePointCurve,
    // Drawing group
    BrushStrokes,
    PainterlyBrush,
    ShapeRecognition,
    Sketch,
    // Rectangle group
    Rectangle,
    ThreePointRectangle,
    // Ellipse group
    Ellipse,
    ThreePointEllipse,
    // Shape group
    Polygon,
    Star,
    Spiral,
    CommonShapes,
    ActionLines,
    Balloon,
    GraphPaper,
    ShapeGenerator,
    // Text group
    Text,
    Table,
    // Dimension group
    ParallelDimension,
    HorizontalVerticalDimension,
    AngularDimension,
    SegmentDimension,
    Callout,
    // Connector group
    Connector,
    RightAngleConnector,
    RoundedConnector,
    AnchorEditing,
    // Effect group
    DropShadow,
    InnerShadow,
    Contour,
    Blend,
    Distort,
    Envelope,
    Extrude,
    BlockShadow,
    // Transparency: the gradient drag, and a click making the whole
    // object evenly transparent (the same tool in its Uniform way).
    Transparency,
    UniformTransparency,
    // Eyedropper group
    ColorEyedropper,
    AttributesEyedropper,
    // Fill group
    InteractiveFill,
    AreaFill,
    MeshFill,
    // Outline group (hidden by default)
    OutlinePen,
    OutlineColor,
}

pub struct ToolGroup {
    pub tools: &'static [Tool],
    /// Hidden from the toolbox unless enabled in Options (the Outline flyout).
    pub hidden: bool,
}

/// Toolbox order, top to bottom, exactly.
pub const GROUPS: &[ToolGroup] = &[
    ToolGroup {
        tools: &[Tool::Pick, Tool::FreeformPick, Tool::FreeTransform],
        hidden: false,
    },
    ToolGroup {
        tools: &[
            Tool::Shape,
            Tool::Join,
            Tool::Smooth,
            Tool::Smear,
            Tool::Twirl,
            Tool::AttractRepel,
            Tool::Smudge,
            Tool::Roughen,
        ],
        hidden: false,
    },
    ToolGroup {
        tools: &[
            Tool::Crop,
            Tool::Knife,
            Tool::SegmentDelete,
            Tool::Eraser,
            Tool::ShapeBuilder,
        ],
        hidden: false,
    },
    ToolGroup {
        tools: &[Tool::Zoom, Tool::Pan],
        hidden: false,
    },
    ToolGroup {
        tools: &[
            Tool::Freehand,
            Tool::TwoPointLine,
            Tool::Bezier,
            Tool::Pen,
            Tool::BSpline,
            Tool::CurvaturePen,
            Tool::Polyline,
            Tool::ThreePointCurve,
        ],
        hidden: false,
    },
    ToolGroup {
        tools: &[
            Tool::BrushStrokes,
            Tool::PainterlyBrush,
            Tool::ShapeRecognition,
            Tool::Sketch,
        ],
        hidden: false,
    },
    // The Variable Outline tool has a button of its own, under the brush
    // tools.
    ToolGroup {
        tools: &[Tool::VariableOutline],
        hidden: false,
    },
    ToolGroup {
        tools: &[Tool::Rectangle, Tool::ThreePointRectangle],
        hidden: false,
    },
    ToolGroup {
        tools: &[Tool::Ellipse, Tool::ThreePointEllipse],
        hidden: false,
    },
    ToolGroup {
        tools: &[
            Tool::Polygon,
            Tool::Star,
            Tool::Spiral,
            Tool::CommonShapes,
            Tool::ActionLines,
            Tool::Balloon,
            Tool::GraphPaper,
            Tool::ShapeGenerator,
        ],
        hidden: false,
    },
    ToolGroup {
        tools: &[Tool::Text, Tool::Table],
        hidden: false,
    },
    ToolGroup {
        tools: &[
            Tool::ParallelDimension,
            Tool::HorizontalVerticalDimension,
            Tool::AngularDimension,
            Tool::SegmentDimension,
            Tool::Callout,
        ],
        hidden: false,
    },
    ToolGroup {
        tools: &[
            Tool::Connector,
            Tool::RightAngleConnector,
            Tool::RoundedConnector,
            Tool::AnchorEditing,
        ],
        hidden: false,
    },
    ToolGroup {
        tools: &[
            Tool::DropShadow,
            Tool::InnerShadow,
            Tool::Contour,
            Tool::Blend,
            Tool::Distort,
            Tool::Envelope,
            Tool::Extrude,
            Tool::BlockShadow,
        ],
        hidden: false,
    },
    ToolGroup {
        tools: &[Tool::UniformTransparency, Tool::Transparency],
        hidden: false,
    },
    ToolGroup {
        tools: &[Tool::ColorEyedropper, Tool::AttributesEyedropper],
        hidden: false,
    },
    ToolGroup {
        tools: &[Tool::InteractiveFill, Tool::AreaFill, Tool::MeshFill],
        hidden: false,
    },
    ToolGroup {
        tools: &[Tool::OutlinePen, Tool::OutlineColor],
        hidden: true,
    },
];

impl Tool {
    pub const ALL: [Tool; 71] = [
        Tool::Pick,
        Tool::FreeformPick,
        Tool::FreeTransform,
        Tool::Shape,
        Tool::Smooth,
        Tool::Smear,
        Tool::Twirl,
        Tool::AttractRepel,
        Tool::Smudge,
        Tool::Roughen,
        Tool::VariableOutline,
        Tool::Join,
        Tool::Crop,
        Tool::Knife,
        Tool::SegmentDelete,
        Tool::Eraser,
        Tool::ShapeBuilder,
        Tool::Zoom,
        Tool::Pan,
        Tool::Freehand,
        Tool::TwoPointLine,
        Tool::Bezier,
        Tool::Pen,
        Tool::BSpline,
        Tool::CurvaturePen,
        Tool::Polyline,
        Tool::ThreePointCurve,
        Tool::BrushStrokes,
        Tool::PainterlyBrush,
        Tool::ShapeRecognition,
        Tool::Sketch,
        Tool::Rectangle,
        Tool::ThreePointRectangle,
        Tool::Ellipse,
        Tool::ThreePointEllipse,
        Tool::Polygon,
        Tool::Star,
        Tool::Spiral,
        Tool::CommonShapes,
        Tool::ActionLines,
        Tool::Balloon,
        Tool::GraphPaper,
        Tool::ShapeGenerator,
        Tool::Text,
        Tool::Table,
        Tool::ParallelDimension,
        Tool::HorizontalVerticalDimension,
        Tool::AngularDimension,
        Tool::SegmentDimension,
        Tool::Callout,
        Tool::Connector,
        Tool::RightAngleConnector,
        Tool::RoundedConnector,
        Tool::AnchorEditing,
        Tool::DropShadow,
        Tool::InnerShadow,
        Tool::Contour,
        Tool::Blend,
        Tool::Distort,
        Tool::Envelope,
        Tool::Extrude,
        Tool::BlockShadow,
        Tool::Transparency,
        Tool::UniformTransparency,
        Tool::ColorEyedropper,
        Tool::AttributesEyedropper,
        Tool::InteractiveFill,
        Tool::AreaFill,
        Tool::MeshFill,
        Tool::OutlinePen,
        Tool::OutlineColor,
    ];

    /// Stable identifier (settings, scripts, i18n key suffix).
    pub fn id(self) -> &'static str {
        match self {
            Tool::Pick => "pick",
            Tool::FreeformPick => "freehand_pick",
            Tool::FreeTransform => "free_transform",
            Tool::Shape => "shape",
            Tool::Smooth => "smooth",
            Tool::Smear => "smear",
            Tool::Twirl => "twirl",
            Tool::AttractRepel => "attract_repel",
            Tool::Smudge => "smudge",
            Tool::Roughen => "roughen",
            Tool::VariableOutline => "variable_outline",
            Tool::Join => "join",
            Tool::Crop => "crop",
            Tool::Knife => "knife",
            Tool::SegmentDelete => "segment_delete",
            Tool::Eraser => "eraser",
            Tool::ShapeBuilder => "shape_builder",
            Tool::Zoom => "zoom",
            Tool::Pan => "pan",
            Tool::Freehand => "freehand",
            Tool::TwoPointLine => "two_point_line",
            Tool::Bezier => "bezier",
            Tool::Pen => "pen",
            Tool::BSpline => "bspline",
            Tool::CurvaturePen => "curvature_pen",
            Tool::Polyline => "polyline",
            Tool::ThreePointCurve => "three_point_curve",
            Tool::BrushStrokes => "brush_strokes",
            Tool::PainterlyBrush => "painterly_brush",
            Tool::ShapeRecognition => "shape_recognition",
            Tool::Sketch => "sketch",
            Tool::Rectangle => "rectangle",
            Tool::ThreePointRectangle => "three_point_rectangle",
            Tool::Ellipse => "ellipse",
            Tool::ThreePointEllipse => "three_point_ellipse",
            Tool::Polygon => "polygon",
            Tool::Star => "star",
            Tool::Spiral => "spiral",
            Tool::CommonShapes => "common_shapes",
            Tool::ActionLines => "action_lines",
            Tool::Balloon => "balloon",
            Tool::GraphPaper => "graph_paper",
            Tool::ShapeGenerator => "shape_generator",
            Tool::Text => "text",
            Tool::Table => "table",
            Tool::ParallelDimension => "parallel_dimension",
            Tool::HorizontalVerticalDimension => "hv_dimension",
            Tool::AngularDimension => "angular_dimension",
            Tool::SegmentDimension => "segment_dimension",
            Tool::Callout => "callout",
            Tool::Connector => "connector",
            Tool::RightAngleConnector => "right_angle_connector",
            Tool::RoundedConnector => "rounded_connector",
            Tool::AnchorEditing => "anchor_editing",
            Tool::DropShadow => "drop_shadow",
            Tool::InnerShadow => "inner_shadow",
            Tool::Contour => "contour",
            Tool::Blend => "blend",
            Tool::Distort => "distort",
            Tool::Envelope => "envelope",
            Tool::Extrude => "extrude",
            Tool::BlockShadow => "block_shadow",
            Tool::Transparency => "transparency",
            Tool::UniformTransparency => "uniform_transparency",
            Tool::ColorEyedropper => "color_eyedropper",
            Tool::AttributesEyedropper => "attributes_eyedropper",
            Tool::InteractiveFill => "interactive_fill",
            Tool::AreaFill => "area_fill",
            Tool::MeshFill => "mesh_fill",
            Tool::OutlinePen => "outline_pen",
            Tool::OutlineColor => "outline_color",
        }
    }

    /// Translated display name.
    pub fn name(self) -> String {
        crate::i18n::tr(&format!("tool.{}", self.id()))
    }

    /// The default shortcut, if any.
    pub fn shortcut(self) -> Option<&'static str> {
        Some(match self {
            Tool::Pick => "Space",
            Tool::Shape => "F10",
            Tool::Zoom => "Z",
            Tool::Pan => "H",
            Tool::Freehand => "F5",
            Tool::Rectangle => "F6",
            Tool::Ellipse => "F7",
            Tool::Polygon => "Y",
            Tool::Text => "F8",
            Tool::InteractiveFill => "G",
            Tool::MeshFill => "M",
            Tool::Eraser => "X",
            Tool::Spiral => "A",
            Tool::GraphPaper => "D",
            Tool::Smear => "W",
            Tool::Smudge => "V",
            Tool::Roughen => "E",
            Tool::ShapeRecognition => "Shift+S",
            Tool::Sketch => "S",
            Tool::BrushStrokes => "I",
            Tool::OutlinePen => "F12",
            Tool::OutlineColor => "Shift+F12",
            // Quick colour capture (#5049).
            Tool::ColorEyedropper => "Shift+I",
            _ => return None,
        })
    }

    /// Parse a shortcut label like "Shift+F12" into (key, shift).
    pub fn parse_shortcut(label: &str) -> Option<(Key, bool)> {
        let shift = label.to_lowercase().contains("shift+");
        let key = label.rsplit('+').next()?.trim();
        let k = match key.to_ascii_uppercase().as_str() {
            "SPACE" => Key::Space,
            "ENTER" | "RETURN" => Key::Enter,
            "HOME" => Key::Home,
            "END" => Key::End,
            "PGUP" | "PAGEUP" => Key::PageUp,
            "PGDN" | "PAGEDOWN" => Key::PageDown,
            "F1" => Key::F1,
            "F2" => Key::F2,
            "F3" => Key::F3,
            "F4" => Key::F4,
            "F5" => Key::F5,
            "F6" => Key::F6,
            "F7" => Key::F7,
            "F8" => Key::F8,
            "F9" => Key::F9,
            "F10" => Key::F10,
            "F11" => Key::F11,
            "F12" => Key::F12,
            "A" => Key::A,
            "B" => Key::B,
            "C" => Key::C,
            "D" => Key::D,
            "E" => Key::E,
            "F" => Key::F,
            "G" => Key::G,
            "H" => Key::H,
            "I" => Key::I,
            "J" => Key::J,
            "K" => Key::K,
            "L" => Key::L,
            "M" => Key::M,
            "N" => Key::N,
            "O" => Key::O,
            "P" => Key::P,
            "Q" => Key::Q,
            "R" => Key::R,
            "S" => Key::S,
            "T" => Key::T,
            "U" => Key::U,
            "V" => Key::V,
            "W" => Key::W,
            "X" => Key::X,
            "Y" => Key::Y,
            "Z" => Key::Z,
            _ => return None,
        };
        Some((k, shift))
    }

    /// Tools whose click on its own had no job: with these a click on an
    /// object selects it (Shift adds or takes it away, Ctrl reaches into
    /// groups) and a click on empty space lets go of the selection, while
    /// a drag still does the tool's work. Tools whose click already does
    /// something (placing points, the caret, a fill, a cut point, a zoom
    /// step) are not in the list.
    pub fn click_selects(self) -> bool {
        self.is_box_tool()
            || matches!(
                self,
                Tool::Spiral
                    | Tool::CommonShapes
                    | Tool::Knife
                    | Tool::BrushStrokes
                    | Tool::Connector
                    | Tool::RightAngleConnector
                    | Tool::RoundedConnector
                    | Tool::Blend
                    | Tool::BlockShadow
                    | Tool::InnerShadow
                    | Tool::ShapeRecognition
                    | Tool::Sketch
                    | Tool::Smooth
                    | Tool::Smear
                    | Tool::Twirl
                    | Tool::AttractRepel
                    | Tool::Smudge
                    | Tool::Roughen
            )
    }

    /// The shaping brushes, which work with a round nib: Smooth, Smear,
    /// Twirl, Attract and Repel, Smudge and Roughen. Shift+drag and the
    /// wheel size their nib (see `brushes.rs`).
    pub fn is_shaping_brush(self) -> bool {
        matches!(
            self,
            Tool::Smooth
                | Tool::Smear
                | Tool::Twirl
                | Tool::AttractRepel
                | Tool::Smudge
                | Tool::Roughen
        )
    }

    /// Tools that draw by dragging a bounding box.
    pub fn is_box_tool(self) -> bool {
        matches!(
            self,
            Tool::Rectangle
                | Tool::Ellipse
                | Tool::Polygon
                | Tool::Star
                | Tool::GraphPaper
                | Tool::ShapeGenerator
                | Tool::ActionLines
                | Tool::Balloon
        )
    }

    /// Drawing tools whose drag from a handle of the selection resizes it
    /// instead of starting a new shape (the handles show right after a
    /// shape is drawn). The Text tool too, so a text just typed or a
    /// frame just drawn resizes without going to the Pick tool (#3258).
    pub fn resizes_by_handles(self) -> bool {
        self.is_box_tool()
            || matches!(
                self,
                Tool::ThreePointRectangle
                    | Tool::ThreePointEllipse
                    | Tool::Spiral
                    | Tool::CommonShapes
                    | Tool::Text
            )
    }

    /// Tools that are listed but not implemented yet (shown greyed).
    pub fn implemented(self) -> bool {
        true
    }
}
