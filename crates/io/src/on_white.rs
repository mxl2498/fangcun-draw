//! For formats that hold no transparency (EMF, WMF, the classic `.ai`):
//! each see-through object turned into the opaque one it shows on white
//! paper. An object all clear is left out; one partly clear takes the
//! colours it shows on white; a transparency set on an object fades the
//! part it targets by its mask's average, after an Invert merge has
//! turned the colours round; a transparency lens takes its colour at
//! its rate; a see-through group passes its opacity to its members, and
//! a see-through picture takes its pixels' colours on white. These
//! objects went out solid, as if they had no transparency.

use tracedraw_core::{
    document::{Shape, ShapeKind},
    live::{Effect, Lens, MergeMode},
    Color, Document, Fill,
};

/// The colour `c` shows on white paper when `opacity` of it is laid
/// there, in its own model where that has a white.
pub(crate) fn on_white(c: Color, opacity: f32) -> Color {
    let o = opacity.clamp(0.0, 1.0);
    match c {
        Color::Cmyk { c, m, y, k } => Color::Cmyk {
            c: c * o,
            m: m * o,
            y: y * o,
            k: k * o,
        },
        Color::Gray { v } => Color::Gray {
            v: 1.0 - (1.0 - v) * o,
        },
        other => tracedraw_core::style::lerp_color(other, Color::WHITE, 1.0 - o),
    }
}

/// `doc` with every see-through object made opaque as it shows on
/// white (see the module notes); borrowed when nothing is see-through.
pub(crate) fn opaque_on_white(doc: &Document) -> std::borrow::Cow<'_, Document> {
    let layers = doc.pages.iter().flat_map(|p| &p.layers).chain(&doc.master);
    if !layers.flat_map(|l| &l.shapes).any(see_through) {
        return std::borrow::Cow::Borrowed(doc);
    }
    let mut doc = doc.clone();
    let layers = doc
        .pages
        .iter_mut()
        .flat_map(|p| p.layers.iter_mut())
        .chain(doc.master.iter_mut());
    for layer in layers {
        settle_all(&mut layer.shapes);
    }
    std::borrow::Cow::Owned(doc)
}

/// `doc` with each object whose shadows, glows, blur, soft edge, halftone
/// or grain the format has no form for drawn as a picture of it with
/// them, where it sits, and each drop shadow as a picture beneath its
/// object (borrowed when there is none). These were left out and the
/// object went out sharp and plain.
pub(crate) fn effects_as_pictures(doc: &Document) -> std::borrow::Cow<'_, Document> {
    let layers = doc.pages.iter().flat_map(|p| &p.layers).chain(&doc.master);
    if !layers.flat_map(|l| &l.shapes).any(holds_drawn_effects) {
        return std::borrow::Cow::Borrowed(doc);
    }
    let mut doc = doc.clone();
    let symbols = doc.symbols.clone();
    let layers = doc
        .pages
        .iter_mut()
        .flat_map(|p| p.layers.iter_mut())
        .chain(doc.master.iter_mut());
    for layer in layers {
        for s in &mut layer.shapes {
            picture_drawn_effects(s, &symbols);
        }
    }
    std::borrow::Cow::Owned(doc)
}

/// Whether the drawing window draws effects on `s` itself that only a
/// picture of it can carry.
fn drawn_effects(s: &Shape) -> bool {
    crate::needs_picture(s)
        || s.effects.iter().any(|e| match e {
            Effect::OuterShadow { opacity, .. }
            | Effect::InnerShadow { opacity, .. }
            | Effect::Glow { opacity, .. } => *opacity > 0.0,
            Effect::GaussianBlur { radius, pins } => {
                tracedraw_core::live::blur_reach(*radius, pins) > 0.0
            }
            Effect::Feather { radius } => *radius > 0.0,
            _ => false,
        })
}

/// Whether `s` casts a drop shadow that shows.
fn casts_shadow(s: &Shape) -> bool {
    s.shadow.is_some_and(|sh| sh.opacity > 0.0)
}

fn holds_drawn_effects(s: &Shape) -> bool {
    drawn_effects(s)
        || casts_shadow(s)
        || match &s.kind {
            ShapeKind::Group { children } => children.iter().any(holds_drawn_effects),
            ShapeKind::ClipFrame { frame, contents } => {
                holds_drawn_effects(frame) || contents.iter().any(holds_drawn_effects)
            }
            _ => false,
        }
}

fn picture_drawn_effects(s: &mut Shape, symbols: &[tracedraw_core::Symbol]) {
    if casts_shadow(s) {
        // The drop shadow as a picture beneath the object, which keeps
        // its own form; a group of the two takes the object's place.
        let picture = tracedraw_render::render_shadow_image(s, PICTURE_DPI).and_then(|(rect, pm)| {
            Some((rect, pm.width(), pm.height(), pm.encode_png().ok()?))
        });
        s.shadow = None;
        if let Some((rect, width_px, height_px, png)) = picture {
            let empty = Shape::new(s.id, ShapeKind::Group { children: Vec::new() });
            let mut object = std::mem::replace(s, empty);
            picture_drawn_effects(&mut object, symbols);
            let mut shadow = Shape::new(
                object.id,
                ShapeKind::Bitmap {
                    rect,
                    width_px,
                    height_px,
                    png: png.into(),
                    fx: None,
                },
            );
            shadow.fill = Fill::None;
            shadow.stroke = None;
            s.name = object.name.clone();
            s.kind = ShapeKind::Group {
                children: vec![shadow, object],
            };
            return;
        }
    }
    if drawn_effects(s) {
        let reach = crate::drawn_effects_reach(s);
        // Drawn in its list's own space, so the picture sits where it did.
        if let Some(mut picture) = crate::pdf::raster_within(
            s,
            tracedraw_core::geometry::Affine::IDENTITY,
            symbols,
            PICTURE_DPI,
            reach,
        ) {
            picture.name = s.name.clone();
            *s = picture;
        }
        return;
    }
    match &mut s.kind {
        ShapeKind::Group { children } => {
            children.iter_mut().for_each(|c| picture_drawn_effects(c, symbols));
        }
        ShapeKind::ClipFrame { frame, contents } => {
            picture_drawn_effects(frame, symbols);
            contents.iter_mut().for_each(|c| picture_drawn_effects(c, symbols));
        }
        _ => {}
    }
}

/// The resolution of the pictures of objects with drawn effects.
const PICTURE_DPI: f64 = 300.0;

/// Whether `s` or anything in it shows what lies beneath.
fn see_through(s: &Shape) -> bool {
    s.opacity < 1.0
        || s.effects.iter().any(|e| {
            matches!(
                e,
                Effect::Transparency { .. } | Effect::Lens(Lens::Transparency { .. })
            )
        })
        || match &s.kind {
            ShapeKind::Group { children } => children.iter().any(see_through),
            ShapeKind::ClipFrame { frame, contents } => {
                see_through(frame) || contents.iter().any(see_through)
            }
            _ => false,
        }
}

fn settle_all(shapes: &mut Vec<Shape>) {
    shapes.iter_mut().for_each(settle);
    shapes.retain(|s| s.opacity > 0.0);
}

/// `s` made opaque; an object all clear keeps an opacity of 0 for its
/// list to leave it out.
fn settle(s: &mut Shape) {
    match &mut s.kind {
        ShapeKind::Group { children } => settle_all(children),
        ShapeKind::ClipFrame { frame, contents } => {
            settle(frame);
            // A clear frame still clips: it keeps its shape, unpainted.
            if frame.opacity <= 0.0 {
                frame.fill = Fill::None;
                frame.stroke = None;
                frame.opacity = 1.0;
            }
            settle_all(contents);
        }
        _ => {}
    }
    if s.opacity <= 0.0 {
        return;
    }
    let mut kept = Vec::with_capacity(s.effects.len());
    for e in std::mem::take(&mut s.effects) {
        match e {
            Effect::Transparency {
                mask,
                merge,
                target,
            } => {
                if merge == MergeMode::Invert {
                    tracedraw_core::color_convert::map_shape_colors(s, &|c: Color| {
                        let [r, g, b] = c.to_rgb8();
                        Color::rgb8(255 - r, 255 - g, 255 - b)
                    });
                }
                let o = crate::svg::average_luminance(&mask);
                if o <= 0.0 && target >= 2 {
                    s.opacity = 0.0;
                    return;
                }
                fade(s, o, target);
            }
            Effect::Lens(Lens::Transparency { rate, color }) => {
                s.fill = Fill::Solid(color);
                fade(s, (rate / 100.0) as f32, 0);
            }
            other => kept.push(other),
        }
    }
    s.effects = kept;
    if s.opacity < 1.0 {
        let o = s.opacity as f32;
        s.opacity = 1.0;
        fade(s, o, 2);
    }
}

/// `s`'s colours as `opacity` of them shows on white: the fill
/// (`target` 0), the outline (1) or the whole object (2 or more).
fn fade(s: &mut Shape, opacity: f32, target: u8) {
    if opacity >= 1.0 {
        return;
    }
    let shown = |c: Color| on_white(c, opacity);
    match &mut s.kind {
        ShapeKind::Group { children } => {
            children.iter_mut().for_each(|c| fade(c, opacity, target));
            return;
        }
        ShapeKind::ClipFrame { frame, contents } => {
            fade(frame, opacity, target);
            contents.iter_mut().for_each(|c| fade(c, opacity, target));
            return;
        }
        ShapeKind::Bitmap { png, .. } => {
            if let Some(faded) = picture_on_white(png, opacity) {
                *png = faded.into();
            }
        }
        _ => {}
    }
    match target {
        0 => {
            let stroke = s.stroke.take();
            tracedraw_core::color_convert::map_shape_colors(s, &shown);
            s.stroke = stroke;
        }
        1 => {
            if let Some(st) = s.stroke.as_mut() {
                st.color = shown(st.color);
            }
        }
        _ => {
            tracedraw_core::color_convert::map_shape_colors(s, &shown);
        }
    }
}

/// A picture's pixels as `opacity` of them shows on white, its clear
/// parts kept as they are.
fn picture_on_white(png: &[u8], opacity: f32) -> Option<Vec<u8>> {
    let mut pm = tiny_skia::Pixmap::decode_png(png).ok()?;
    let o = opacity.clamp(0.0, 1.0);
    for p in pm.pixels_mut() {
        let d = p.demultiply();
        let on = |v: u8| (v as f32 * o + 255.0 * (1.0 - o)).round() as u8;
        *p = tiny_skia::ColorU8::from_rgba(on(d.red()), on(d.green()), on(d.blue()), d.alpha())
            .premultiply();
    }
    pm.encode_png().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Rect;

    fn rect(doc: &mut Document, x: f64) -> Shape {
        let id = doc.ids_mut().shape();
        let mut s = Shape::new(
            id,
            ShapeKind::Rect {
                rect: Rect::new(x, 10.0, x + 10.0, 20.0),
                radius: 0.0,
                corners: None,
            },
        );
        s.fill = Fill::Solid(Color::rgb8(255, 0, 0));
        s.stroke = Some(tracedraw_core::Stroke::new(Color::rgb8(0, 0, 255), 1.0));
        s
    }

    fn rgb(c: Color) -> [u8; 3] {
        c.to_rgb8()
    }

    /// Opacity, a transparency on the fill, Invert, a see-through group
    /// and an object all clear: each made opaque as it shows on white.
    #[test]
    fn see_through_objects_become_what_they_show_on_white() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let mut half = rect(&mut doc, 0.0);
        half.opacity = 0.5;
        let mut fill_only = rect(&mut doc, 20.0);
        fill_only.effects.push(Effect::Transparency {
            mask: Fill::Solid(Color::rgb8(128, 128, 128)),
            merge: MergeMode::Normal,
            target: 0,
        });
        let mut inverted = rect(&mut doc, 40.0);
        inverted.effects.push(Effect::Transparency {
            mask: Fill::Solid(Color::WHITE),
            merge: MergeMode::Invert,
            target: 2,
        });
        let children = vec![rect(&mut doc, 60.0)];
        let id = doc.ids_mut().shape();
        let mut group = Shape::new(id, ShapeKind::Group { children });
        group.opacity = 0.5;
        let mut clear = rect(&mut doc, 80.0);
        clear.opacity = 0.0;
        let shapes = &mut doc.layer_mut(layer).unwrap().shapes;
        shapes.extend([half, fill_only, inverted, group, clear]);
        let out = opaque_on_white(&doc);
        let shapes = &out.pages[0].layers[0].shapes;
        assert_eq!(shapes.len(), 4, "the clear object is left out");
        let fill = |s: &Shape| match s.fill {
            Fill::Solid(c) => rgb(c),
            _ => panic!("solid"),
        };
        let line = |s: &Shape| rgb(s.stroke.as_ref().unwrap().color);
        assert!(shapes.iter().all(|s| s.opacity == 1.0 && s.effects.is_empty()));
        assert_eq!(fill(&shapes[0]), [255, 128, 128]);
        assert_eq!(line(&shapes[0]), [128, 128, 255]);
        assert_eq!(fill(&shapes[1]), [255, 127, 127]);
        assert_eq!(line(&shapes[1]), [0, 0, 255], "the outline stays solid");
        assert_eq!(fill(&shapes[2]), [0, 255, 255]);
        assert_eq!(line(&shapes[2]), [255, 255, 0]);
        let ShapeKind::Group { children } = &shapes[3].kind else {
            panic!("group");
        };
        assert_eq!(fill(&children[0]), [255, 128, 128]);
        // Nothing see-through: the drawing as it is.
        let mut plain = Document::default();
        let r = rect(&mut plain, 0.0);
        plain.pages[0].layers[0].shapes.push(r);
        assert!(matches!(opaque_on_white(&plain), std::borrow::Cow::Borrowed(_)));
    }

    /// A glow and a blur make their object a picture of it with them,
    /// covering what they draw past it; a drop shadow becomes a picture
    /// beneath the object, which keeps its form; an object inside a
    /// group is reached; the rest is left as it is. EMF and WMF went out
    /// with these left out.
    #[test]
    fn shadows_glows_and_blur_go_out_as_pictures() {
        let mut doc = Document::default();
        let layer = doc.pages[0].layers[0].id;
        let mut glowing = rect(&mut doc, 0.0);
        glowing.effects.push(Effect::Glow {
            inner: false,
            color: Color::rgb8(255, 200, 0),
            opacity: 1.0,
            blur: 2.0,
            merge: MergeMode::Normal,
        });
        let mut shadowed = rect(&mut doc, 20.0);
        shadowed.shadow = Some(tracedraw_core::Shadow {
            opacity: 0.7,
            blur: 2.0,
            ..Default::default()
        });
        let mut blurred = rect(&mut doc, 40.0);
        blurred.effects.push(Effect::GaussianBlur {
            radius: 1.0,
            pins: Vec::new(),
        });
        let id = doc.ids_mut().shape();
        let group = Shape::new(id, ShapeKind::Group { children: vec![blurred] });
        let plain = rect(&mut doc, 60.0);
        let shapes = &mut doc.layer_mut(layer).unwrap().shapes;
        shapes.extend([glowing, shadowed, group, plain]);
        let out = effects_as_pictures(&doc);
        let shapes = &out.pages[0].layers[0].shapes;
        let ShapeKind::Bitmap { rect: r, .. } = &shapes[0].kind else {
            panic!("the glowing object is a picture");
        };
        assert!(r.x0 < -1.0 && r.x1 > 11.0, "{r:?} covers the glow");
        let ShapeKind::Group { children } = &shapes[1].kind else {
            panic!("a shadow and its object");
        };
        assert!(matches!(children[0].kind, ShapeKind::Bitmap { .. }));
        assert!(matches!(children[1].kind, ShapeKind::Rect { .. }));
        assert!(children[1].shadow.is_none());
        let ShapeKind::Group { children } = &shapes[2].kind else {
            panic!("the group stays");
        };
        assert!(matches!(children[0].kind, ShapeKind::Bitmap { .. }));
        assert!(matches!(shapes[3].kind, ShapeKind::Rect { .. }));
        let none = Document::default();
        assert!(matches!(effects_as_pictures(&none), std::borrow::Cow::Borrowed(_)));
    }
}
