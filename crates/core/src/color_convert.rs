//! Converting a drawing's colours between CMYK and RGB (#972): every
//! colour of the objects chosen (fills, gradient stops, mesh nodes,
//! outlines, text, table cells, effects' colours, shadows) or of the
//! whole drawing (with the pages' backgrounds and the symbols) goes to
//! the colour model asked for, through `Color::convert_to`, so the colour
//! engine's profiles (the drawing's colour management) do the conversion.
//! Registration colour never changes; spot colours stay unless asked, and
//! then become process colours of the model. A bitmap takes the colour
//! mode asked for (`Shape::cmyk_bitmap`, #1254); its pixels, which stay
//! RGB for the screen, are taken through the CMYK profile and back by
//! the application when the mode becomes CMYK, so the picture shows as
//! it prints. See docs/behavior/colour-management.md.

use crate::document::ShapeKind;
use crate::{Color, Document, Shape, ShapeId};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

/// The colour model colours are converted to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorTarget {
    Cmyk,
    Rgb,
}

impl ColorTarget {
    /// The model's name for `Color::convert_to`.
    pub fn model(self) -> &'static str {
        match self {
            ColorTarget::Cmyk => "CMYK",
            ColorTarget::Rgb => "RGB",
        }
    }
}

/// `c` in model `to`: registration colour as it is, a spot colour as it
/// is unless `spots`, a colour already in the model as it is.
pub fn converted(c: Color, to: ColorTarget, spots: bool) -> Color {
    match c {
        Color::Registration => c,
        Color::Spot { .. } if !spots => c,
        _ => c.convert_to(to.model()),
    }
}

/// Change every colour inside the JSON value `v` (a serialised object)
/// by `f`; the number changed.
fn walk(v: &mut serde_json::Value, f: &dyn Fn(Color) -> Color) -> usize {
    match v {
        serde_json::Value::Object(map) => {
            // A colour is serialised as an object tagged with its model;
            // inside a tagged enum (a solid fill) its fields share the
            // object with the enum's tag, which stays.
            if map.contains_key("model") {
                if let Ok(c) =
                    serde_json::from_value::<Color>(serde_json::Value::Object(map.clone()))
                {
                    let to = f(c);
                    if to == c {
                        return 0;
                    }
                    let (Ok(serde_json::Value::Object(old)), Ok(serde_json::Value::Object(new))) =
                        (serde_json::to_value(c), serde_json::to_value(to))
                    else {
                        return 0;
                    };
                    for k in old.keys() {
                        map.remove(k);
                    }
                    map.extend(new);
                    return 1;
                }
            }
            map.values_mut().map(|x| walk(x, f)).sum()
        }
        serde_json::Value::Array(a) => a.iter_mut().map(|x| walk(x, f)).sum(),
        _ => 0,
    }
}

/// Every colour of `x` changed by `f`, through its serialised form, so no
/// colour of any part is missed; `x` stays as it was when it does not
/// read back. The number changed.
fn convert_value<T: Serialize + DeserializeOwned>(x: &mut T, f: &dyn Fn(Color) -> Color) -> usize {
    let Ok(mut v) = serde_json::to_value(&*x) else {
        return 0;
    };
    let n = walk(&mut v, f);
    if n == 0 {
        return 0;
    }
    match serde_json::from_value(v) {
        Ok(new) => {
            *x = new;
            n
        }
        Err(_) => 0,
    }
}

/// Every colour of `s` and of the objects inside it changed by `f`, and a
/// bitmap's colour mode set to `to`; the number changed (a bitmap whose
/// mode changes counts one). Groups' and clip frames' contents are
/// converted one by one, and a bitmap's pixels are left out of the
/// serialised form.
pub fn convert_shape(s: &mut Shape, f: &dyn Fn(Color) -> Color, to: ColorTarget) -> usize {
    map_shape(s, f, Some(to))
}

/// Every colour of `s` and of the objects inside it changed by `f`, a
/// bitmap's colour mode and pixels left as they are: the number changed.
pub fn map_shape_colors(s: &mut Shape, f: &dyn Fn(Color) -> Color) -> usize {
    map_shape(s, f, None)
}

/// [`convert_shape`], with the bitmaps' colour mode set to `to` when
/// there is one.
fn map_shape(s: &mut Shape, f: &dyn Fn(Color) -> Color, to: Option<ColorTarget>) -> usize {
    let heavy = matches!(
        s.kind,
        ShapeKind::Group { .. } | ShapeKind::ClipFrame { .. } | ShapeKind::Bitmap { .. }
    );
    let mut n = 0;
    if let (ShapeKind::Bitmap { .. }, Some(to)) = (&s.kind, to) {
        let cmyk = to == ColorTarget::Cmyk;
        if s.cmyk_bitmap != cmyk {
            s.cmyk_bitmap = cmyk;
            n += 1;
        }
        // An RGB picture prints its pixels through the colour
        // management, not the inks it was read with (#1659).
        if !cmyk {
            s.picture_inks = None;
        }
    }
    let saved = heavy.then(|| {
        std::mem::replace(
            &mut s.kind,
            ShapeKind::Group {
                children: Vec::new(),
            },
        )
    });
    // The ink channels hold no colour to convert; kept out of the
    // serialised form with the pixels.
    let inks = s.picture_inks.take();
    n += convert_value(s, f);
    s.picture_inks = inks;
    if let Some(mut kind) = saved {
        match &mut kind {
            ShapeKind::Group { children } => {
                n += children
                    .iter_mut()
                    .map(|c| map_shape(c, f, to))
                    .sum::<usize>();
            }
            ShapeKind::ClipFrame { frame, contents } => {
                n += map_shape(frame, f, to);
                n += contents
                    .iter_mut()
                    .map(|c| map_shape(c, f, to))
                    .sum::<usize>();
            }
            _ => {}
        }
        s.kind = kind;
    }
    n
}

/// The bitmaps among `shapes` (any depth; the whole drawing when empty)
/// whose colour mode `to` changes: their ids, for the application to
/// take their pixels through the profiles (to CMYK) in the same step.
pub fn bitmaps_changing_mode(doc: &Document, shapes: &[ShapeId], to: ColorTarget) -> Vec<ShapeId> {
    fn walk(s: &Shape, to: ColorTarget, out: &mut Vec<ShapeId>) {
        match &s.kind {
            ShapeKind::Bitmap { .. } => {
                if s.cmyk_bitmap != (to == ColorTarget::Cmyk) {
                    out.push(s.id);
                }
            }
            ShapeKind::Group { children } => children.iter().for_each(|c| walk(c, to, out)),
            ShapeKind::ClipFrame { frame, contents } => {
                walk(frame, to, out);
                contents.iter().for_each(|c| walk(c, to, out));
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    if shapes.is_empty() {
        for l in doc.all_layers() {
            l.shapes.iter().for_each(|s| walk(s, to, &mut out));
        }
        for sym in &doc.symbols {
            walk(&sym.shape, to, &mut out);
        }
    } else {
        for id in shapes {
            if let Some(s) = doc.find_shape(*id) {
                walk(s, to, &mut out);
            }
        }
    }
    out
}

/// Convert the colours of `shapes` (any depth) to `to`, or, with `shapes`
/// empty, of the whole drawing: every object on every layer, the pages'
/// backgrounds and the symbols. The number of colours changed.
pub fn convert_document(
    doc: &mut Document,
    shapes: &[ShapeId],
    to: ColorTarget,
    spots: bool,
) -> usize {
    let f = move |c: Color| converted(c, to, spots);
    let mut n = 0;
    if shapes.is_empty() {
        for l in doc.all_layers_mut() {
            for s in l.shapes.iter_mut() {
                n += convert_shape(s, &f, to);
            }
        }
        for p in doc.pages.iter_mut() {
            if let Some(bg) = &mut p.background {
                n += convert_value(bg, &f);
            }
        }
        for sym in doc.symbols.iter_mut() {
            n += convert_shape(&mut sym.shape, &f, to);
        }
        return n;
    }
    for id in shapes {
        if let Some(s) = doc.find_shape_mut(*id) {
            n += convert_shape(s, &f, to);
        }
    }
    n
}

/// Every use of a colour of `pairs` in the drawing (any object at any
/// depth, the symbols) changed to its pair: a colour style edited, swapped
/// or merged (#778). The number changed.
pub fn replace_colors(doc: &mut Document, pairs: &[(Color, Color)]) -> usize {
    let pairs: Vec<(Color, Color)> = pairs.iter().copied().filter(|(a, b)| a != b).collect();
    if pairs.is_empty() {
        return 0;
    }
    let f = |c: Color| {
        pairs
            .iter()
            .find(|(from, _)| *from == c)
            .map_or(c, |(_, to)| *to)
    };
    let mut n = 0;
    for l in doc.all_layers_mut() {
        for s in l.shapes.iter_mut() {
            n += map_shape_colors(s, &f);
        }
    }
    for sym in doc.symbols.iter_mut() {
        n += map_shape_colors(&mut sym.shape, &f);
    }
    n
}

/// Which uses of a colour Replace Color changes (#4704): every use, only
/// fills (with characters' colours and gradient stops) or only outlines
/// (with characters' outlines).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorParts {
    #[default]
    All,
    Fill,
    Outline,
}

impl ColorParts {
    pub fn is_all(&self) -> bool {
        *self == ColorParts::All
    }
}

/// [`map_shape_colors`] on the uses `parts` names only: for fills, the
/// object's fill and its characters' colours; for outlines, its outline
/// and its characters' outlines; the objects inside groups and clip
/// frames too. The number changed.
pub fn map_shape_parts(s: &mut Shape, f: &dyn Fn(Color) -> Color, parts: ColorParts) -> usize {
    if parts == ColorParts::All {
        return map_shape_colors(s, f);
    }
    let mut n = 0;
    match parts {
        ColorParts::Fill => n += convert_value(&mut s.fill, f),
        _ => n += convert_value(&mut s.stroke, f),
    }
    match &mut s.kind {
        ShapeKind::Text { spans, .. } => {
            for span in spans.iter_mut() {
                match parts {
                    ColorParts::Fill => n += convert_value(&mut span.fill, f),
                    _ => n += convert_value(&mut span.outline, f),
                }
            }
        }
        ShapeKind::Group { children } => {
            n += children.iter_mut().map(|c| map_shape_parts(c, f, parts)).sum::<usize>();
        }
        ShapeKind::ClipFrame { frame, contents } => {
            n += map_shape_parts(frame, f, parts);
            n += contents.iter_mut().map(|c| map_shape_parts(c, f, parts)).sum::<usize>();
        }
        _ => {}
    }
    n
}

/// [`replace_colors`] or [`replace_colors_in`] on the uses `parts` names
/// (#4704); `shapes` empty: the whole drawing with its symbols.
pub fn replace_color_parts(
    doc: &mut Document,
    shapes: &[ShapeId],
    pairs: &[(Color, Color)],
    parts: ColorParts,
) -> usize {
    if parts == ColorParts::All {
        return if shapes.is_empty() {
            replace_colors(doc, pairs)
        } else {
            replace_colors_in(doc, shapes, pairs)
        };
    }
    let pairs: Vec<(Color, Color)> = pairs.iter().copied().filter(|(a, b)| a != b).collect();
    if pairs.is_empty() {
        return 0;
    }
    let f = |c: Color| {
        pairs
            .iter()
            .find(|(from, _)| *from == c)
            .map_or(c, |(_, to)| *to)
    };
    let mut n = 0;
    if shapes.is_empty() {
        for l in doc.all_layers_mut() {
            for s in l.shapes.iter_mut() {
                n += map_shape_parts(s, &f, parts);
            }
        }
        for sym in doc.symbols.iter_mut() {
            n += map_shape_parts(&mut sym.shape, &f, parts);
        }
    } else {
        for id in shapes {
            if let Some(s) = doc.find_shape_mut(*id) {
                n += map_shape_parts(s, &f, parts);
            }
        }
    }
    n
}

/// [`replace_colors`] on `shapes` only (and the objects inside them):
/// the number changed (#3534).
pub fn replace_colors_in(doc: &mut Document, shapes: &[ShapeId], pairs: &[(Color, Color)]) -> usize {
    let f = |c: Color| {
        pairs
            .iter()
            .find(|(from, _)| *from == c)
            .map_or(c, |(_, to)| *to)
    };
    let mut n = 0;
    for id in shapes {
        if let Some(s) = doc.find_shape_mut(*id) {
            n += map_shape_colors(s, &f);
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{Rect, Size};
    use crate::style::{Fill, Fountain, Stroke};

    fn rect(id: u64) -> Shape {
        Shape::new(
            ShapeId(id),
            ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            },
        )
    }

    fn is_model(c: Color, m: &str) -> bool {
        c.model_name() == m
    }

    /// Replace Color on fills only leaves the same colour in outlines,
    /// and outlines only leaves fills (#4704).
    #[test]
    fn replace_on_fills_or_outlines_only() {
        let red = Color::rgb8(220, 0, 0);
        let blue = Color::rgb8(0, 0, 220);
        let make = || {
            let mut doc = Document::new("t", Size::new(100.0, 100.0));
            let mut a = rect(1);
            a.fill = Fill::Solid(red);
            a.stroke = Some(Stroke::new(red, 0.5));
            let mut b = rect(2);
            b.fill = Fill::Solid(red);
            b.stroke = Some(Stroke::new(red, 0.5));
            let mut g = Shape::new(ShapeId(3), ShapeKind::Group { children: vec![b] });
            g.fill = Fill::None;
            g.stroke = None;
            doc.pages[0].layers[0].shapes = vec![a, g];
            doc
        };
        let fill_of = |s: &Shape| match &s.fill {
            Fill::Solid(c) => Some(*c),
            _ => None,
        };
        let mut doc = make();
        assert_eq!(replace_color_parts(&mut doc, &[], &[(red, blue)], ColorParts::Fill), 2);
        let shapes = &doc.pages[0].layers[0].shapes;
        assert_eq!(fill_of(&shapes[0]), Some(blue));
        assert_eq!(shapes[0].stroke.as_ref().map(|s| s.color), Some(red));
        let ShapeKind::Group { children } = &shapes[1].kind else {
            panic!("group");
        };
        assert_eq!(fill_of(&children[0]), Some(blue), "inside groups too");
        assert_eq!(children[0].stroke.as_ref().map(|s| s.color), Some(red));
        let mut doc = make();
        assert_eq!(replace_color_parts(&mut doc, &[ShapeId(1)], &[(red, blue)], ColorParts::Outline), 1);
        let shapes = &doc.pages[0].layers[0].shapes;
        assert_eq!(fill_of(&shapes[0]), Some(red));
        assert_eq!(shapes[0].stroke.as_ref().map(|s| s.color), Some(blue));
        let ShapeKind::Group { children } = &shapes[1].kind else {
            panic!("group");
        };
        assert_eq!(children[0].stroke.as_ref().map(|s| s.color), Some(red), "not selected");
    }

    #[test]
    fn every_colour_goes_to_the_model_asked_spots_and_registration_stay() {
        let mut doc = Document::new("t", Size::new(100.0, 100.0));
        let mut a = rect(1);
        a.fill = Fill::Fountain(Fountain::two(
            crate::style::FountainKind::Linear,
            Color::rgb8(255, 0, 0),
            Color::Hsb {
                h: 120.0,
                s: 1.0,
                b: 1.0,
            },
            0.0,
        ));
        a.stroke = Some(Stroke::new(Color::Registration, 0.2));
        let mut b = rect(2);
        let spot = Color::Spot {
            ink: 1,
            tint: 0.5,
            c: 0.0,
            m: 1.0,
            y: 0.0,
            k: 0.0,
        };
        b.fill = Fill::Solid(spot);
        b.stroke = Some(Stroke::new(Color::rgb8(0, 0, 255), 0.2));
        let mut g = Shape::new(ShapeId(3), ShapeKind::Group { children: vec![b] });
        g.fill = Fill::None;
        g.stroke = None;
        doc.pages[0].layers[0].shapes = vec![a, g];
        doc.pages[0].background = Some(Fill::Solid(Color::rgb8(250, 250, 240)));
        let n = convert_document(&mut doc, &[], ColorTarget::Cmyk, false);
        assert_eq!(n, 4, "two stops, the blue outline, the background");
        let shapes = &doc.pages[0].layers[0].shapes;
        let Fill::Fountain(f) = &shapes[0].fill else {
            panic!("fountain");
        };
        assert!(f.stops.iter().all(|s| is_model(s.color, "CMYK")));
        assert_eq!(
            shapes[0].stroke.as_ref().map(|s| s.color),
            Some(Color::Registration)
        );
        let ShapeKind::Group { children } = &shapes[1].kind else {
            panic!("group");
        };
        assert_eq!(children[0].fill, Fill::Solid(spot), "spots stay");
        assert!(children[0]
            .stroke
            .as_ref()
            .is_some_and(|s| is_model(s.color, "CMYK")));
        assert!(matches!(doc.pages[0].background, Some(Fill::Solid(c)) if is_model(c, "CMYK")));
        // Again: nothing left to change.
        assert_eq!(convert_document(&mut doc, &[], ColorTarget::Cmyk, false), 0);
        // Spots when asked, and back to RGB for the selected group only.
        assert_eq!(
            convert_document(&mut doc, &[ShapeId(3)], ColorTarget::Rgb, true),
            2
        );
        let shapes = &doc.pages[0].layers[0].shapes;
        let ShapeKind::Group { children } = &shapes[1].kind else {
            panic!("group");
        };
        assert!(matches!(children[0].fill, Fill::Solid(c) if is_model(c, "RGB")));
        let Fill::Fountain(f) = &shapes[0].fill else {
            panic!("fountain");
        };
        assert!(
            f.stops.iter().all(|s| is_model(s.color, "CMYK")),
            "not selected"
        );
    }

    #[test]
    fn colours_of_effects_and_text_convert_too() {
        let mut s = Shape::new(
            ShapeId(1),
            ShapeKind::Text {
                spans: vec![crate::TextSpan::new("x", "Sans", 12.0)],
                origin: crate::geometry::Point::new(0.0, 0.0),
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            },
        );
        s.fill = Fill::Solid(Color::rgb8(10, 20, 30));
        s.stroke = None;
        s.shadow = Some(crate::document::Shadow {
            color: Color::rgb8(0, 0, 0),
            ..Default::default()
        });
        let before = serde_json::to_string(&s).unwrap_or_default();
        let n = convert_shape(
            &mut s,
            &|c| converted(c, ColorTarget::Cmyk, false),
            ColorTarget::Cmyk,
        );
        assert!(n >= 2, "the fill and the shadow's colour: {n}");
        let after = serde_json::to_string(&s).unwrap_or_default();
        assert_ne!(before, after);
        assert!(!after.contains("\"model\":\"rgb\""), "{after}");
    }

    /// A bitmap takes the colour mode asked for and counts as one change;
    /// a mode it has already changes nothing (#1254). Inside a group too,
    /// and the drawing's bitmaps whose mode changes are listed for their
    /// pixels.
    #[test]
    fn bitmaps_take_the_colour_mode() {
        let mut doc = Document::new("t", Size::new(100.0, 100.0));
        let mut bm = Shape::new(
            ShapeId(1),
            ShapeKind::Bitmap {
                rect: Rect::new(0.0, 0.0, 10.0, 10.0),
                width_px: 1,
                height_px: 1,
                png: Vec::new().into(),
                fx: None,
            },
        );
        bm.fill = Fill::None;
        bm.stroke = None;
        let mut g = Shape::new(ShapeId(2), ShapeKind::Group { children: vec![bm] });
        g.fill = Fill::None;
        g.stroke = None;
        doc.pages[0].layers[0].shapes = vec![g];
        assert_eq!(
            bitmaps_changing_mode(&doc, &[], ColorTarget::Cmyk),
            vec![ShapeId(1)]
        );
        assert_eq!(
            bitmaps_changing_mode(&doc, &[ShapeId(2)], ColorTarget::Rgb),
            Vec::new()
        );
        assert_eq!(
            convert_document(&mut doc, &[ShapeId(2)], ColorTarget::Cmyk, false),
            1
        );
        let inside = |doc: &Document| match &doc.pages[0].layers[0].shapes[0].kind {
            ShapeKind::Group { children } => children[0].cmyk_bitmap,
            _ => panic!("group"),
        };
        assert!(inside(&doc));
        assert_eq!(convert_document(&mut doc, &[], ColorTarget::Cmyk, false), 0);
        assert_eq!(
            bitmaps_changing_mode(&doc, &[], ColorTarget::Rgb),
            vec![ShapeId(1)]
        );
        let set_inks = |doc: &mut Document| {
            if let ShapeKind::Group { children } = &mut doc.pages[0].layers[0].shapes[0].kind {
                children[0].picture_inks = Some(Box::new(crate::picture_inks::PictureInks::cmyk(
                    b"png",
                    vec![0u8; 4].into(),
                )));
            }
        };
        let has_inks = |doc: &Document| match &doc.pages[0].layers[0].shapes[0].kind {
            ShapeKind::Group { children } => children[0].picture_inks.is_some(),
            _ => panic!("group"),
        };
        set_inks(&mut doc);
        assert_eq!(convert_document(&mut doc, &[], ColorTarget::Rgb, false), 1);
        assert!(!inside(&doc));
        // An RGB picture no longer prints from its CMYK channels (#1659).
        assert!(!has_inks(&doc));
        // The mode survives the saved form.
        let json = serde_json::to_string(&doc.pages[0].layers[0].shapes[0]).unwrap_or_default();
        assert!(!json.contains("cmyk_bitmap"), "off is the default: {json}");
    }

    #[test]
    fn replace_colors_swaps_pairs_at_once() {
        let red = Color::rgb8(255, 0, 0);
        let blue = Color::rgb8(0, 0, 255);
        let mut doc = Document::new("t", Size::new(100.0, 100.0));
        let mut a = rect(1);
        a.fill = Fill::Solid(red);
        a.stroke = Some(Stroke::new(blue, 1.0));
        let l = doc.pages[0].layers[0].id;
        doc.layer_mut(l).unwrap().shapes.push(a);
        // Both ways in one go: a swap, not red to blue to red.
        let n = replace_colors(&mut doc, &[(red, blue), (blue, red)]);
        assert_eq!(n, 2);
        let s = &doc.pages[0].layers[0].shapes[0];
        assert_eq!(s.fill, Fill::Solid(blue));
        assert_eq!(s.stroke.as_ref().unwrap().color, red);
    }
}
