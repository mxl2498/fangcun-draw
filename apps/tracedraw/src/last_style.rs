//! New objects in the look of the object selected last (#5665), and
//! Enter opening the Options page of the tool in use (#5667). Both are
//! options on Options > Edit, off at first.

use crate::app::App;
use crate::tools::Tool;
use crate::ui::options::OptionsPage;
use tracedraw_core::{Shape, ShapeKind};

/// A drawn shape: one whose fill and outline are its whole look, so that
/// they can be handed on to another (not text, pictures, tables or
/// objects that hold others).
fn drawn(kind: &ShapeKind) -> bool {
    matches!(
        kind,
        ShapeKind::Rect { .. }
            | ShapeKind::Ellipse { .. }
            | ShapeKind::Polygon { .. }
            | ShapeKind::Path { .. }
    )
}

impl App {
    /// Give the new `shape` the fill and outline of the object selected
    /// last, as they are now, with Options > Edit > "New objects take the
    /// fill and outline of the object selected last" on. The default
    /// ones stay with the option off, when nothing was selected yet, when
    /// that object is gone, and for objects that are not drawn shapes on
    /// either side.
    pub(crate) fn take_last_style(&self, shape: &mut Shape) {
        if !self.settings.new_objects_take_last_style || !drawn(&shape.kind) {
            return;
        }
        let Some(from) = self.style_source.and_then(|id| self.doc().find_shape(id)) else {
            return;
        };
        if !drawn(&from.kind) {
            return;
        }
        shape.fill = from.fill.clone();
        shape.stroke = from.stroke.clone();
    }

    /// The Options page that holds the settings of `tool`, if it has one.
    pub(crate) fn tool_options_page(tool: Tool) -> Option<OptionsPage> {
        Some(match tool {
            Tool::Pick | Tool::FreeformPick => OptionsPage::Pick,
            Tool::Zoom | Tool::Pan => OptionsPage::ZoomPan,
            Tool::Freehand
            | Tool::Bezier
            | Tool::Pen
            | Tool::Polyline
            | Tool::TwoPointLine
            | Tool::BSpline
            | Tool::CurvaturePen
            | Tool::ThreePointCurve => OptionsPage::Curves,
            Tool::Rectangle | Tool::ThreePointRectangle => OptionsPage::Rectangle,
            Tool::Ellipse | Tool::ThreePointEllipse => OptionsPage::Ellipse,
            Tool::Polygon | Tool::Star => OptionsPage::Polygon,
            Tool::Spiral => OptionsPage::Spiral,
            Tool::GraphPaper => OptionsPage::GraphPaper,
            Tool::Table => OptionsPage::Table,
            Tool::Eraser => OptionsPage::Eraser,
            Tool::ShapeRecognition => OptionsPage::ShapeRecognition,
            Tool::ParallelDimension
            | Tool::HorizontalVerticalDimension
            | Tool::SegmentDimension => OptionsPage::Dimension,
            Tool::AngularDimension => OptionsPage::AngularDimension,
            Tool::Connector | Tool::RightAngleConnector | Tool::RoundedConnector => {
                OptionsPage::Connector
            }
            Tool::MeshFill => OptionsPage::MeshFill,
            Tool::ColorEyedropper | Tool::AttributesEyedropper => OptionsPage::Edit,
            Tool::Shape => OptionsPage::NodesAndHandles,
            Tool::Text => OptionsPage::Text,
            _ => return None,
        })
    }

    /// Enter with nothing for it to finish: the Options page of the tool
    /// in use opens, with Options > Edit > "Enter opens the options of
    /// the tool in use" on. True when the page opened.
    pub(crate) fn enter_opens_tool_options(&mut self) -> bool {
        if !self.settings.enter_opens_tool_options {
            return false;
        }
        let Some(page) = Self::tool_options_page(self.tool) else {
            return false;
        };
        self.open_options_page(page);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::{Color, Fill};

    fn rect(app: &mut App, x: f64) -> tracedraw_core::ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(x, 10.0, x + 20.0, 30.0),
            radius: 0.0,
            corners: None,
        })
        .expect("a rectangle")
    }

    /// With the option on, a new object comes in the fill and outline of
    /// the object selected last, as that object is when the new one is
    /// drawn; another object selected hands on its own. Off, new objects
    /// keep the default fill and outline (#5665).
    #[test]
    fn new_objects_take_the_look_of_the_object_selected_last() {
        let mut app = App::headless();
        let red = Color::rgb8(200, 0, 0);
        let a = rect(&mut app, 10.0);
        app.select(vec![a]);
        app.apply_fill(Fill::Solid(red));
        app.apply_outline_width(2.5);
        let plain = rect(&mut app, 40.0);
        let default = app.doc().find_shape(plain).expect("there").clone();
        assert_ne!(default.fill, Fill::Solid(red), "off: the default look");
        app.settings.new_objects_take_last_style = true;
        // Deselected: the object selected last still gives its look.
        app.select(vec![a]);
        app.select(Vec::new());
        let b = rect(&mut app, 70.0);
        let (from, got) = (
            app.doc().find_shape(a).expect("there").clone(),
            app.doc().find_shape(b).expect("there").clone(),
        );
        assert_eq!(got.fill, Fill::Solid(red));
        assert_eq!(got.stroke, from.stroke);
        assert!((got.stroke.as_ref().expect("an outline").width - 2.5).abs() < 1e-9);
        // Another object selected: its look from then on.
        app.select(vec![plain]);
        let c = rect(&mut app, 100.0);
        let got = app.doc().find_shape(c).expect("there").clone();
        assert_eq!(got.fill, default.fill);
        assert_eq!(got.stroke, default.stroke);
        // The object gone: the default look again.
        app.select(vec![a]);
        app.delete_selection();
        let d = rect(&mut app, 130.0);
        let got = app.doc().find_shape(d).expect("there").clone();
        assert_eq!(got.fill, default.fill);
    }

    /// Enter opens the Options page of the tool in use only with the
    /// option on, and only for tools that have a page (#5667).
    #[test]
    fn enter_opens_the_options_of_the_tool_in_use() {
        let mut app = App::headless();
        app.set_tool(Tool::Ellipse);
        use crate::ui::dialogs::Dialog;
        assert!(!app.enter_opens_tool_options());
        assert_eq!(app.dialog, Dialog::None);
        app.settings.enter_opens_tool_options = true;
        assert!(app.enter_opens_tool_options());
        assert_eq!(app.dialog, Dialog::Options);
        assert_eq!(app.options_page, OptionsPage::Ellipse);
        app.dialog = Dialog::None;
        app.set_tool(Tool::Smudge);
        assert!(!app.enter_opens_tool_options());
        assert_eq!(app.dialog, Dialog::None);
    }
}
