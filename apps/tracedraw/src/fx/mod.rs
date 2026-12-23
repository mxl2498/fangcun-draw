//! The bitmap effects of the Effects menu, grouped
//! groups them, each with its own settings. A bitmap keeps its effects
//! apart from its pixels (the Properties docker's FX tab lists them): the
//! effects can be edited, hidden, reordered or removed, and the bitmap
//! shows their result. Effects that spread past the edges grow the
//! bitmap first when Auto inflate is on.

pub mod adjust;
pub mod art;
pub mod blur;
pub mod camera;
pub mod color;
pub mod creative;
pub mod distort;
pub mod glitch;
pub mod light;
pub mod noise;
pub mod paint;
pub mod preview;
pub mod print;
pub mod sketch;
pub mod strokes;
pub mod texture;
pub mod util;

use image::RgbaImage;
use std::collections::BTreeMap;
use tracedraw_core::{BitmapEffect, BitmapFxStack};

/// What kind of control a setting has.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ParamKind {
    /// A slider from `min` to `max`; `step` 1 makes it whole numbers.
    Range {
        min: f64,
        max: f64,
        default: f64,
        step: f64,
    },
    /// A direction, degrees counter-clockwise from the right.
    Angle {
        default: f64,
    },
    /// One of several choices (their i18n keys are `fxo.<option>`).
    Choice {
        options: &'static [&'static str],
        default: usize,
    },
    Check {
        default: bool,
    },
    /// 0xRRGGBB.
    Color {
        default: u32,
    },
}

/// One setting: its stored name (and i18n key `fxp.<name>`) and control.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParamSpec {
    pub name: &'static str,
    pub kind: ParamKind,
}

pub const fn range(name: &'static str, min: f64, max: f64, default: f64, step: f64) -> ParamSpec {
    ParamSpec {
        name,
        kind: ParamKind::Range {
            min,
            max,
            default,
            step,
        },
    }
}

pub const fn angle(name: &'static str, default: f64) -> ParamSpec {
    ParamSpec {
        name,
        kind: ParamKind::Angle { default },
    }
}

pub const fn choice(
    name: &'static str,
    options: &'static [&'static str],
    default: usize,
) -> ParamSpec {
    ParamSpec {
        name,
        kind: ParamKind::Choice { options, default },
    }
}

pub const fn check(name: &'static str, default: bool) -> ParamSpec {
    ParamSpec {
        name,
        kind: ParamKind::Check { default },
    }
}

pub const fn color(name: &'static str, default: u32) -> ParamSpec {
    ParamSpec {
        name,
        kind: ParamKind::Color { default },
    }
}

/// An effect: its stable id (and i18n key `fx.<id>`), its settings, what
/// it does and how far past the edges it reaches (pixels) with them.
pub struct EffectSpec {
    pub id: &'static str,
    pub params: &'static [ParamSpec],
    pub apply: fn(&RgbaImage, &P) -> RgbaImage,
    pub reach: fn(&P, u32, u32) -> u32,
}

/// Effects that stay inside the image.
pub fn no_reach(_: &P, _: u32, _: u32) -> u32 {
    0
}

/// An effect's settings, falling back to its defaults and kept in range.
pub struct P<'a> {
    pub spec: &'a EffectSpec,
    pub values: &'a BTreeMap<String, f64>,
}

impl P<'_> {
    fn param(&self, name: &str) -> Option<&ParamSpec> {
        self.spec.params.iter().find(|p| p.name == name)
    }

    /// A number setting (sliders, angles, check boxes as 0 or 1).
    pub fn f(&self, name: &str) -> f64 {
        let Some(p) = self.param(name) else {
            return 0.0;
        };
        let v = self.values.get(name).copied().filter(|v| v.is_finite());
        match p.kind {
            ParamKind::Range {
                min,
                max,
                default,
                step,
            } => {
                let v = v.unwrap_or(default).clamp(min.min(max), max.max(min));
                if step >= 1.0 {
                    v.round()
                } else {
                    v
                }
            }
            ParamKind::Angle { default } => v.unwrap_or(default),
            ParamKind::Choice { options, default } => {
                (v.map(|v| v.round().max(0.0) as usize).unwrap_or(default))
                    .min(options.len().saturating_sub(1)) as f64
            }
            ParamKind::Check { default } => {
                if v.map(|v| v != 0.0).unwrap_or(default) {
                    1.0
                } else {
                    0.0
                }
            }
            ParamKind::Color { default } => {
                v.unwrap_or(default as f64).clamp(0.0, 16_777_215.0).round()
            }
        }
    }

    pub fn f32(&self, name: &str) -> f32 {
        self.f(name) as f32
    }

    pub fn u(&self, name: &str) -> u32 {
        self.f(name).max(0.0).round() as u32
    }

    /// A choice's index.
    pub fn i(&self, name: &str) -> usize {
        self.f(name) as usize
    }

    pub fn b(&self, name: &str) -> bool {
        self.f(name) != 0.0
    }

    pub fn rgb(&self, name: &str) -> [u8; 3] {
        util::rgb(self.f(name) as u32)
    }
}

/// Every effect, in menu order within its group.
pub fn catalog() -> impl Iterator<Item = &'static EffectSpec> {
    adjust::EFFECTS
        .iter()
        .chain(adjust::TRANSFORM.iter())
        .chain(adjust::CORRECTION.iter())
        .chain(texture::THREE_D.iter())
        .chain(art::EFFECTS.iter())
        .chain(blur::EFFECTS.iter())
        .chain(camera::EFFECTS.iter())
        .chain(color::TRANSFORM.iter())
        .chain(color::CONTOUR.iter())
        .chain(creative::EFFECTS.iter())
        .chain(texture::CUSTOM.iter())
        .chain(distort::EFFECTS.iter())
        .chain(glitch::EFFECTS.iter())
        .chain(light::EFFECTS.iter())
        .chain(noise::NOISE.iter())
        .chain(noise::SHARPEN.iter())
        .chain(texture::TEXTURE.iter())
}

/// The Effects menu's bitmap groups: (i18n key, effects).
pub fn groups() -> Vec<(&'static str, &'static [EffectSpec])> {
    vec![
        // In alphabetical order of their English names.
        ("menu.effects.3d", texture::THREE_D),
        ("menu.effects.adjust", adjust::EFFECTS),
        ("menu.effects.art_strokes", art::EFFECTS),
        ("menu.effects.blur", blur::EFFECTS),
        ("menu.effects.camera", camera::EFFECTS),
        ("menu.effects.color_transform", color::TRANSFORM),
        ("menu.effects.contour_group", color::CONTOUR),
        ("menu.effects.correction", adjust::CORRECTION),
        ("menu.effects.creative", creative::EFFECTS),
        ("menu.effects.custom", texture::CUSTOM),
        ("menu.effects.distort", distort::EFFECTS),
        ("menu.effects.glitch", glitch::EFFECTS),
        ("menu.effects.light", light::EFFECTS),
        ("menu.effects.noise", noise::NOISE),
        ("menu.effects.sharpen", noise::SHARPEN),
        ("menu.effects.texture", texture::TEXTURE),
        ("menu.effects.transform", adjust::TRANSFORM),
    ]
}

pub fn spec(id: &str) -> Option<&'static EffectSpec> {
    catalog().find(|s| s.id == id)
}

/// A new effect with its default settings.
pub fn new_effect(id: &str) -> BitmapEffect {
    BitmapEffect {
        id: id.to_string(),
        params: BTreeMap::new(),
        visible: true,
    }
}

/// The Bitmap Effects lens: run the visible effects over straight RGBA
/// pixels in place (registered with the renderer at start-up).
pub fn lens_effects(effects: &[BitmapEffect], width: u32, height: u32, rgba: &mut Vec<u8>) {
    let Some(mut img) = RgbaImage::from_raw(width, height, std::mem::take(rgba)) else {
        return;
    };
    for e in effects.iter().filter(|e| e.visible) {
        img = apply_effect(&img, e);
    }
    *rgba = img.into_raw();
}

/// Run one effect (unknown ones leave the image as it is).
pub fn apply_effect(img: &RgbaImage, e: &BitmapEffect) -> RgbaImage {
    match spec(&e.id) {
        Some(s) => {
            let p = P {
                spec: s,
                values: &e.params,
            };
            // What shows must not depend on the colour kept under fully
            // transparent pixels: the effect sees the nearest colour that
            // shows there.
            let filled = util::shown_colour_under_clear(img);
            let out = (s.apply)(filled.as_ref().unwrap_or(img), &p);
            if out.dimensions() == img.dimensions() {
                out
            } else {
                img.clone()
            }
        }
        None => img.clone(),
    }
}

/// Settings measured in pixels: a copy of the bitmap at another scale
/// (a preview) runs them scaled so it looks like the result.
const PIXEL_PARAMS: [&str; 16] = [
    "radius",
    "distance",
    "size",
    "width",
    "height",
    "blade_size",
    "stroke_size",
    "brush_size",
    "max_dot_radius",
    "period",
    "amplitude",
    "spacing",
    "smear_length",
    "solder_width",
    "depth",
    "strength",
];

/// The effect as a copy at `scale` runs it: pixel sizes scaled, never
/// below their minimum.
pub fn scaled(e: &BitmapEffect, scale: f32) -> BitmapEffect {
    let Some(spec) = spec(&e.id) else {
        return e.clone();
    };
    let mut out = e.clone();
    for p in spec.params {
        if let ParamKind::Range { min, default, .. } = p.kind {
            if PIXEL_PARAMS.contains(&p.name) {
                let v = e.params.get(p.name).copied().unwrap_or(default);
                out.params
                    .insert(p.name.to_string(), (v * scale as f64).max(min));
            }
        }
    }
    out
}

/// How far an effect reaches past the image's edges, pixels.
pub fn reach(e: &BitmapEffect, w: u32, h: u32) -> u32 {
    match spec(&e.id) {
        Some(s) => {
            let p = P {
                spec: s,
                values: &e.params,
            };
            (s.reach)(&p, w, h).min(w.max(h))
        }
        None => 0,
    }
}

/// The result of a bitmap's effects: the image and its place. With
/// `inflate` the original grows by what the visible effects reach first.
/// With `cancel` raised it stops before the next effect and gives
/// `None`, so a dropped live preview ends soon.
pub fn render_stack(
    stack: &BitmapFxStack,
    inflate: bool,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Option<(RgbaImage, tracedraw_core::Rect)> {
    let cancelled = || cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed));
    let mut img = crate::bitmap_fx::decode(&stack.png)?;
    let (w, h) = img.dimensions();
    let pad: u32 = if inflate {
        stack
            .effects
            .iter()
            .filter(|e| e.visible)
            .map(|e| reach(e, w, h))
            .sum::<u32>()
            .min(w.max(h))
    } else {
        0
    };
    let mut rect = stack.rect;
    if pad > 0 {
        img = crate::bitmap_fx::inflate(&img, pad);
        let mx = stack.rect.width() / w.max(1) as f64 * pad as f64;
        let my = stack.rect.height() / h.max(1) as f64 * pad as f64;
        rect = tracedraw_core::Rect::new(rect.x0 - mx, rect.y0 - my, rect.x1 + mx, rect.y1 + my);
    }
    for e in stack.effects.iter().filter(|e| e.visible) {
        if cancelled() {
            return None;
        }
        img = apply_effect(&img, e);
    }
    Some((img, rect))
}

/// Resolution of the pictures bitmap effects make of vector objects when
/// the drawing sets none.
pub const VECTOR_FX_DPI: f64 = 300.0;
/// The most pixels such a picture has (the resolution drops to stay under).
const VECTOR_FX_MAX_PIXELS: f64 = 16_000_000.0;

/// The resolution bitmap effects draw vector objects at: the drawing's
/// rendering resolution (Page > Page Setup, 72 to 1200 dpi), else
/// [`VECTOR_FX_DPI`] (#382).
pub fn vector_fx_dpi(meta: &tracedraw_core::document::Metadata) -> f64 {
    if meta.resolution_dpi.is_finite() && meta.resolution_dpi > 0.0 {
        meta.resolution_dpi.clamp(72.0, 1200.0)
    } else {
        VECTOR_FX_DPI
    }
}

/// The resolution on the page of the picture `fx` holds for `shape`.
fn fx_picture_dpi(shape: &tracedraw_core::Shape, fx: &tracedraw_core::document::RasterFx) -> f64 {
    let (sx, _) = tracedraw_core::document::transform_scale(shape.transform);
    let mm = fx.rect.width() * sx;
    if mm > 1e-9 {
        f64::from(fx.width_px) * 25.4 / mm
    } else {
        0.0
    }
}

/// A picture made at `have` dpi with `pixels` pixels is to be made again
/// at `want` dpi: off by more than 5 % and not held down by the pixel
/// limit.
fn needs_new_resolution(have: f64, want: f64, pixels: f64) -> bool {
    if !(have > 0.0 && want > 0.0) || (have - want).abs() <= 0.05 * want {
        return false;
    }
    pixels * (want / have).powi(2) <= VECTOR_FX_MAX_PIXELS
}

/// A vector object drawn alone, without its bitmap effects, as a picture
/// for them: in its own space scaled as its transform scales it (so the
/// picture keeps its resolution on the page), with a margin for what
/// spreads past its edges. The PNG, its size in pixels and its place in
/// the object's own space.
pub fn vector_base(
    shape: &tracedraw_core::Shape,
    symbols: &[tracedraw_core::Symbol],
    dpi: f64,
) -> Option<(Vec<u8>, u32, u32, tracedraw_core::Rect)> {
    use tracedraw_core::geometry::{Affine, Rect, Size};
    let (sx, sy) = tracedraw_core::document::transform_scale(shape.transform);
    if !(sx > 1e-9 && sy > 1e-9 && sx.is_finite() && sy.is_finite()) {
        return None;
    }
    let mut c = shape.clone();
    c.raster_fx = None;
    // A blend's steps are drawn beside the picture, not in it; a merge
    // mode is drawn with the picture, over what lies beneath it (#6144).
    c.effects.retain(|e| {
        !tracedraw_core::document::beside_picture(e)
            && !tracedraw_core::document::mixes_with_backdrop(e)
    });
    // Fountain fills lie on the page box, so they are turned and mirrored
    // the way the picture will be turned back on the page, or a turned or
    // mirrored object's gradient ran the wrong way in its picture (#3983).
    let local = Affine::scale_non_uniform(sx, sy);
    c.carry_fills(local * shape.transform.inverse(), Affine::IDENTITY);
    c.transform = local;
    let b = c.bounds();
    if !(b.width().is_finite() && b.height().is_finite()) || b.width() <= 0.0 && b.height() <= 0.0 {
        return None;
    }
    let stroke = c.stroke.as_ref().map(|s| s.width).unwrap_or(0.0);
    let m = 2.0 + stroke + 0.08 * b.width().max(b.height());
    let b = Rect::new(b.x0 - m, b.y0 - m, b.x1 + m, b.y1 + m);
    let mut zoom = dpi / 25.4;
    let pixels = b.width() * b.height() * zoom * zoom;
    if pixels > VECTOR_FX_MAX_PIXELS {
        zoom *= (VECTOR_FX_MAX_PIXELS / pixels).sqrt();
    }
    let w = (b.width() * zoom).ceil().max(1.0) as u32;
    let h = (b.height() * zoom).ceil().max(1.0) as u32;
    let mut tmp = tracedraw_core::Document::new("fx", Size::new(b.width(), b.height()));
    tmp.symbols = symbols.to_vec();
    c.transform = Affine::translate((-b.x0, -b.y0)) * c.transform;
    let page = tmp.pages[0].id;
    let layer = tmp.pages[0].layers[0].id;
    tmp.layer_mut(layer).ok()?.shapes.push(c);
    let pm = tracedraw_render::render_page(
        &tmp,
        page,
        &tracedraw_render::RenderOptions {
            width: w,
            height: h,
            view: tracedraw_render::ViewTransform {
                zoom,
                origin_x: 0.0,
                origin_y: h as f64,
                stretch_y: 1.0,
            },
            preview: None,
            wireframe: false,
            ..tracedraw_render::RenderOptions::default()
        },
    )?;
    let png = pm.encode_png().ok()?;
    let local = Rect::new(b.x0 / sx, b.y0 / sy, b.x1 / sx, b.y1 / sy);
    Some((png, w, h, local))
}

/// Bitmap effects on a vector object with their picture made, or `None`
/// when the object cannot be drawn.
pub fn vector_raster_fx(
    shape: &tracedraw_core::Shape,
    symbols: &[tracedraw_core::Symbol],
    effects: Vec<BitmapEffect>,
    auto_inflate: bool,
    dpi: f64,
) -> Option<Box<tracedraw_core::document::RasterFx>> {
    vector_raster_fx_until(shape, symbols, effects, auto_inflate, dpi, None)
}

/// [`vector_raster_fx`] that gives up (`None`) once `cancel` is raised,
/// checked between the picture and each effect.
pub fn vector_raster_fx_until(
    shape: &tracedraw_core::Shape,
    symbols: &[tracedraw_core::Symbol],
    effects: Vec<BitmapEffect>,
    auto_inflate: bool,
    dpi: f64,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Option<Box<tracedraw_core::document::RasterFx>> {
    use tracedraw_core::document::RasterFx;
    let mut target = shape.clone();
    target.raster_fx = Some(Box::new(RasterFx {
        effects: effects.clone(),
        rect: tracedraw_core::Rect::ZERO,
        width_px: 0,
        height_px: 0,
        png: Vec::new().into(),
        source: 0,
    }));
    let source = target.raster_source();
    let (png, w, h, rect) = vector_base(shape, symbols, dpi)?;
    let stack = BitmapFxStack {
        rect,
        width_px: w,
        height_px: h,
        png: png.into(),
        effects: effects.clone(),
    };
    let (img, rect) = render_stack(&stack, auto_inflate, cancel)?;
    let png = crate::bitmap_fx::encode(&img)?;
    Some(Box::new(RasterFx {
        effects,
        rect,
        width_px: img.width(),
        height_px: img.height(),
        png: png.into(),
        source,
    }))
}

/// Shapes may hold bitmap effects: everything but bitmaps (their own
/// effects), text being edited aside, and hidden helpers.
fn takes_vector_fx(kind: &tracedraw_core::document::ShapeKind) -> bool {
    !matches!(kind, tracedraw_core::document::ShapeKind::Bitmap { .. })
}

/// The negative of `c` in its own colour model: a CMYK colour stays
/// CMYK (white turns to black ink alone, black ink to no ink, cyan to
/// red) and a grey stays grey; other colours are inverted in RGB.
fn inverted_color(c: tracedraw_core::Color) -> tracedraw_core::Color {
    use tracedraw_core::Color;
    match c {
        Color::Cmyk { c, m, y, k } => {
            let [r, g, b] = [c, m, y].map(|v| 1.0 - (1.0 - v) * (1.0 - k));
            let k = 1.0 - r.max(g).max(b);
            let ink = |v: f32| {
                if k >= 1.0 {
                    0.0
                } else {
                    ((1.0 - v - k) / (1.0 - k)).clamp(0.0, 1.0)
                }
            };
            Color::Cmyk {
                c: ink(r),
                m: ink(g),
                y: ink(b),
                k,
            }
        }
        Color::Gray { v } => Color::Gray { v: 1.0 - v },
        c => {
            let [r, g, b] = c.to_rgb8();
            Color::rgb8(255 - r, 255 - g, 255 - b)
        }
    }
}

impl crate::app::App {
    /// Change the effects of the object `id`: a bitmap's (its original
    /// kept aside), or a vector object's (drawn as their picture).
    pub fn bitmap_fx_command(
        &self,
        id: tracedraw_core::ShapeId,
        f: impl FnOnce(&mut Vec<BitmapEffect>),
    ) -> Option<tracedraw_core::Command> {
        // The same making as the dialogs' live preview (`fx::preview`).
        self.fx_target(id)?.command(
            f,
            &self.doc().symbols,
            self.doc().metadata.auto_inflate_bitmaps(),
            vector_fx_dpi(&self.doc().metadata),
            None,
        )
    }

    /// Add an effect to every selected bitmap, in one undo step.
    /// Invert Colors on a vector object inverts its colours and keeps it
    /// a vector (#5041): as an effect on its picture it came out at the
    /// document's resolution, with jagged edges.
    pub fn add_bitmap_effect(&mut self, e: BitmapEffect) {
        let label = "Add Effect";
        let ids: Vec<_> = self.selection.clone();
        let mut cmds = Vec::new();
        let mut inverted = Vec::new();
        for id in ids {
            if e.id == "invert_colors" {
                if let Some(s) = self.colors_inverted(id) {
                    inverted.push((id, s));
                    continue;
                }
            }
            if let Some(c) = self.bitmap_fx_command(id, |list| list.push(e.clone())) {
                cmds.push(c);
            }
        }
        if !inverted.is_empty() {
            cmds.push(tracedraw_core::Command::ReplaceShapes {
                replacements: inverted,
            });
        }
        if cmds.is_empty() {
            return;
        }
        if let Err(err) = self.engine.run_batch(label, &cmds) {
            self.status = err.to_string();
        }
    }

    /// The vector object `id` with its colours inverted, when it holds no
    /// picture, has no bitmap effects (those stay effects, in order) and
    /// starts no blend.
    fn colors_inverted(&self, id: tracedraw_core::ShapeId) -> Option<tracedraw_core::Shape> {
        use tracedraw_core::document::ShapeKind;
        fn plain(s: &tracedraw_core::Shape) -> bool {
            s.raster_fx.is_none()
                && match &s.kind {
                    ShapeKind::Bitmap { .. } => false,
                    ShapeKind::Group { children } => children.iter().all(plain),
                    ShapeKind::ClipFrame { frame, contents } => {
                        plain(frame) && contents.iter().all(plain)
                    }
                    _ => true,
                }
        }
        let s = self.doc().find_shape(id)?;
        // The start of a blend keeps its end's colours: an effect on it.
        let blend = s
            .effects
            .iter()
            .any(|e| matches!(e, tracedraw_core::live::Effect::Blend { .. }));
        if blend || !plain(s) {
            return None;
        }
        let mut s = s.clone();
        crate::export::map_colors(&mut s, &inverted_color);
        Some(s)
    }

    /// A picture (bitmap object) is selected.
    pub fn selection_has_picture(&self) -> bool {
        self.selection.iter().any(|id| {
            self.doc().find_shape(*id).is_some_and(|s| {
                matches!(s.kind, tracedraw_core::document::ShapeKind::Bitmap { .. })
            })
        })
    }

    /// The pictures (bitmap objects) on every page and master layer, in
    /// groups and clip frames too, leaving out `skip`, locked objects and
    /// objects on locked layers, in the drawing's order.
    pub fn pictures_on_all_pages(
        &self,
        skip: &[tracedraw_core::ShapeId],
    ) -> Vec<tracedraw_core::ShapeId> {
        use tracedraw_core::document::ShapeKind;
        fn walk(
            s: &tracedraw_core::Shape,
            skip: &[tracedraw_core::ShapeId],
            out: &mut Vec<tracedraw_core::ShapeId>,
        ) {
            if s.locked {
                return;
            }
            match &s.kind {
                ShapeKind::Bitmap { .. } if !skip.contains(&s.id) => out.push(s.id),
                ShapeKind::Group { children } => {
                    for c in children {
                        walk(c, skip, out);
                    }
                }
                ShapeKind::ClipFrame { contents, .. } => {
                    for c in contents {
                        walk(c, skip, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for layer in self.doc().all_layers().filter(|l| !l.locked) {
            for s in &layer.shapes {
                walk(s, skip, &mut out);
            }
        }
        out
    }

    /// The effect `e` added to the pictures on every page that the
    /// selection left out (the effect dialogs' All pages, #1551): joined to
    /// the step just recorded for the selection when `join`, otherwise a
    /// step of its own ("Add Effect").
    pub fn add_bitmap_effect_on_all_pages(&mut self, e: BitmapEffect, join: bool) {
        let skip = self.selection.clone();
        let cmds: Vec<_> = self
            .pictures_on_all_pages(&skip)
            .into_iter()
            .filter_map(|id| self.bitmap_fx_command(id, |list| list.push(e.clone())))
            .collect();
        if cmds.is_empty() {
            return;
        }
        let done = if join {
            self.engine.amend_batch("Add Effect", &cmds)
        } else {
            self.engine.run_batch("Add Effect", &cmds)
        };
        match done {
            Ok(()) => {
                self.status =
                    crate::i18n::trf("status.fx_all_pages", &[("n", &cmds.len().to_string())]);
            }
            Err(err) => self.status = err.to_string(),
        }
    }

    /// The selected picture's effects can go to the other pictures:
    /// a selected picture has effects.
    pub fn can_apply_effects_to_all_pages(&self) -> bool {
        self.first_picture_with_effects().is_some()
    }

    fn first_picture_with_effects(&self) -> Option<tracedraw_core::ShapeId> {
        self.selection.iter().copied().find(|id| {
            self.doc().find_shape(*id).is_some_and(|s| {
                matches!(
                    &s.kind,
                    tracedraw_core::document::ShapeKind::Bitmap { fx: Some(st), .. }
                        if !st.effects.is_empty()
                )
            })
        })
    }

    /// Effects > Apply to Pictures on All Pages: every other picture on
    /// every page takes the effects of the first selected picture that has
    /// some (its own list replaced by them, the original pixels kept), as
    /// one undo step (#1551).
    pub fn apply_effects_to_all_pages(&mut self) {
        let Some(from) = self.first_picture_with_effects() else {
            return;
        };
        let effects = self.bitmap_effects(from);
        let cmds: Vec<_> = self
            .pictures_on_all_pages(&[from])
            .into_iter()
            .filter_map(|id| {
                if self.bitmap_effects(id) == effects {
                    return None;
                }
                let list = effects.clone();
                self.bitmap_fx_command(id, move |l| *l = list)
            })
            .collect();
        if cmds.is_empty() {
            self.status = crate::i18n::trf("status.fx_all_pages", &[("n", "0")]);
            return;
        }
        match self.engine.run_batch("Effects on All Pages", &cmds) {
            Ok(()) => {
                self.status =
                    crate::i18n::trf("status.fx_all_pages", &[("n", &cmds.len().to_string())]);
            }
            Err(err) => self.status = err.to_string(),
        }
    }

    /// Change the effect list of one bitmap, in one undo step.
    pub fn edit_bitmap_effects(
        &mut self,
        id: tracedraw_core::ShapeId,
        label: &'static str,
        f: impl FnOnce(&mut Vec<BitmapEffect>),
    ) {
        if let Some(cmd) = self.bitmap_fx_command(id, f) {
            if let Err(err) = self.engine.run_with_label(&cmd, label) {
                self.status = err.to_string();
            }
        }
    }

    /// Image > Bitmap Padding > Automatic, the same switch as
    /// Document Setup > General: effects rendered from now on that
    /// spread past the edges grow the bitmap first.
    pub fn set_auto_inflate_bitmaps(&mut self, on: bool) {
        let mut metadata = self.doc().metadata.clone();
        metadata.no_auto_inflate = !on;
        if metadata != self.doc().metadata {
            self.run(tracedraw_core::Command::SetMetadata { metadata });
        }
    }

    /// The effects of a bitmap.
    pub fn bitmap_effects(&self, id: tracedraw_core::ShapeId) -> Vec<BitmapEffect> {
        self.bitmap_fx_stack(id)
            .map(|s| s.effects)
            .unwrap_or_default()
    }

    /// A bitmap's original pixels and effects, when it has effects; for a
    /// vector object with bitmap effects, its picture without them (made
    /// once per state of the object) and the effects.
    pub fn bitmap_fx_stack(&self, id: tracedraw_core::ShapeId) -> Option<BitmapFxStack> {
        use tracedraw_core::document::ShapeKind;
        let s = self.doc().find_shape(id)?;
        match &s.kind {
            ShapeKind::Bitmap { fx: Some(st), .. } => Some((**st).clone()),
            ShapeKind::Bitmap { .. } => None,
            _ => {
                let fx = s.raster_fx.as_ref()?;
                let (png, w, h, rect) = self.vector_base_cached(s)?;
                Some(BitmapFxStack {
                    rect,
                    width_px: w,
                    height_px: h,
                    png,
                    effects: fx.effects.clone(),
                })
            }
        }
    }

    /// [`vector_base`] of `s`, kept for the last object asked about until
    /// it changes (the effect dialogs ask every frame). The picture is the
    /// object without its effects, so a change of the effects alone (the
    /// dialogs' live preview) keeps it.
    pub fn vector_base_cached(
        &self,
        s: &tracedraw_core::Shape,
    ) -> Option<(tracedraw_core::SharedBytes, u32, u32, tracedraw_core::Rect)> {
        let source = match &s.raster_fx {
            Some(_) => {
                let mut bare = s.clone();
                bare.raster_fx = None;
                bare.raster_source()
            }
            None => s.raster_source(),
        };
        let key = (s.id, source);
        if let Some((k, v)) = self.vector_fx_base.borrow().as_ref() {
            if *k == key {
                return Some(v.clone());
            }
        }
        let (png, w, h, rect) =
            vector_base(s, &self.doc().symbols, vector_fx_dpi(&self.doc().metadata))?;
        // Shared from here on: every frame that asks takes a pointer.
        let v = (png.into(), w, h, rect);
        *self.vector_fx_base.borrow_mut() = Some((key, v.clone()));
        Some(v)
    }

    /// Each frame: remake the picture of every object whose bitmap effects
    /// were made from an earlier state of it (moved nodes, a new colour,
    /// a scale), as part of the step that changed it.
    pub fn sync_raster_fx(&mut self) {
        fn walk(s: &tracedraw_core::Shape, dpi: f64, out: &mut Vec<tracedraw_core::Shape>) {
            if let Some(fx) = &s.raster_fx {
                // Made from an earlier state, or at another resolution than
                // the drawing's (it changed in Document Info).
                let pixels = f64::from(fx.width_px) * f64::from(fx.height_px);
                if fx.source != s.raster_source()
                    || (!fx.png.is_empty()
                        && needs_new_resolution(fx_picture_dpi(s, fx), dpi, pixels))
                {
                    out.push(s.clone());
                }
            }
            // Inside groups and clip frames too: a picture inside a clip
            // frame made from an earlier state was never made again (#4105).
            match &s.kind {
                tracedraw_core::document::ShapeKind::Group { children } => {
                    for c in children {
                        walk(c, dpi, out);
                    }
                }
                tracedraw_core::document::ShapeKind::ClipFrame { frame, contents } => {
                    walk(frame, dpi, out);
                    for c in contents {
                        walk(c, dpi, out);
                    }
                }
                _ => {}
            }
        }
        if !self.has_document() {
            return;
        }
        // What the check reads (the objects, their sources, the drawing's
        // resolution and auto-inflate setting) changes only with a new
        // revision, an undo or redo included, or another drawing.
        let state = (self.engine.instance(), self.engine.revision());
        if state == self.raster_fx_checked {
            return;
        }
        let dpi = vector_fx_dpi(&self.doc().metadata);
        let mut stale = Vec::new();
        for layer in self.doc().all_layers() {
            for s in &layer.shapes {
                walk(s, dpi, &mut stale);
            }
        }
        for s in stale {
            let Some(fx) = &s.raster_fx else { continue };
            let made = vector_raster_fx(
                &s,
                &self.doc().symbols,
                fx.effects.clone(),
                self.doc().metadata.auto_inflate_bitmaps(),
                dpi,
            );
            let cmd = tracedraw_core::Command::SetRasterFx {
                shape: s.id,
                fx: made.or_else(|| {
                    // Not drawable now: keep the effects, mark as made.
                    let mut f = fx.clone();
                    f.png = Default::default();
                    let mut t = s.clone();
                    t.raster_fx = Some(f.clone());
                    f.source = t.raster_source();
                    Some(f)
                }),
            };
            if let Err(e) = self.engine.amend(&cmd) {
                self.status = e.to_string();
            }
        }
        // The pictures just made are what the check would find next.
        self.raster_fx_checked = (self.engine.instance(), self.engine.revision());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgba};

    fn img() -> RgbaImage {
        ImageBuffer::from_fn(24, 20, |x, y| {
            Rgba([(x * 10) as u8, (y * 12) as u8, ((x + y) * 5) as u8, 255])
        })
    }

    /// Local Equalization at its first settings turned a picture of even
    /// colour near black, and darkened the even parts of a photo: what
    /// its tiles clipped off their histograms was dropped whenever it
    /// came to less than a pixel a level, which is always so for tiles
    /// of 20 pixels. An even picture stays about as light as it was, and
    /// a soft ramp keeps its light end.
    #[test]
    fn local_equalization_keeps_even_colour_as_light_as_it_was() {
        let e = new_effect("local_equalization");
        let mean = |i: &RgbaImage| {
            i.pixels().map(|p| p[0] as f64 + p[1] as f64 + p[2] as f64).sum::<f64>()
                / (i.width() * i.height() * 3) as f64
        };
        for level in [40u8, 128, 220] {
            let even: RgbaImage = ImageBuffer::from_pixel(120, 80, Rgba([level, level, level, 255]));
            let out = apply_effect(&even, &e);
            assert!(
                (mean(&out) - level as f64).abs() < 12.0,
                "level {level} came out {}",
                mean(&out)
            );
        }
        // A ramp with a little grain, as a photo's sky has.
        let ramp: RgbaImage = ImageBuffer::from_fn(200, 120, |x, y| {
            let g = (60 + x / 2 + (x * 7 + y * 13) % 5) as u8;
            Rgba([g, g, g, 255])
        });
        let out = apply_effect(&ramp, &e);
        assert!(mean(&out) > mean(&ramp) - 25.0, "{} from {}", mean(&out), mean(&ramp));
        let light = out.get_pixel(195, 60)[0];
        assert!(light > 120, "the light end came out {light}");
    }

    /// What an effect shows does not depend on the colour kept under
    /// fully transparent pixels. A cut-out whose clear part held green
    /// or black came out of 45 of the effects (Median, Emboss, Find
    /// Edges, Halftone, Crystallize, Mosaic and others) with that colour
    /// drawn into its edge as a fringe. Every effect gives the same
    /// picture whatever the clear pixels hold.
    #[test]
    fn the_colour_under_clear_pixels_does_not_show_in_any_effect() {
        let cut_out = |hidden: [u8; 3]| -> RgbaImage {
            ImageBuffer::from_fn(64, 48, |x, y| {
                let hole = (20..44).contains(&x) && (14..34).contains(&y);
                if hole || x >= 56 {
                    Rgba([hidden[0], hidden[1], hidden[2], 0])
                } else {
                    Rgba([(40 + x * 3) as u8, (60 + y * 4) as u8, (200 - x * 2) as u8, 255])
                }
            })
        };
        let (a, b) = (cut_out([0, 255, 0]), cut_out([255, 0, 255]));
        for s in catalog() {
            let e = new_effect(s.id);
            let (oa, ob) = (apply_effect(&a, &e), apply_effect(&b, &e));
            for (x, y, p) in oa.enumerate_pixels() {
                let q = ob.get_pixel(x, y);
                assert_eq!(p[3], q[3], "{}: alpha at {x},{y}", s.id);
                if p[3] > 0 {
                    assert_eq!(p, q, "{}: colour at {x},{y}", s.id);
                }
            }
        }
        // Nothing clear, or nothing showing: the picture goes as it is.
        assert!(util::shown_colour_under_clear(&img()).is_none());
        let clear: RgbaImage = ImageBuffer::from_pixel(8, 8, Rgba([9, 9, 9, 0]));
        assert!(util::shown_colour_under_clear(&clear).is_none());
        // The nearest colour that shows goes under each clear pixel.
        let two: RgbaImage = ImageBuffer::from_fn(9, 1, |x, _| match x {
            0 => Rgba([200, 0, 0, 255]),
            8 => Rgba([0, 0, 200, 255]),
            _ => Rgba([7, 7, 7, 0]),
        });
        let f = util::shown_colour_under_clear(&two).expect("filled");
        assert_eq!(*f.get_pixel(2, 0), Rgba([200, 0, 0, 0]));
        assert_eq!(*f.get_pixel(6, 0), Rgba([0, 0, 200, 0]));
    }

    #[test]
    fn every_effect_runs_keeps_size_and_has_names() {
        let src = img();
        let mut ids = std::collections::BTreeSet::new();
        for s in catalog() {
            assert!(ids.insert(s.id), "duplicate {}", s.id);
            let e = new_effect(s.id);
            let out = apply_effect(&src, &e);
            assert_eq!(out.dimensions(), src.dimensions(), "{}", s.id);
            // Extreme settings do not break it either.
            let mut hi = e.clone();
            for p in s.params {
                let v = match p.kind {
                    ParamKind::Range { max, .. } => max,
                    ParamKind::Angle { .. } => 359.0,
                    ParamKind::Choice { options, .. } => (options.len() - 1) as f64,
                    ParamKind::Check { .. } => 1.0,
                    ParamKind::Color { .. } => 16_777_215.0,
                };
                hi.params.insert(p.name.to_string(), v);
            }
            assert_eq!(
                apply_effect(&src, &hi).dimensions(),
                src.dimensions(),
                "{}",
                s.id
            );
            let mut lo = e.clone();
            for p in s.params {
                let v = match p.kind {
                    ParamKind::Range { min, .. } => min,
                    _ => 0.0,
                };
                lo.params.insert(p.name.to_string(), v);
            }
            assert_eq!(
                apply_effect(&src, &lo).dimensions(),
                src.dimensions(),
                "{}",
                s.id
            );
            assert!(
                crate::i18n::has_english(&format!("fx.{}", s.id)),
                "fx.{}",
                s.id
            );
            for p in s.params {
                assert!(
                    crate::i18n::has_english(&format!("fxp.{}", p.name)),
                    "fxp.{}",
                    p.name
                );
                if let ParamKind::Choice { options, .. } = p.kind {
                    for o in options {
                        assert!(crate::i18n::has_english(&format!("fxo.{o}")), "fxo.{o}");
                    }
                }
            }
        }
        assert!(ids.len() >= 80, "{}", ids.len());
        // Every effect is in a group.
        let grouped: usize = groups().iter().map(|g| g.1.len()).sum();
        assert_eq!(grouped, ids.len());
    }

    /// Largest channel difference between two images of one size.
    fn diff(a: &RgbaImage, b: &RgbaImage) -> u8 {
        a.pixels()
            .zip(b.pixels())
            .flat_map(|(p, q)| (0..4).map(move |c| p[c].abs_diff(q[c])))
            .max()
            .unwrap_or(0)
    }

    fn variance(i: &RgbaImage) -> f32 {
        let v: Vec<f32> = i.pixels().map(util::luma).collect();
        let m = v.iter().sum::<f32>() / v.len() as f32;
        v.iter().map(|x| (x - m) * (x - m)).sum::<f32>() / v.len() as f32
    }

    fn run(src: &RgbaImage, id: &str, set: &[(&str, f64)]) -> RgbaImage {
        let mut e = new_effect(id);
        for (k, v) in set {
            e.params.insert(k.to_string(), *v);
        }
        apply_effect(src, &e)
    }

    /// #4666: the photo settings of Image Adjustments each do what their
    /// name says, and left at 0 change nothing.
    #[test]
    fn photo_adjustments_do_what_they_say() {
        // A soft, hazy scene: a grey-lifted gradient with a little detail.
        let src: RgbaImage = ImageBuffer::from_fn(120, 80, |x, y| {
            let base = 90.0 + x as f32 * 0.6 + if (x / 3 + y / 3) % 2 == 0 { 6.0 } else { 0.0 };
            let v = |k: f32| util::clamp8(base * k + 40.0);
            Rgba([v(1.0), v(0.9), v(0.7), 255])
        });
        let at = |i: &RgbaImage, x: u32, y: u32| util::luma(i.get_pixel(x, y));
        let zero = run(&src, "image_adjustments", &[("exposure", 0.0), ("clarity", 0.0)]);
        assert_eq!(diff(&zero, &src), 0);
        // Exposure: a stop more light brightens every pixel.
        let ex = run(&src, "image_adjustments", &[("exposure", 50.0)]);
        assert!(ex.pixels().zip(src.pixels()).all(|(a, b)| util::luma(a) + 0.5 >= util::luma(b)));
        assert!(at(&ex, 60, 40) > at(&src, 60, 40) + 20.0);
        // Vibrance lifts the weak colours more than saturation would
        // lift them less: the pixel's spread of channels grows.
        let spread = |p: &Rgba<u8>| p[0].max(p[1]).max(p[2]) - p[0].min(p[1]).min(p[2]);
        let vib = run(&src, "image_adjustments", &[("vibrance", 80.0)]);
        assert!(spread(vib.get_pixel(60, 40)) > spread(src.get_pixel(60, 40)));
        // Texture and clarity raise the local contrast of the detail.
        let local = |i: &RgbaImage| (at(i, 60, 40) - at(i, 63, 40)).abs();
        for k in ["texture", "clarity"] {
            let more = run(&src, "image_adjustments", &[(k, 100.0)]);
            assert!(local(&more) > local(&src) + 1.0, "{k}");
            let less = run(&src, "image_adjustments", &[(k, -100.0)]);
            assert!(local(&less) < local(&src), "{k}");
        }
        // Dehaze deepens the lifted darks and widens the range.
        let range = |i: &RgbaImage| {
            let l: Vec<f32> = i.pixels().map(util::luma).collect();
            l.iter().cloned().fold(0.0, f32::max) - l.iter().cloned().fold(255.0, f32::min)
        };
        let clear = run(&src, "image_adjustments", &[("dehaze", 80.0)]);
        assert!(range(&clear) > range(&src) + 10.0);
        assert!(at(&clear, 0, 40) < at(&src, 0, 40));
        let hazier = run(&src, "image_adjustments", &[("dehaze", -80.0)]);
        assert!(range(&hazier) < range(&src));
        // A dark vignette darkens the corners, not the middle.
        let vig = run(&src, "image_adjustments", &[("vignette", -80.0)]);
        assert!(at(&vig, 1, 1) < at(&src, 1, 1) - 20.0);
        assert!((at(&vig, 60, 40) - at(&src, 60, 40)).abs() < 1.0);
        // Grain adds fine noise to a flat area.
        let flat: RgbaImage = ImageBuffer::from_pixel(40, 40, Rgba([128, 128, 128, 255]));
        let g = run(&flat, "image_adjustments", &[("grain", 60.0)]);
        assert!(variance(&g) > 4.0);
    }

    #[test]
    fn neutral_settings_leave_the_image_alone() {
        let src = img();
        for id in [
            "brightness_contrast_intensity",
            "color_balance",
            "gamma",
            "hue_saturation_lightness",
            "selective_color",
            "channel_mixer",
            "image_adjustments",
            "tone_curve",
            "contrast_enhancement",
        ] {
            let out = run(&src, id, &[]);
            assert!(diff(&src, &out) <= 1, "{id}: {}", diff(&src, &out));
        }
    }

    /// D#4341: Plastic and Etching visibly change a soft photo-like
    /// picture at their first settings, and more depth shows more relief.
    #[test]
    fn plastic_and_etching_show_on_a_soft_picture() {
        // A soft round shape over a gentle shading, as photos have.
        let soft: RgbaImage = ImageBuffer::from_fn(64, 64, |x, y| {
            let d = ((x as f32 - 32.0).powi(2) + (y as f32 - 32.0).powi(2)).sqrt();
            let blob = (1.0 - (d / 20.0).min(1.0)).powf(0.7) * 90.0;
            let v = (80.0 + x as f32 * 0.6 + blob) as u8;
            Rgba([v, v.saturating_sub(10), v.saturating_sub(25), 255])
        });
        // Pixels changed by more than a few shades.
        let changed = |a: &RgbaImage| {
            a.pixels()
                .zip(soft.pixels())
                .filter(|(p, q)| (0..3).any(|c| p[c].abs_diff(q[c]) > 12))
                .count()
        };
        let plastic = run(&soft, "plastic", &[]);
        assert!(changed(&plastic) > 64 * 64 / 10, "{}", changed(&plastic));
        let flat = run(&soft, "plastic", &[("depth", 1.0), ("highlight", 1.0)]);
        let deep = run(&soft, "plastic", &[("depth", 100.0)]);
        assert!(changed(&deep) > changed(&flat));
        // Etching: lit and shadowed sides of the shape differ clearly.
        let etched = run(&soft, "etching", &[]);
        let (l, r) = (etched.get_pixel(16, 32), etched.get_pixel(48, 32));
        assert!((util::luma(l) - util::luma(r)).abs() > 5.0);
        let spread = |i: &RgbaImage| {
            let v: Vec<f32> = i.pixels().map(util::luma).collect();
            v.iter().cloned().fold(0.0f32, f32::max) - v.iter().cloned().fold(255.0f32, f32::min)
        };
        assert!(spread(&etched) > 40.0, "{}", spread(&etched));
        // A flat picture stays even (no relief to show), with no stray
        // marks.
        let even: RgbaImage = ImageBuffer::from_pixel(16, 16, Rgba([120, 120, 120, 255]));
        let p = run(&even, "plastic", &[]);
        assert!(p.pixels().all(|q| q == p.get_pixel(0, 0)));
    }

    #[test]
    fn effects_do_what_their_names_say() {
        let src = img();
        // Inverting twice gives the image back.
        let inv = run(&src, "invert_colors", &[]);
        assert_eq!(run(&inv, "invert_colors", &[]), src);
        // Desaturate leaves grays; posterize to two levels leaves 0 and 255.
        assert!(run(&src, "desaturate", &[])
            .pixels()
            .all(|p| p[0] == p[1] && p[1] == p[2]));
        let two = run(&src, "posterize", &[("level", 2.0)]);
        assert!(two
            .pixels()
            .all(|p| (0..3).all(|c| p[c] == 0 || p[c] == 255)));
        // More brightness never darkens.
        let bright = run(
            &src,
            "brightness_contrast_intensity",
            &[("brightness", 50.0)],
        );
        assert!(bright
            .pixels()
            .zip(src.pixels())
            .all(|(a, b)| util::luma(a) + 0.5 >= util::luma(b)));
        assert!(diff(&bright, &src) > 20);
        // Blurs lower the contrast of a checkerboard, sharpening raises it.
        let checker: RgbaImage = ImageBuffer::from_fn(16, 16, |x, y| {
            if (x / 2 + y / 2) % 2 == 0 {
                Rgba([200, 200, 200, 255])
            } else {
                Rgba([60, 60, 60, 255])
            }
        });
        let v0 = variance(&checker);
        assert!(variance(&run(&checker, "gaussian_blur", &[("radius", 2.0)])) < v0 * 0.5);
        assert!(variance(&run(&checker, "unsharp_mask", &[("percentage", 200.0)])) > v0);
        // The median removes a lone speck.
        let mut speck: RgbaImage = ImageBuffer::from_pixel(9, 9, Rgba([100, 100, 100, 255]));
        speck.put_pixel(4, 4, Rgba([255, 255, 255, 255]));
        assert_eq!(run(&speck, "median", &[]).get_pixel(4, 4)[0], 100);
        // Colour changes keep transparency.
        let mut half = src.clone();
        for p in half.pixels_mut() {
            p[3] = 128;
        }
        for id in [
            "sepia_toning",
            "colorize",
            "hue_saturation_lightness",
            "tone_curve",
        ] {
            assert!(run(&half, id, &[]).pixels().all(|p| p[3] == 128), "{id}");
        }
        // A tone curve through (0, 255) and (255, 0) inverts.
        let mut e = new_effect("tone_curve");
        adjust::curve_into(
            &mut e.params,
            "rgb",
            &crate::bitmap_modes::ToneCurve::line(255.0, 0.0),
        );
        assert!(diff(&apply_effect(&src, &e), &inv) <= 1);
    }

    #[test]
    fn blurs_spread_colour_not_black_into_transparency() {
        let spot: RgbaImage = ImageBuffer::from_fn(30, 30, |x, y| {
            if (10..20).contains(&x) && (10..20).contains(&y) {
                Rgba([250, 40, 40, 255])
            } else {
                Rgba([0, 0, 0, 0])
            }
        });
        let cases: [(&str, &[(&str, f64)]); 6] = [
            ("gaussian_blur", &[("radius", 6.0)]),
            ("motion_blur", &[("distance", 12.0), ("direction", 30.0)]),
            ("low_pass", &[("radius", 4.0), ("percentage", 100.0)]),
            ("jagged_edges", &[("width", 3.0), ("height", 3.0)]),
            ("radial_blur", &[("amount", 60.0)]),
            ("zoom", &[("amount", 60.0)]),
        ];
        for (id, set) in cases {
            let out = run(&spot, id, set);
            assert!(out.pixels().any(|p| p[3] > 0 && p[3] < 255), "{id} spreads");
            for p in out.pixels().filter(|p| p[3] > 16) {
                assert!(p[0] > 225 && p[1] < 70, "{id}: {p:?}");
            }
        }
    }

    #[test]
    fn tone_curve_styles_gamma_freehand_and_balance() {
        use adjust::*;
        let mut v = BTreeMap::new();
        assert_eq!(curve_style(&v, "rgb"), 0);
        v.insert("rgblinear".to_string(), 1.0);
        assert_eq!(curve_style(&v, "rgb"), 1);
        set_curve_style(&mut v, "rgb", 3);
        assert_eq!((curve_style(&v, "rgb"), v["rgblinear"]), (3, 0.0));
        set_curve_style(&mut v, "r", 2);
        assert_eq!((curve_style(&v, "r"), v["rlinear"]), (2, 1.0));
        // Gamma 2 lifts 64 to about 128.
        v.insert("rgbgamma".to_string(), 2.0);
        let mut e = new_effect("tone_curve");
        e.params = v.clone();
        e.params.remove("rstyle");
        e.params.remove("rlinear");
        let gray: RgbaImage = ImageBuffer::from_pixel(2, 2, Rgba([64, 64, 64, 255]));
        let out = apply_effect(&gray, &e);
        assert!(
            (out.get_pixel(0, 0)[0] as i32 - 128).abs() <= 1,
            "{:?}",
            out.get_pixel(0, 0)
        );
        // Freehand: points every 4 levels and the last at 255.
        let lut: [f32; 256] = std::array::from_fn(|x| 255.0 - x as f32);
        let pts = freehand_points(&lut);
        assert_eq!(
            (pts.len(), pts[1], *pts.last().expect("points")),
            (65, (4.0, 251.0), (255.0, 0.0))
        );
        let c = crate::bitmap_modes::ToneCurve {
            points: pts,
            smooth: false,
        };
        let sm = smoothed(&c);
        assert_eq!((sm[0], sm[255]), (255.0, 0.0));
        assert!((sm[100] - 155.0).abs() < 0.5);
        // Auto Balance Tone stretches 50..200 to 0..255.
        let img: RgbaImage = ImageBuffer::from_fn(151, 4, |x, _| {
            let v = (50 + x) as u8;
            Rgba([v, v, v, 255])
        });
        let curves = balance_curves(&img, 0.005);
        assert!(curves[0].eval(50.0) < 1.0 && curves[0].eval(200.0) > 254.0);
        assert!((curves[1].eval(125.0) - 127.5).abs() < 1.0);
    }

    #[test]
    fn channel_lists_limit_levels_and_target_balance() {
        let gray: RgbaImage = ImageBuffer::from_pixel(2, 2, Rgba([64, 64, 64, 255]));
        let red_only = run(
            &gray,
            "contrast_enhancement",
            &[("channel", 1.0), ("input_high", 128.0)],
        );
        assert_eq!(red_only.get_pixel(0, 0).0, [128, 64, 64, 255]);
        let all = run(&gray, "contrast_enhancement", &[("input_high", 128.0)]);
        assert_eq!(all.get_pixel(0, 0).0, [128, 128, 128, 255]);
        // Sample 64 to target 128: green alone, then every channel.
        let set = [
            ("mid_sample", 0x404040 as f64),
            ("mid_target", 0x808080 as f64),
            ("channel", 2.0),
        ];
        assert_eq!(
            run(&gray, "target_balance", &set).get_pixel(0, 0).0,
            [64, 128, 64, 255]
        );
        let mut every = set.to_vec();
        every.push(("all_channels", 1.0));
        assert_eq!(
            run(&gray, "target_balance", &every).get_pixel(0, 0).0,
            [128, 128, 128, 255]
        );
    }

    /// Found by running every effect with every setting changed: with
    /// the samples left at black and white, the low and high targets of
    /// Target Balance did nothing (the ends of the line won over them),
    /// and the flips of Frame changed no frame.
    #[test]
    fn end_targets_and_frame_flips_do_something() {
        let ramp: RgbaImage = ImageBuffer::from_fn(256, 1, |x, _| {
            let v = x as u8;
            Rgba([v, v, v, 255])
        });
        let out = run(
            &ramp,
            "target_balance",
            &[
                ("high_target", 0xC0C0C0 as f64),
                ("low_target", 0x202020 as f64),
            ],
        );
        assert_eq!(out.get_pixel(255, 0).0, [192, 192, 192, 255]);
        assert_eq!(out.get_pixel(0, 0).0, [32, 32, 32, 255]);
        // Samples away from the ends leave black and white where they are.
        let out = run(
            &ramp,
            "target_balance",
            &[
                ("low_sample", 0x404040 as f64),
                ("low_target", 0x202020 as f64),
            ],
        );
        assert_eq!(out.get_pixel(0, 0).0, [0, 0, 0, 255]);
        assert_eq!(out.get_pixel(64, 0).0, [32, 32, 32, 255]);
        assert_eq!(out.get_pixel(255, 0).0, [255, 255, 255, 255]);

        let flat: RgbaImage = ImageBuffer::from_pixel(60, 40, Rgba([10, 20, 30, 255]));
        let (w, h) = flat.dimensions();
        for style in [2.0, 4.0] {
            let plain = run(&flat, "frame", &[("frame_style", style)]);
            let across = run(
                &flat,
                "frame",
                &[("frame_style", style), ("flip_horizontal", 1.0)],
            );
            let down = run(
                &flat,
                "frame",
                &[("frame_style", style), ("flip_vertical", 1.0)],
            );
            assert!(plain != across && plain != down, "style {style}");
            // The same frame, mirrored about the picture's middle.
            for y in 1..h {
                for x in 1..w {
                    assert_eq!(across.get_pixel(x, y), plain.get_pixel(w - x, y));
                    assert_eq!(down.get_pixel(x, y), plain.get_pixel(x, h - y));
                }
            }
        }
    }

    #[test]
    fn previews_scale_pixel_sizes_only() {
        let mut e = new_effect("unsharp_mask");
        e.params.insert("radius".into(), 10.0);
        let s = scaled(&e, 0.25);
        assert_eq!(s.params["radius"], 2.5);
        // Percentages stay; defaults scale too, but not below the minimum.
        assert_eq!(s.params.get("percentage"), None);
        let tiny = scaled(&new_effect("gaussian_blur"), 0.01);
        assert_eq!(tiny.params["radius"], 0.1);
        assert_eq!(scaled(&new_effect("no_such"), 0.5), new_effect("no_such"));
    }

    #[test]
    fn settings_fall_back_to_defaults_and_stay_in_range() {
        let s = spec("gaussian_blur").expect("gaussian blur");
        let mut v = BTreeMap::new();
        let p = P {
            spec: s,
            values: &v,
        };
        assert_eq!(p.f("radius"), 1.0);
        v.insert("radius".to_string(), 1e9);
        let p = P {
            spec: s,
            values: &v,
        };
        assert!(p.f("radius") <= 250.0);
        v.insert("radius".to_string(), f64::NAN);
        let p = P {
            spec: s,
            values: &v,
        };
        assert_eq!(p.f("radius"), 1.0);
        assert_eq!(p.f("no_such"), 0.0);
    }

    #[test]
    fn stacks_keep_the_original_and_inflate_for_spreading_effects() {
        let src = img();
        let png = crate::bitmap_fx::encode(&src).expect("png");
        let mut blur = new_effect("gaussian_blur");
        blur.params.insert("radius".into(), 3.0);
        let stack = BitmapFxStack {
            rect: tracedraw_core::Rect::new(0.0, 0.0, 24.0, 20.0),
            width_px: 24,
            height_px: 20,
            png: png.into(),
            effects: vec![blur.clone()],
        };
        let (out, rect) = render_stack(&stack, true, None).expect("renders");
        assert!(out.width() > 24 && rect.x0 < 0.0, "{:?}", rect);
        let (flat, r2) = render_stack(&stack, false, None).expect("renders");
        assert_eq!((flat.dimensions(), r2), ((24, 20), stack.rect));
        // Hidden effects do nothing.
        let mut hidden = stack.clone();
        hidden.effects[0].visible = false;
        let (same, _) = render_stack(&hidden, true, None).expect("renders");
        assert_eq!(same, src);
    }

    /// A blurred object inside a clip frame whose picture was made from an
    /// earlier state of it gets a new picture, as one on the layer does
    /// (#4105: the picture of the object as it was stayed).
    #[test]
    fn a_stale_picture_inside_a_clip_frame_is_made_again() {
        use tracedraw_core::document::ShapeKind;
        use tracedraw_core::Rect;
        let mut app = crate::app::App::headless();
        let sq = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(40.0, 40.0, 60.0, 60.0),
                radius: 0.0,
                corners: None,
            })
            .expect("square");
        let cmd = app
            .bitmap_fx_command(sq, |v| {
                let mut blur = new_effect("gaussian_blur");
                blur.params.insert("radius".into(), 10.0);
                v.push(blur);
            })
            .expect("blur");
        app.run(cmd);
        let fr = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 150.0, 150.0),
                radius: 0.0,
                corners: None,
            })
            .expect("frame");
        app.place_inside(vec![sq], fr);
        let mut clip = app.doc().find_shape(fr).expect("clip").clone();
        let ShapeKind::ClipFrame { contents, .. } = &mut clip.kind else {
            panic!("a clip frame");
        };
        // Its state changes under the picture (scaled to half).
        contents[0].transform = tracedraw_core::geometry::Affine::scale(0.5);
        let _ = app.engine.amend(&tracedraw_core::Command::ReplaceShapes {
            replacements: vec![(fr, clip)],
        });
        let stale = app.doc().find_shape(sq).expect("square").clone();
        assert_ne!(stale.raster_fx.as_ref().unwrap().source, stale.raster_source());
        app.sync_raster_fx();
        let s = app.doc().find_shape(sq).expect("square");
        assert_eq!(s.raster_fx.as_ref().unwrap().source, s.raster_source());
    }

    /// The bitmap effects check runs once per drawing state, not on
    /// every frame, and still follows an edit and its undo (#5910).
    #[test]
    fn the_bitmap_effects_check_runs_once_per_drawing_state() {
        use tracedraw_core::document::ShapeKind;
        use tracedraw_core::Rect;
        let mut app = crate::app::App::headless();
        let sq = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(40.0, 40.0, 60.0, 60.0),
                radius: 0.0,
                corners: None,
            })
            .expect("square");
        let cmd = app
            .bitmap_fx_command(sq, |v| {
                let mut blur = new_effect("gaussian_blur");
                blur.params.insert("radius".into(), 10.0);
                v.push(blur);
            })
            .expect("blur");
        app.run(cmd);
        app.sync_raster_fx();
        let state = (app.engine.instance(), app.engine.revision());
        assert_eq!(app.raster_fx_checked, state);
        // An unchanged frame leaves the drawing alone.
        app.sync_raster_fx();
        assert_eq!(app.engine.revision(), state.1);
        let fresh = |app: &crate::app::App| {
            let s = app.doc().find_shape(sq).expect("square");
            s.raster_fx.as_ref().unwrap().source == s.raster_source()
        };
        assert!(fresh(&app));
        let mut moved = app.doc().find_shape(sq).expect("square").clone();
        moved.transform = tracedraw_core::geometry::Affine::scale(0.5);
        app.run(tracedraw_core::Command::ReplaceShapes {
            replacements: vec![(sq, moved)],
        });
        assert!(!fresh(&app));
        app.sync_raster_fx();
        assert!(fresh(&app));
        app.undo();
        app.sync_raster_fx();
        assert!(fresh(&app));
    }

    /// A Gaussian blur on a vector object spreads past the object's box
    /// on the page: a view of only the blurred rim shows it as the whole
    /// page does (#4082: the picture was cut at the object's box, a hard
    /// edge round the blur).
    #[test]
    fn a_blurred_vector_object_is_not_cut_at_its_box() {
        use tracedraw_core::document::{Shape, ShapeKind};
        use tracedraw_core::geometry::{Rect, Size};
        let mut doc = tracedraw_core::Document::new("t", Size::new(100.0, 100.0));
        let mut sq = Shape::new(
            tracedraw_core::ShapeId(7),
            ShapeKind::Rect {
                rect: Rect::new(40.0, 40.0, 60.0, 60.0),
                radius: 0.0,
                corners: None,
            },
        );
        sq.fill = tracedraw_core::Fill::Solid(tracedraw_core::Color::BLACK);
        sq.stroke = None;
        let mut blur = new_effect("gaussian_blur");
        blur.params.insert("radius".into(), 40.0);
        sq.raster_fx = vector_raster_fx(&sq, &[], vec![blur], true, 150.0);
        let rect = sq.raster_fx.as_ref().expect("picture").rect;
        assert!(rect.x1 > 62.0, "the picture grows past the object: {rect:?}");
        let page = doc.pages[0].id;
        let layer = doc.pages[0].layers[0].id;
        doc.layer_mut(layer).unwrap().shapes.push(sq);
        let zoom = 4.0;
        let alpha_at = |x0: f64, w: u32, x: f64, y: f64| {
            let pm = tracedraw_render::render_page(
                &doc,
                page,
                &tracedraw_render::RenderOptions {
                    width: w,
                    height: 400,
                    view: tracedraw_render::ViewTransform {
                        zoom,
                        origin_x: -x0 * zoom,
                        origin_y: 400.0,
                        stretch_y: 1.0,
                    },
                    preview: None,
                    wireframe: false,
                    ..tracedraw_render::RenderOptions::default()
                },
            )
            .expect("renders");
            let px = ((x - x0) * zoom) as u32;
            let py = (400.0 - y * zoom) as u32;
            pm.pixel(px, py).expect("inside").alpha()
        };
        let whole = alpha_at(0.0, 400, 63.5, 50.0);
        assert!(whole > 0, "the blur reaches past the box");
        let rim = alpha_at(63.0, 36, 63.5, 50.0);
        assert_eq!(rim, whole, "a view of the rim alone shows it too");
    }

    #[test]
    fn effects_are_added_edited_and_removed_in_single_steps() {
        use tracedraw_core::document::ShapeKind;
        let mut app = crate::app::App::headless();
        let src = img();
        let png = crate::bitmap_fx::encode(&src).expect("png");
        let id = app
            .new_shape(ShapeKind::Bitmap {
                rect: tracedraw_core::Rect::new(0.0, 0.0, 24.0, 20.0),
                width_px: 24,
                height_px: 20,
                png: png.clone().into(),
                fx: None,
            })
            .expect("bitmap");
        app.select(vec![id]);
        let depth = app.engine.history_labels().0.len();
        app.add_bitmap_effect(new_effect("invert_colors"));
        assert_eq!(app.engine.history_labels().0.len(), depth + 1);
        assert_eq!(app.bitmap_effects(id).len(), 1);
        let shown = |app: &crate::app::App| match &app.doc().find_shape(id).expect("bitmap").kind {
            ShapeKind::Bitmap { png, .. } => crate::bitmap_fx::decode(png).expect("png"),
            _ => panic!(),
        };
        assert_eq!(shown(&app).get_pixel(0, 0)[0], 255);
        // Hide it: the original shows again.
        app.edit_bitmap_effects(id, "Hide Effect", |l| l[0].visible = false);
        assert_eq!(shown(&app), src);
        // Remove it: no stack left.
        app.edit_bitmap_effects(id, "Delete Effect", |l| l.clear());
        assert!(matches!(
            app.doc().find_shape(id).expect("bitmap").kind,
            ShapeKind::Bitmap { fx: None, .. }
        ));
        app.undo();
        app.undo();
        assert_eq!(shown(&app).get_pixel(0, 0)[0], 255);
    }

    #[test]
    fn auto_inflate_is_a_document_switch() {
        use tracedraw_core::document::ShapeKind;
        let mut app = crate::app::App::headless();
        let png = crate::bitmap_fx::encode(&img()).expect("png");
        let id = app
            .new_shape(ShapeKind::Bitmap {
                rect: tracedraw_core::Rect::new(0.0, 0.0, 24.0, 20.0),
                width_px: 24,
                height_px: 20,
                png: png.into(),
                fx: None,
            })
            .expect("bitmap");
        app.select(vec![id]);
        assert!(app.doc().metadata.auto_inflate_bitmaps());
        app.set_auto_inflate_bitmaps(false);
        assert!(!app.doc().metadata.auto_inflate_bitmaps());
        let size = |app: &crate::app::App| match &app.doc().find_shape(id).expect("bitmap").kind {
            ShapeKind::Bitmap {
                width_px,
                height_px,
                ..
            } => (*width_px, *height_px),
            _ => (0, 0),
        };
        let mut blur = new_effect("gaussian_blur");
        blur.params.insert("radius".into(), 4.0);
        app.add_bitmap_effect(blur.clone());
        assert_eq!(size(&app), (24, 20));
        // Back on: the next change renders the stack grown.
        app.set_auto_inflate_bitmaps(true);
        app.edit_bitmap_effects(id, "Edit Effect", |l| l[0] = blur);
        assert_eq!(size(&app), (24 + 16, 20 + 16));
        app.undo();
        app.undo();
        assert!(!app.doc().metadata.auto_inflate_bitmaps());
    }

    fn red_rect_app() -> (crate::app::App, tracedraw_core::ShapeId) {
        use tracedraw_core::{document::ShapeKind, geometry::Rect, Color, Command, Fill};
        let mut app = crate::app::App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(20.0, 20.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.run(Command::SetFill {
            shapes: vec![id],
            fill: Fill::Solid(Color::rgb8(220, 20, 20)),
        });
        app.select(vec![id]);
        (app, id)
    }

    fn pixel_at(app: &crate::app::App, x_mm: f64, y_mm: f64) -> [u8; 4] {
        let doc = app.doc();
        let pid = doc.pages[0].id;
        let pm = tracedraw_render::render_page_image(doc, pid, 25.4).expect("render");
        let h = pm.height() as f64;
        let px = pm
            .pixel(x_mm as u32, (h - y_mm) as u32)
            .expect("in the page")
            .demultiply();
        [px.red(), px.green(), px.blue(), px.alpha()]
    }

    /// #6144: an object with a bitmap Gaussian blur and a uniform
    /// transparency in a merge mode mixes with what lies beneath it in
    /// that mode: each mode its own colour, the blur kept. The picture
    /// was made with the merge mode on nothing, so every mode looked like
    /// Normal.
    #[test]
    fn a_blurred_pictures_merge_mode_mixes_with_the_backdrop() {
        use tracedraw_core::geometry::Rect;
        use tracedraw_core::live::MergeMode;
        use tracedraw_core::{Color, Fill, ShapeKind};
        let mut app = crate::app::App::headless();
        let rect = |app: &mut crate::app::App, r: Rect, c: Color| {
            let id = app
                .new_shape(ShapeKind::Rect {
                    rect: r,
                    radius: 0.0,
                    corners: None,
                })
                .expect("rect");
            app.select(vec![id]);
            app.apply_fill(Fill::Solid(c));
            app.apply_outline_color(None);
            id
        };
        rect(&mut app, Rect::new(10.0, 10.0, 90.0, 90.0), Color::rgb8(120, 40, 30));
        let top = rect(&mut app, Rect::new(30.0, 30.0, 70.0, 70.0), Color::rgb8(200, 120, 100));
        let mut blur = super::new_effect("gaussian_blur");
        blur.params.insert("radius".into(), 6.0);
        app.add_bitmap_effect(blur);
        let mut seen = Vec::new();
        for merge in [MergeMode::Normal, MergeMode::Multiply, MergeMode::Add, MergeMode::Difference] {
            app.select(vec![top]);
            let set = crate::effects_ui::TransparencySettings {
                kind: 0,
                amount: 50.0,
                merge,
                target: 2,
                ..Default::default()
            };
            use crate::mixed::TransparencyField as F;
            app.patch_transparency(&set, &[F::Kind, F::Amount, F::Merge, F::Target]);
            app.sync_raster_fx();
            assert!(app.doc().find_shape(top).and_then(|s| s.picture()).is_some());
            seen.push((merge, pixel_at(&app, 50.0, 50.0)));
        }
        for (i, (m, p)) in seen.iter().enumerate() {
            for (n, q) in &seen[i + 1..] {
                assert_ne!(p[..3], q[..3], "{m:?} and {n:?} look alike: {seen:?}");
            }
        }
        // Multiply darkens the backdrop, Add lightens it.
        let (normal, multiply, add) = (seen[0].1, seen[1].1, seen[2].1);
        assert!(multiply[0] < normal[0] && add[0] > normal[0], "{seen:?}");
    }

    #[test]
    fn imported_gaussian_blur_is_listed_editable_and_cached() {
        let (doc, _) = tracedraw_cdr::open_bytes(
            include_bytes!("../../../../crates/cdr/tests/fixtures/gaussian-blur.cdr"),
            "Gaussian control",
        )
        .unwrap();
        let id = doc
            .all_layers()
            .flat_map(|l| &l.shapes)
            .find(|s| s.raster_fx.is_some())
            .unwrap()
            .id;
        let mut app = crate::app::App::headless();
        app.engine.replace(doc);
        app.select(vec![id]);
        assert_eq!(app.bitmap_effects(id)[0].params["radius"], 15.0);
        app.sync_raster_fx();
        let before = app.doc().find_shape(id).unwrap().raster_fx.clone().unwrap();
        assert!(!before.png.is_empty());
        app.sync_raster_fx();
        assert_eq!(
            app.doc().find_shape(id).unwrap().raster_fx.as_ref(),
            Some(&before)
        );
        app.edit_bitmap_effects(id, "Edit Effect", |effects| {
            effects[0].params.insert("radius".into(), 5.0);
        });
        assert_eq!(app.bitmap_effects(id)[0].params["radius"], 5.0);
        app.undo();
        assert_eq!(app.bitmap_effects(id)[0].params["radius"], 15.0);
    }

    #[test]
    fn bitmap_effects_on_a_vector_object_draw_its_picture() {
        let (mut app, id) = red_rect_app();
        assert_eq!(pixel_at(&app, 40.0, 30.0)[..3], [220, 20, 20]);
        // Put on as an effect (Invert Colors itself recolours a vector).
        app.edit_bitmap_effects(id, "Add Effect", |l| l.push(new_effect("invert_colors")));
        let s = app.doc().find_shape(id).expect("shape").clone();
        // Still a rectangle, drawn as its inverted picture.
        assert!(matches!(
            s.kind,
            tracedraw_core::document::ShapeKind::Rect { .. }
        ));
        let fx = s.raster_fx.clone().expect("effects");
        assert_eq!(fx.effects.len(), 1);
        assert!(!fx.png.is_empty());
        assert_eq!(fx.source, s.raster_source());
        let p = pixel_at(&app, 40.0, 30.0);
        assert!(p[0] < 60 && p[1] > 200 && p[2] > 200, "{p:?}");
        // The Properties docker lists it like a bitmap's.
        assert_eq!(app.bitmap_effects(id).len(), 1);
        assert!(app.bitmap_fx_stack(id).is_some());
        // Hidden: drawn as itself again.
        app.edit_bitmap_effects(id, "Show or Hide Effect", |l| l[0].visible = false);
        assert_eq!(pixel_at(&app, 40.0, 30.0)[..3], [220, 20, 20]);
        app.edit_bitmap_effects(id, "Show or Hide Effect", |l| l[0].visible = true);
        // Undo takes back the showing, the hiding, then the effect.
        app.undo();
        app.undo();
        assert!(app.doc().find_shape(id).expect("shape").raster_fx.is_some());
        app.undo();
        assert!(app.doc().find_shape(id).expect("shape").raster_fx.is_none());
        assert_eq!(pixel_at(&app, 40.0, 30.0)[..3], [220, 20, 20]);
    }

    /// A CMYK or grey colour inverts in its own model: white to black
    /// ink alone and back, cyan to red, no turn to RGB (#6765).
    #[test]
    fn inverting_cmyk_colours_keeps_them_cmyk() {
        use tracedraw_core::Color;
        let cmyk = |c, m, y, k| Color::Cmyk { c, m, y, k };
        let pairs = [
            (cmyk(0.0, 0.0, 0.0, 0.0), cmyk(0.0, 0.0, 0.0, 1.0)),
            (cmyk(0.0, 0.0, 0.0, 1.0), cmyk(0.0, 0.0, 0.0, 0.0)),
            (cmyk(1.0, 0.0, 0.0, 0.0), cmyk(0.0, 1.0, 1.0, 0.0)),
            (cmyk(0.0, 0.0, 0.0, 0.25), cmyk(0.0, 0.0, 0.0, 0.75)),
        ];
        for (c, negative) in pairs {
            assert_eq!(inverted_color(c), negative);
        }
        assert_eq!(inverted_color(Color::Gray { v: 0.2 }), Color::Gray { v: 0.8 });
    }

    /// Invert Colors on a vector object inverts its colours and keeps it
    /// sharp, in one step; on a picture it stays an effect (#5041).
    #[test]
    fn invert_colors_keeps_a_vector_object_vector() {
        use tracedraw_core::{Color, Fill};
        let (mut app, id) = red_rect_app();
        let steps = app.engine.history_labels().0.len();
        app.add_bitmap_effect(new_effect("invert_colors"));
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        let s = app.doc().find_shape(id).expect("shape").clone();
        assert!(s.raster_fx.is_none(), "no picture of it");
        assert!(matches!(
            s.kind,
            tracedraw_core::document::ShapeKind::Rect { .. }
        ));
        assert_eq!(s.fill, Fill::Solid(Color::rgb8(35, 235, 235)));
        assert_eq!(pixel_at(&app, 40.0, 30.0)[..3], [35, 235, 235]);
        app.undo();
        assert_eq!(pixel_at(&app, 40.0, 30.0)[..3], [220, 20, 20]);
    }

    #[test]
    fn the_picture_follows_the_object_and_flattens_to_a_bitmap() {
        use tracedraw_core::{geometry::Affine, Color, Command, Fill};
        let (mut app, id) = red_rect_app();
        // Put on as an effect (Invert Colors itself recolours a vector).
        app.edit_bitmap_effects(id, "Add Effect", |l| l.push(new_effect("invert_colors")));
        let made = app.doc().find_shape(id).unwrap().raster_fx.clone().unwrap();
        // A move keeps the picture (it lives in the object's own space).
        app.run(Command::TransformShapes {
            shapes: vec![id],
            transform: Affine::translate((50.0, 50.0)),
        });
        app.sync_raster_fx();
        assert_eq!(
            app.doc().find_shape(id).unwrap().raster_fx.as_ref(),
            Some(&made)
        );
        let p = pixel_at(&app, 90.0, 80.0);
        assert!(p[0] < 60 && p[1] > 200, "{p:?}");
        // A new colour makes it again, in the same step.
        app.run(Command::SetFill {
            shapes: vec![id],
            fill: Fill::Solid(Color::rgb8(0, 0, 255)),
        });
        let stale = app.doc().find_shape(id).unwrap().clone();
        assert_ne!(
            stale.raster_fx.as_ref().unwrap().source,
            stale.raster_source()
        );
        app.sync_raster_fx();
        let s = app.doc().find_shape(id).unwrap().clone();
        assert_eq!(s.raster_fx.as_ref().unwrap().source, s.raster_source());
        let p = pixel_at(&app, 90.0, 80.0);
        assert!(
            p[0] > 200 && p[1] > 200 && p[2] < 60,
            "inverted blue is yellow: {p:?}"
        );
        // Flatten Effects: a bitmap in its place, looking the same.
        app.select(vec![id]);
        app.flatten_effects();
        let s = app.doc().find_shape(id).unwrap().clone();
        assert!(matches!(
            s.kind,
            tracedraw_core::document::ShapeKind::Bitmap { .. }
        ));
        assert!(s.raster_fx.is_none());
        let p = pixel_at(&app, 90.0, 80.0);
        assert!(p[0] > 200 && p[1] > 200 && p[2] < 60, "{p:?}");
        // Exports draw the picture too.
        let svg = tracedraw_io::svg::page_to_svg(app.doc(), 0);
        assert!(svg.contains("<image"));
    }

    /// A bitmap effect on the start of a blend leaves the blend drawn: its
    /// steps stay vector objects around the picture (#1043).
    #[test]
    fn a_blend_keeps_its_steps_when_its_start_gets_a_bitmap_effect() {
        use tracedraw_core::live::{BlendOptions, Effect};
        use tracedraw_core::{geometry::Affine, Color, Command, Fill};
        let (mut app, id) = red_rect_app();
        let mut end = app.doc().find_shape(id).unwrap().clone();
        end.transform = Affine::translate((100.0, 0.0));
        end.fill = Fill::Solid(Color::rgb8(20, 20, 220));
        let blend = |end: &tracedraw_core::Shape| Effect::Blend {
            end: Box::new(end.clone()),
            steps: 2,
            accel_objects: 0.0,
            accel_colors: 0.0,
            rotation: 0.0,
            path: None,
            rotate_on_path: false,
            end_id: None,
            options: BlendOptions::default(),
        };
        app.run(Command::SetEffectStack {
            shape: id,
            effects: vec![blend(&end)],
            parked: Vec::new(),
        });
        let step = pixel_at(&app, 75.0, 30.0);
        assert!(step[2] > 60 && step[1] < 60, "a step between: {step:?}");
        app.add_bitmap_effect(new_effect("invert_colors"));
        // The start is its inverted picture, the step and the end as they were.
        let p = pixel_at(&app, 30.0, 30.0);
        assert!(p[0] < 60 && p[1] > 200 && p[2] > 200, "{p:?}");
        assert_eq!(pixel_at(&app, 75.0, 30.0), step);
        assert_eq!(pixel_at(&app, 140.0, 30.0)[..3], [20, 20, 220]);
        // The picture holds the start alone: a new end does not make it again.
        let made = app.doc().find_shape(id).unwrap().raster_fx.clone().unwrap();
        end.transform = Affine::translate((120.0, 0.0));
        app.run(Command::SetEffectStack {
            shape: id,
            effects: vec![blend(&end)],
            parked: Vec::new(),
        });
        app.sync_raster_fx();
        let s = app.doc().find_shape(id).unwrap().clone();
        assert_eq!(s.raster_fx.as_ref(), Some(&made));
        assert_eq!(pixel_at(&app, 170.0, 30.0)[..3], [20, 20, 220]);
        // Exports draw the steps too.
        let svg = tracedraw_io::svg::page_to_svg(app.doc(), 0);
        assert!(svg.contains("<image"));
        assert!(svg.matches("<path").count() + svg.matches("<rect").count() >= 3);
    }
}

#[cfg(test)]
mod resolution_tests {
    /// Effects on vector objects are drawn at the drawing's rendering
    /// resolution, and made again when it changes (#382).
    #[test]
    fn vector_effects_follow_the_rendering_resolution() {
        use tracedraw_core::geometry::Rect;
        let mut app = crate::app::App::headless();
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        app.apply_fill(tracedraw_core::Fill::Solid(tracedraw_core::Color::BLACK));
        app.add_bitmap_effect(super::new_effect("rotate_3d"));
        let dpi_of = |app: &crate::app::App| {
            let s = app.doc().find_shape(id).cloned().expect("shape");
            let fx = s.raster_fx.clone().expect("fx");
            super::fx_picture_dpi(&s, &fx)
        };
        assert!((dpi_of(&app) - 300.0).abs() < 15.0, "{}", dpi_of(&app));
        let mut md = app.doc().metadata.clone();
        md.resolution_dpi = 600.0;
        app.run(tracedraw_core::Command::SetMetadata { metadata: md });
        app.sync_raster_fx();
        assert!((dpi_of(&app) - 600.0).abs() < 30.0, "{}", dpi_of(&app));
        // Nothing more to make at that resolution.
        let rev = app.engine.revision();
        app.sync_raster_fx();
        assert_eq!(app.engine.revision(), rev);
        assert!(super::needs_new_resolution(300.0, 600.0, 1e6));
        assert!(!super::needs_new_resolution(300.0, 1200.0, 2e6));
        assert!(!super::needs_new_resolution(590.0, 600.0, 1e6));
    }
}
