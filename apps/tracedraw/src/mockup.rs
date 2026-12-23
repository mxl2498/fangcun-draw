//! Mockup (Effects > Mockup): the selected design laid on a product photo
//! to show a client how the print will look. The background is one of
//! the ready product photos (a T-shirt, a mug, a bottle, a bag, a cushion,
//! a poster, a shop sign, a van, business cards, a flyer, a flag, a phone
//! case, a box), any object of the drawing (a picture, a drawn product, a
//! group), a picture file, or a template the user saved.
//!
//! Each print area is a surface on the background: the product's own, or
//! four corners in perspective that can also wrap round a cylinder, sag
//! in an arc and bulge in the middle. Every area takes the design (or one
//! selected object each) with its own fit, size, place and turn, merge
//! mode, opacity, light, folds and grain, and can be clipped to the area
//! or to the product's outline.
//!
//! The design is grouped and given live effects, all of them editable
//! afterwards like any other: a Mesh Envelope that bends it onto the
//! surface, Displace with the background's own lightness, so the print
//! follows the cloth's folds and takes its shadows and highlights, and
//! transparency with a merge mode so the texture shows through the ink.
//! The background and the designs make one group, one undo step, that
//! remembers its settings. The ready photos are drawn by
//! `mockup_photos`, in the program itself: nothing to license, no brand.
//! [`App::mockup_image`] renders the result as a JPG or PNG to send for
//! approval, with an optional caption.

use crate::app::App;
use crate::mockup_photos as ph;
use tracedraw_core::geometry::{Affine, Point, Rect, Shape as _};
use tracedraw_core::live::{Effect, MergeMode, SurfaceMap, SurfaceShade};
use tracedraw_core::geometry::BezPath;
use tracedraw_core::{Color, Command, Fill, Shape, ShapeId, ShapeKind};
use serde::{Deserialize, Serialize};

/// The data key a mockup group carries, with its template's id.
pub const DATA_KEY: &str = "mockup";

/// The photo's width in pixels when placed.
pub const PHOTO_PX: u32 = 1600;

/// The grid of the mesh that bends the design.
const MESH: u8 = 8;

/// How the design lies on the product's surface, in photo grid units
/// (see [`ph::REF_W`]); `u` runs left to right and `v` top to bottom
/// across the print area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Surface {
    /// A flat print area in perspective: its corners top left, top
    /// right, bottom right, bottom left; `bulge` (a fraction) brings the
    /// middle forward, as on a cushion or a chest.
    Plane { corners: [(f32, f32); 4], bulge: f32 },
    /// Round a cylinder standing up: its axis at `cx`, its radius `r`,
    /// the area from `top` to `bottom` (on the axis), the ellipse of a
    /// level line `ry` deep, `span` degrees of it facing the eye.
    Cylinder {
        cx: f32,
        top: f32,
        bottom: f32,
        r: f32,
        ry: f32,
        span: f32,
    },
    /// The waving cloth of the flag photo.
    Flag { corners: [(f32, f32); 4] },
    /// A print area of four corners in perspective (top left, top right,
    /// bottom right, bottom left) that wraps round a cylinder `wrap`
    /// degrees of which face the eye (0: flat; across, the points crowd
    /// to the sides as `sin`), sags in the middle by `arc` of its height
    /// (a level line of a cylinder seen from above) and bulges by `bulge`.
    Quad {
        corners: [(f32, f32); 4],
        bulge: f32,
        wrap: f32,
        arc: f32,
    },
}

impl Surface {
    /// The photo point at `(u, v)` of the print area.
    pub fn at(&self, u: f32, v: f32) -> (f32, f32) {
        match *self {
            Surface::Plane { corners, bulge } => {
                let (x, y) = square_to_quad(&corners, u, v);
                if bulge == 0.0 {
                    return (x, y);
                }
                let (cx, cy) = square_to_quad(&corners, 0.5, 0.5);
                let k = 1.0 + bulge * (std::f32::consts::PI * u).sin() * (std::f32::consts::PI * v).sin();
                (cx + (x - cx) * k, cy + (y - cy) * k)
            }
            Surface::Cylinder {
                cx,
                top,
                bottom,
                r,
                ry,
                span,
            } => {
                let t = (u - 0.5) * span.to_radians();
                (cx + r * t.sin(), top + (bottom - top) * v + ry * t.cos())
            }
            Surface::Flag { corners } => {
                let (x, y) = square_to_quad(&corners, u, v);
                let along = ((x - corners[0].0) / (corners[1].0 - corners[0].0).max(1.0)).clamp(0.0, 1.0);
                (x, y + ph::flag_wave(along))
            }
            Surface::Quad {
                corners,
                bulge,
                wrap,
                arc,
            } => {
                let half = (wrap.clamp(0.0, 179.0) / 2.0).to_radians();
                let (across, sag) = if half > 1e-3 {
                    let t = (u - 0.5) * 2.0 * half;
                    (
                        0.5 + 0.5 * t.sin() / half.sin(),
                        (t.cos() - half.cos()) / (1.0 - half.cos()),
                    )
                } else {
                    (u, 1.0 - (2.0 * u - 1.0).powi(2))
                };
                let (x, mut y) = square_to_quad(&corners, across, v);
                if arc != 0.0 {
                    let h = square_to_quad(&corners, across, 1.0).1 - square_to_quad(&corners, across, 0.0).1;
                    y += arc * h * sag;
                }
                if bulge == 0.0 {
                    return (x, y);
                }
                let (cx, cy) = square_to_quad(&corners, 0.5, 0.5);
                let k = 1.0 + bulge * (std::f32::consts::PI * u).sin() * (std::f32::consts::PI * v).sin();
                (cx + (x - cx) * k, cy + (y - cy) * k)
            }
        }
    }

    /// The area's outline, `n` points a side, clockwise from the top left.
    pub fn ring(&self, n: u32) -> Vec<(f32, f32)> {
        let n = n.max(1);
        let f = |i: u32| i as f32 / n as f32;
        let mut out = Vec::with_capacity(4 * n as usize);
        out.extend((0..n).map(|i| self.at(f(i), 0.0)));
        out.extend((0..n).map(|i| self.at(1.0, f(i))));
        out.extend((0..n).map(|i| self.at(1.0 - f(i), 1.0)));
        out.extend((0..n).map(|i| self.at(0.0, 1.0 - f(i))));
        out
    }

    /// The same area as four corners that can be dragged, as fractions of
    /// the photo (see [`AreaShape::Quad`]), exactly the same surface for a
    /// plane and a cylinder, the flag's corners without its wave.
    pub fn to_quad(&self) -> AreaShape {
        let frac = |(x, y): (f32, f32)| (x / ph::REF_W, y / ph::REF_H);
        match *self {
            Surface::Plane { corners, bulge } => AreaShape::Quad {
                corners: corners.map(frac),
                bulge,
                wrap: 0.0,
                arc: 0.0,
            },
            Surface::Flag { corners } => AreaShape::Quad {
                corners: corners.map(frac),
                bulge: 0.0,
                wrap: 0.0,
                arc: 0.0,
            },
            Surface::Quad {
                corners,
                bulge,
                wrap,
                arc,
            } => AreaShape::Quad {
                corners: corners.map(frac),
                bulge,
                wrap,
                arc,
            },
            Surface::Cylinder {
                cx,
                top,
                bottom,
                r,
                ry,
                span,
            } => {
                let half = (span / 2.0).to_radians();
                let (dx, dy) = (r * half.sin(), ry * half.cos());
                AreaShape::Quad {
                    corners: [
                        (cx - dx, top + dy),
                        (cx + dx, top + dy),
                        (cx + dx, bottom + dy),
                        (cx - dx, bottom + dy),
                    ]
                    .map(frac),
                    bulge: 0.0,
                    wrap: span,
                    arc: if bottom > top { ry * (1.0 - half.cos()) / (bottom - top) } else { 0.0 },
                }
            }
        }
    }
}

/// The unit square mapped onto a quadrilateral in perspective (corners
/// top left, top right, bottom right, bottom left).
pub fn square_to_quad(q: &[(f32, f32); 4], u: f32, v: f32) -> (f32, f32) {
    let [(x0, y0), (x1, y1), (x2, y2), (x3, y3)] = q.map(|(x, y)| (f64::from(x), f64::from(y)));
    let (u, v) = (f64::from(u), f64::from(v));
    let (sx, sy) = (x0 - x1 + x2 - x3, y0 - y1 + y2 - y3);
    let (a, b, c, d, e, f, g, h);
    if sx.abs() < 1e-9 && sy.abs() < 1e-9 {
        (a, b, c, d, e, f, g, h) = (x1 - x0, x3 - x0, x0, y1 - y0, y3 - y0, y0, 0.0, 0.0);
    } else {
        let (dx1, dx2, dy1, dy2) = (x1 - x2, x3 - x2, y1 - y2, y3 - y2);
        let den = dx1 * dy2 - dx2 * dy1;
        if den.abs() < 1e-12 {
            return ((x0 + (x1 - x0) * u) as f32, (y0 + (y3 - y0) * v) as f32);
        }
        g = (sx * dy2 - dx2 * sy) / den;
        h = (dx1 * sy - sx * dy1) / den;
        a = x1 - x0 + g * x1;
        b = x3 - x0 + h * x3;
        c = x0;
        d = y1 - y0 + g * y1;
        e = y3 - y0 + h * y3;
        f = y0;
    }
    let w = g * u + h * v + 1.0;
    if w.abs() < 1e-12 {
        return (x0 as f32, y0 as f32);
    }
    (((a * u + b * v + c) / w) as f32, ((d * u + e * v + f) / w) as f32)
}

/// A ready product photo with its print area.
pub struct Template {
    /// Kept in the mockup's data and the settings.
    pub id: &'static str,
    /// i18n key of its name.
    pub key: &'static str,
    pub draw: fn(&mut ph::Canvas),
    pub surface: Surface,
    /// The print area's width over its height, as printed.
    pub aspect: f32,
    /// Where the design sits up and down in the area when it is less
    /// tall (0 at the top, 1 at the bottom).
    pub anchor: f32,
    /// A light product: the ink multiplies with it.
    pub multiply: bool,
    /// How strongly the photo's light and shade go onto the print, 0..1.
    pub shade: f64,
    /// How far the photo's lightness pushes the print, in photo units.
    pub push: f64,
}

fn shirt_white(c: &mut ph::Canvas) {
    ph::shirt(c, ph::rgb(246, 244, 240));
}
fn shirt_black(c: &mut ph::Canvas) {
    ph::shirt(c, ph::rgb(34, 34, 36));
}
fn shirt_grey(c: &mut ph::Canvas) {
    ph::shirt(c, ph::rgb(170, 172, 176));
}
fn mug_white(c: &mut ph::Canvas) {
    ph::mug(c, ph::rgb(246, 246, 244));
}
fn mug_black(c: &mut ph::Canvas) {
    ph::mug(c, ph::rgb(40, 40, 44));
}
fn bottle(c: &mut ph::Canvas) {
    ph::bottle(c, ph::rgb(236, 238, 240));
}

const CHEST: Surface = Surface::Plane {
    corners: ph::SHIRT_CHEST,
    bulge: 0.04,
};
const MUG_SURFACE: Surface = Surface::Cylinder {
    cx: ph::MUG.0,
    top: ph::MUG.1,
    bottom: ph::MUG.2,
    r: ph::MUG.3,
    ry: ph::MUG.4,
    span: 140.0,
};
const BOTTLE_SURFACE: Surface = Surface::Cylinder {
    cx: ph::BOTTLE.0,
    top: ph::BOTTLE.1,
    bottom: ph::BOTTLE.2,
    r: ph::BOTTLE.3,
    ry: ph::BOTTLE.4,
    span: 130.0,
};
const fn plane(corners: [(f32, f32); 4]) -> Surface {
    Surface::Plane { corners, bulge: 0.0 }
}

/// The ready templates, in the order the docker shows them.
pub const TEMPLATES: [Template; 16] = [
    Template { id: "shirt-white", key: "mockup.shirt_white", draw: shirt_white, surface: CHEST, aspect: 0.77, anchor: 0.1, multiply: true, shade: 0.55, push: 3.0 },
    Template { id: "shirt-black", key: "mockup.shirt_black", draw: shirt_black, surface: CHEST, aspect: 0.77, anchor: 0.1, multiply: false, shade: 0.8, push: 3.0 },
    Template { id: "shirt-grey", key: "mockup.shirt_grey", draw: shirt_grey, surface: CHEST, aspect: 0.77, anchor: 0.1, multiply: true, shade: 0.6, push: 3.0 },
    Template { id: "mug-white", key: "mockup.mug_white", draw: mug_white, surface: MUG_SURFACE, aspect: 1.3, anchor: 0.5, multiply: true, shade: 0.5, push: 0.0 },
    Template { id: "mug-black", key: "mockup.mug_black", draw: mug_black, surface: MUG_SURFACE, aspect: 1.3, anchor: 0.5, multiply: false, shade: 0.7, push: 0.0 },
    Template { id: "bottle", key: "mockup.bottle", draw: bottle, surface: BOTTLE_SURFACE, aspect: 0.75, anchor: 0.4, multiply: true, shade: 0.6, push: 0.0 },
    Template { id: "tote", key: "mockup.tote", draw: ph::tote, surface: plane(ph::TOTE), aspect: 0.96, anchor: 0.3, multiply: true, shade: 0.6, push: 2.5 },
    Template { id: "cushion", key: "mockup.cushion", draw: ph::cushion, surface: Surface::Plane { corners: ph::CUSHION, bulge: 0.06 }, aspect: 1.0, anchor: 0.5, multiply: true, shade: 0.6, push: 2.0 },
    Template { id: "poster", key: "mockup.poster", draw: ph::poster, surface: plane(ph::POSTER), aspect: 0.75, anchor: 0.5, multiply: true, shade: 0.3, push: 0.0 },
    Template { id: "sign", key: "mockup.sign", draw: ph::storefront, surface: plane(ph::SIGN), aspect: 5.4, anchor: 0.5, multiply: true, shade: 0.4, push: 0.0 },
    Template { id: "van", key: "mockup.van", draw: ph::van, surface: plane(ph::VAN), aspect: 1.95, anchor: 0.5, multiply: true, shade: 0.5, push: 0.0 },
    Template { id: "cards", key: "mockup.cards", draw: ph::cards, surface: plane(ph::CARD), aspect: 1.55, anchor: 0.5, multiply: true, shade: 0.3, push: 0.0 },
    Template { id: "flyer", key: "mockup.flyer", draw: ph::flyer, surface: plane(ph::FLYER), aspect: 0.707, anchor: 0.5, multiply: true, shade: 0.4, push: 0.0 },
    Template { id: "flag", key: "mockup.flag", draw: ph::flag, surface: Surface::Flag { corners: ph::FLAG }, aspect: 1.5, anchor: 0.5, multiply: true, shade: 0.8, push: 2.0 },
    Template { id: "phone", key: "mockup.phone", draw: ph::phone, surface: plane(ph::PHONE), aspect: 0.64, anchor: 0.5, multiply: true, shade: 0.3, push: 0.0 },
    Template { id: "box", key: "mockup.box", draw: ph::product_box, surface: plane(ph::BOX_FRONT), aspect: 1.17, anchor: 0.5, multiply: true, shade: 0.4, push: 0.0 },
];

/// The template named `id`.
pub fn template(id: &str) -> Option<&'static Template> {
    TEMPLATES.iter().find(|t| t.id == id)
}

/// A template's photo, `w` pixels wide.
pub fn photo(t: &Template, w: u32) -> image::RgbaImage {
    let mut c = ph::Canvas::new(w);
    (t.draw)(&mut c);
    c.image()
}

/// How the ink takes the background's colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Blend {
    /// As the product: Multiply on light products (on a background of
    /// the user's, where the print area is light), Normal on dark ones.
    #[default]
    Auto,
    /// One of the merge modes.
    Mode(MergeMode),
}

impl Blend {
    /// Auto, then every merge mode.
    pub fn all() -> Vec<Blend> {
        std::iter::once(Blend::Auto)
            .chain(MergeMode::ALL.iter().map(|m| Blend::Mode(*m)))
            .collect()
    }

    /// Its name as the docker shows it.
    pub fn label(self) -> String {
        match self {
            Blend::Auto => crate::i18n::tr("docker.mockup_blend_auto"),
            Blend::Mode(m) => m.name().to_string(),
        }
    }
}

/// How the design fits in a print area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Fit {
    /// Whole, keeping its proportions.
    #[default]
    Fit,
    /// Covering the area, keeping its proportions (clip it to the area
    /// to cut what falls outside).
    Fill,
    /// Filling the area exactly: an all-over print or a wrap.
    Stretch,
}

impl Fit {
    pub const ALL: [Fit; 3] = [Fit::Fit, Fit::Fill, Fit::Stretch];
    pub fn key(self) -> &'static str {
        match self {
            Fit::Fit => "docker.mockup_fit_fit",
            Fit::Fill => "docker.mockup_fit_fill",
            Fit::Stretch => "docker.mockup_fit_stretch",
        }
    }
}

/// Which of the background's light goes onto the print.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Light {
    #[default]
    Both,
    Shadows,
    Highlights,
    None,
}

impl Light {
    pub const ALL: [Light; 4] = [Light::Both, Light::Shadows, Light::Highlights, Light::None];
    pub fn key(self) -> &'static str {
        match self {
            Light::Both => "docker.mockup_light_both",
            Light::Shadows => "docker.mockup_light_shadows",
            Light::Highlights => "docker.mockup_light_highlights",
            Light::None => "docker.mockup_light_none",
        }
    }
    fn shade(self) -> SurfaceShade {
        match self {
            Light::Both => SurfaceShade::Both,
            Light::Shadows => SurfaceShade::Multiply,
            Light::Highlights => SurfaceShade::Screen,
            Light::None => SurfaceShade::None,
        }
    }
}

/// What a print area's design is clipped to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Clip {
    /// Not clipped.
    #[default]
    None,
    /// The print area's outline.
    Area,
    /// The product's outline: the opaque part of a picture with a
    /// see-through background, or a drawn object's own outline (a
    /// picture with no see-through part: the print area).
    Product,
}

impl Clip {
    pub const ALL: [Clip; 3] = [Clip::None, Clip::Area, Clip::Product];
    pub fn key(self) -> &'static str {
        match self {
            Clip::None => "docker.mockup_clip_none",
            Clip::Area => "docker.mockup_clip_area",
            Clip::Product => "docker.mockup_clip_product",
        }
    }
}

/// Where a print area lies on the background.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum AreaShape {
    /// The ready product's own print area (on a background of the user's:
    /// its middle, 20 % in from each side).
    Product,
    /// Four corners as fractions of the background (0..1 across from the
    /// left and down from the top; top left, top right, bottom right,
    /// bottom left), with the wrap, arc and bulge of [`Surface::Quad`].
    Quad {
        corners: [(f32, f32); 4],
        bulge: f32,
        wrap: f32,
        arc: f32,
    },
}

/// The print area on a background of the user's when none is drawn.
pub fn default_quad() -> AreaShape {
    let i = 0.2;
    AreaShape::Quad {
        corners: [(i, i), (1.0 - i, i), (1.0 - i, 1.0 - i), (i, 1.0 - i)],
        bulge: 0.0,
        wrap: 0.0,
        arc: 0.0,
    }
}

/// One print area and how its design lies on it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Area {
    pub shape: AreaShape,
    pub fit: Fit,
    /// The design's size, a fraction of the print area (0.05..2).
    pub size: f64,
    /// Moves the design across and down the print area, fractions of it
    /// (-0.5..0.5).
    pub offset: (f64, f64),
    /// Turns the design in the print area, degrees anticlockwise.
    pub angle: f64,
    pub blend: Blend,
    /// The print's opacity, 0..1.
    pub opacity: f64,
    /// The design printed in this one colour (#5377): every colour of its
    /// objects becomes it, its opacity apart; None keeps the design's own
    /// colours.
    pub color: Option<tracedraw_core::Color>,
    pub light: Light,
    /// The background's shading on the print, a factor of the product's (0..2).
    pub shading: f64,
    /// The background's folds pushing the print, a factor of the product's (0..3).
    pub texture: f64,
    /// Print grain, 0..1.
    pub grain: f64,
    pub clip: Clip,
}

impl Default for Area {
    fn default() -> Self {
        Area {
            shape: AreaShape::Product,
            fit: Fit::Fit,
            size: 0.85,
            offset: (0.0, 0.0),
            angle: 0.0,
            blend: Blend::Auto,
            opacity: 1.0,
            color: None,
            light: Light::Both,
            shading: 1.0,
            texture: 1.0,
            grain: 0.0,
            clip: Clip::None,
        }
    }
}

/// A picture file chosen as the background (or a saved template's).
#[derive(Debug, Clone, PartialEq)]
pub struct PhotoFile {
    pub png: tracedraw_core::SharedBytes,
    pub width: u32,
    pub height: u32,
    pub name: String,
}

impl PhotoFile {
    /// The picture in `bytes` (any format the program reads), at most
    /// 3000 pixels on its longer side, kept as PNG (a JPEG keeps its own
    /// bytes for saving when it was not made smaller).
    pub fn from_bytes(bytes: &[u8], name: &str) -> Option<PhotoFile> {
        let img = image::load_from_memory(bytes).ok()?;
        let big = img.width().max(img.height());
        let img = if big > 3000 {
            img.resize(3000, 3000, image::imageops::FilterType::Triangle)
        } else {
            img
        };
        let rgba = img.to_rgba8();
        let png: tracedraw_core::SharedBytes = crate::bitmap_fx::encode(&rgba)?.into();
        if big <= 3000 && image::guess_format(bytes).ok() == Some(image::ImageFormat::Jpeg) {
            tracedraw_core::jpeg_source::remember(&png, bytes.into());
        }
        Some(PhotoFile {
            png,
            width: rgba.width(),
            height: rgba.height(),
            name: name.to_string(),
        })
    }
}

/// The approval picture's file type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    #[default]
    Jpg,
    /// Keeps what lies outside the background see-through.
    Png,
}

/// Where the background comes from, by the template id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A ready product photo.
    Product,
    /// An object of the drawing.
    Object,
    /// A picture file or a saved template.
    File,
}

/// The template id that takes an object of the drawing as the background.
pub const OWN_PHOTO: &str = "own-photo";
/// The template id that takes a picture file as the background.
pub const FILE_PHOTO: &str = "file-photo";
/// Saved templates' ids start with this.
pub const SAVED: &str = "saved:";

/// The Mockup docker's settings.
#[derive(Debug, Clone, PartialEq)]
pub struct MockupSettings {
    /// A ready product's id, [`OWN_PHOTO`], [`FILE_PHOTO`] or a saved
    /// template's (`saved:<name>`).
    pub template: String,
    /// With [`OWN_PHOTO`]: the object chosen as the background (`None`:
    /// the topmost picture selected with the design).
    pub background: Option<ShapeId>,
    /// With [`FILE_PHOTO`] or a saved template: the picture.
    pub file: Option<PhotoFile>,
    /// The print areas, at least one.
    pub areas: Vec<Area>,
    /// The area the docker edits.
    pub active: usize,
    /// Each area takes one of the selected objects in turn, instead of
    /// all of them.
    pub one_per_area: bool,
    /// The caption at the foot of the approval picture; empty: none.
    pub caption: String,
    /// The approval picture's width in pixels.
    pub jpeg_width: u32,
    pub format: Format,
    /// JPEG quality, 50..100.
    pub quality: u8,
    /// The docker draws the mockup as it will be.
    pub live: bool,
}

impl Default for MockupSettings {
    fn default() -> Self {
        MockupSettings {
            template: TEMPLATES[0].id.into(),
            background: None,
            file: None,
            areas: vec![Area::default()],
            active: 0,
            one_per_area: false,
            caption: String::new(),
            jpeg_width: PHOTO_PX,
            format: Format::Jpg,
            quality: 92,
            live: true,
        }
    }
}

impl MockupSettings {
    pub fn source(&self) -> Source {
        if template(&self.template).is_some() {
            Source::Product
        } else if self.template == OWN_PHOTO {
            Source::Object
        } else {
            Source::File
        }
    }

    /// The print areas (one, the product's own, when there are none).
    pub fn areas(&self) -> Vec<Area> {
        if self.areas.is_empty() {
            vec![Area::default()]
        } else {
            self.areas.clone()
        }
    }

    /// The area the docker edits.
    pub fn area_mut(&mut self) -> &mut Area {
        if self.areas.is_empty() {
            self.areas.push(Area::default());
        }
        self.active = self.active.min(self.areas.len() - 1);
        &mut self.areas[self.active]
    }

    /// The surface of `area` on this background, in photo grid units.
    pub fn surface(&self, area: &Area) -> Surface {
        match area.shape {
            AreaShape::Product => match template(&self.template) {
                Some(t) => t.surface,
                None => quad_surface(default_quad()),
            },
            q @ AreaShape::Quad { .. } => quad_surface(q),
        }
    }

    /// The area's corners as fractions, ready to drag (the product's own
    /// area turned into four corners).
    pub fn quad_of(&self, area: &Area) -> AreaShape {
        match area.shape {
            AreaShape::Product => self.surface(area).to_quad(),
            q => q,
        }
    }

    /// The settings kept in a mockup.
    fn stored(&self) -> Stored {
        Stored {
            template: self.template.clone(),
            areas: self.areas(),
            one_per_area: self.one_per_area,
        }
    }
}

/// A [`AreaShape::Quad`] as a surface in photo grid units.
fn quad_surface(q: AreaShape) -> Surface {
    match q {
        AreaShape::Quad {
            corners,
            bulge,
            wrap,
            arc,
        } => Surface::Quad {
            corners: corners.map(|(x, y)| (x * ph::REF_W, y * ph::REF_H)),
            bulge,
            wrap,
            arc,
        },
        AreaShape::Product => quad_surface(default_quad()),
    }
}

/// The settings a mockup keeps in its data, so selecting it brings them
/// back into the docker.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Stored {
    template: String,
    areas: Vec<Area>,
    #[serde(default)]
    one_per_area: bool,
}

/// The data key with the mockup's settings (JSON).
pub const SETTINGS_KEY: &str = "mockup-settings";

/// The photo of a mockup on the page: its picture and where its grid
/// lands (grid unit to page mm, y up).
pub struct Placed {
    pub img: image::RgbaImage,
    pub rect: Rect,
}

impl Placed {
    /// The page point of a photo grid point.
    pub fn page(&self, (x, y): (f32, f32)) -> Point {
        Point::new(
            self.rect.x0 + f64::from(x) / f64::from(ph::REF_W) * self.rect.width(),
            self.rect.y1 - f64::from(y) / f64::from(ph::REF_H) * self.rect.height(),
        )
    }

    /// Page mm per photo grid unit.
    fn unit(&self) -> f64 {
        self.rect.width() / f64::from(ph::REF_W)
    }

    /// The photo's lightness 0..1 at a page point (`None` off the photo);
    /// see-through pixels count as white paper.
    fn lightness(&self, p: Point) -> Option<f64> {
        let (w, h) = self.img.dimensions();
        let u = (p.x - self.rect.x0) / self.rect.width() * f64::from(w);
        let v = (self.rect.y1 - p.y) / self.rect.height() * f64::from(h);
        if !(u >= 0.0 && v >= 0.0 && u < f64::from(w) && v < f64::from(h)) {
            return None;
        }
        let px = self.img.get_pixel(u as u32, v as u32);
        let a = f64::from(px[3]) / 255.0;
        let ch = |k: usize| f64::from(px[k]) / 255.0 * a + (1.0 - a);
        Some(tracedraw_core::live::blend_if_lightness(ch(0), ch(1), ch(2)))
    }

    /// The mean lightness of the photo over a surface's area.
    fn mean_lightness(&self, surface: &Surface) -> f64 {
        let (mut sum, mut n) = (0.0, 0.0);
        for i in 0..8 {
            for j in 0..8 {
                let p = self.page(surface.at((i as f32 + 0.5) / 8.0, (j as f32 + 0.5) / 8.0));
                if let Some(l) = self.lightness(p) {
                    sum += l;
                    n += 1.0;
                }
            }
        }
        if n > 0.0 {
            sum / n
        } else {
            1.0
        }
    }

    /// The Displace map of the photo over the page box `b` (the design
    /// sits on the page, its own space the page's).
    fn surface_map(&self, b: Rect) -> Option<SurfaceMap> {
        if !(b.width() > 0.0 && b.height() > 0.0) {
            return None;
        }
        let cell = tracedraw_core::surface_map::CELL_MM;
        let max = f64::from(tracedraw_core::surface_map::MAX_CELLS);
        let k = (max / (b.width().max(b.height()) / cell)).min(1.0);
        let cols = ((b.width() / cell * k).ceil()).clamp(2.0, max) as u32;
        let rows = ((b.height() / cell * k).ceil()).clamp(2.0, max) as u32;
        let mut light = Vec::with_capacity((cols * rows) as usize);
        let (mut sum, mut n) = (0.0, 0.0);
        for r in 0..rows {
            for c in 0..cols {
                let p = Point::new(
                    b.x0 + (f64::from(c) + 0.5) / f64::from(cols) * b.width(),
                    b.y0 + (f64::from(r) + 0.5) / f64::from(rows) * b.height(),
                );
                let l = self.lightness(p).unwrap_or(0.5);
                sum += l;
                n += 1.0;
                light.push((l * 255.0).round().clamp(0.0, 255.0) as u8);
            }
        }
        Some(SurfaceMap {
            rect: b,
            cols,
            rows,
            light,
            mean: if n > 0.0 { sum / n } else { 0.5 },
            to_local: [1.0, 0.0, 0.0, 1.0],
        })
    }
}

/// What a mockup is made of before it goes into the document.
pub struct Built {
    pub group: Shape,
    /// The shapes it replaces.
    pub replaced: Vec<ShapeId>,
}

/// Every shape of `ids` that lies in `doc`, top-level copies with their
/// page placement (a shape inside a group takes the group's transform),
/// in drawing order bottom to top.
fn take_shapes(doc: &tracedraw_core::Document, ids: &[ShapeId]) -> Vec<Shape> {
    fn walk(s: &Shape, ids: &[ShapeId], out: &mut Vec<ShapeId>) {
        if ids.contains(&s.id) {
            out.push(s.id);
            return;
        }
        if let ShapeKind::Group { children } = &s.kind {
            for c in children {
                walk(c, ids, out);
            }
        }
    }
    let mut order = Vec::new();
    for page in &doc.pages {
        for layer in &page.layers {
            for s in &layer.shapes {
                walk(s, ids, &mut order);
            }
        }
    }
    order
        .into_iter()
        .filter_map(|id| {
            let s = doc.find_shape(id)?;
            let parent = doc.parent_transform(id).unwrap_or(Affine::IDENTITY);
            let mut c = s.clone();
            c.transform = parent * s.transform;
            Some(c)
        })
        .collect()
}

/// An existing mockup taken apart: its background with its page
/// placement and the objects of each print area's design.
struct Unpacked {
    background: Shape,
    designs: Vec<Vec<Shape>>,
}

/// The design of one area inside a mockup: a group, perhaps in a clip
/// frame.
fn design_parts(child: &Shape, parent: Affine) -> Option<Vec<Shape>> {
    match &child.kind {
        ShapeKind::Group { children } => {
            let t = parent * child.transform;
            Some(
                children
                    .iter()
                    .map(|p| {
                        let mut c = p.clone();
                        c.transform = t * p.transform;
                        c
                    })
                    .collect(),
            )
        }
        ShapeKind::ClipFrame { contents, .. } => {
            let t = parent * child.transform;
            contents.iter().find_map(|c| design_parts(c, t))
        }
        _ => None,
    }
}

/// `m` taken apart when it is a mockup (a group with [`DATA_KEY`]): the
/// first child is the background, the others the designs.
fn unpack(doc: &tracedraw_core::Document, m: &Shape) -> Option<Unpacked> {
    m.data.iter().find(|(k, _)| k == DATA_KEY)?;
    let ShapeKind::Group { children } = &m.kind else {
        return None;
    };
    let parent = doc.parent_transform(m.id).unwrap_or(Affine::IDENTITY) * m.transform;
    let (first, rest) = children.split_first()?;
    let mut background = first.clone();
    background.transform = parent * first.transform;
    let designs: Vec<Vec<Shape>> = rest.iter().filter_map(|c| design_parts(c, parent)).collect();
    if designs.is_empty() {
        return None;
    }
    Some(Unpacked { background, designs })
}

trait LocalBounds {
    fn bounds_local(&self) -> Rect;
}

impl LocalBounds for Shape {
    fn bounds_local(&self) -> Rect {
        match &self.kind {
            ShapeKind::Bitmap { rect, .. } => *rect,
            _ => self.local_path().bounding_box(),
        }
    }
}

/// Where a background shape lies on the page.
fn background_rect(s: &Shape) -> Rect {
    match &s.kind {
        ShapeKind::Bitmap { rect, .. } => s.transform.transform_rect_bbox(*rect),
        _ => s.bounds(),
    }
}

/// `shapes` alone drawn over `area` (page space), `width` pixels wide,
/// see-through where nothing is drawn.
pub fn render_alone(
    symbols: &[tracedraw_core::Symbol],
    shapes: &[Shape],
    area: Rect,
    width: u32,
) -> Option<image::RgbaImage> {
    if !(area.width() > 0.0 && area.height() > 0.0) || shapes.is_empty() {
        return None;
    }
    let mut tmp = tracedraw_core::Document::new(
        "mockup",
        tracedraw_core::geometry::Size::new(area.width(), area.height()),
    );
    tmp.symbols = symbols.to_vec();
    let page = tmp.pages[0].id;
    let layer = tmp.pages[0].layers[0].id;
    if let Ok(l) = tmp.layer_mut(layer) {
        for s in shapes {
            let mut c = s.clone();
            c.transform_by(Affine::translate((-area.x0, -area.y0)));
            l.shapes.push(c);
        }
    }
    let width = width.clamp(16, 8000);
    let zoom = f64::from(width) / area.width();
    let height = (area.height() * zoom).round().clamp(1.0, 8000.0) as u32;
    let opts = tracedraw_render::RenderOptions {
        width,
        height,
        view: tracedraw_render::ViewTransform {
            zoom,
            origin_x: 0.0,
            origin_y: area.height() * zoom,
            stretch_y: 1.0,
        },
        ..Default::default()
    };
    let px = tracedraw_render::render_page(&tmp, page, &opts)?;
    let mut img = image::RgbaImage::new(width, height);
    for (o, p) in img.pixels_mut().zip(px.pixels()) {
        let c = p.demultiply();
        *o = image::Rgba([c.red(), c.green(), c.blue(), c.alpha()]);
    }
    Some(img)
}

/// The look of a print area: how strongly the background's light and
/// folds go onto it, and whether the ink multiplies with it.
struct Look {
    aspect: f64,
    anchor: f64,
    multiply: bool,
    shade: f64,
    push: f64,
}

/// The print area's printed width over its height, measured on the page.
fn printed_aspect(placed: &Placed, surface: &Surface) -> f64 {
    let len = |f: &dyn Fn(f32) -> (f32, f32)| {
        let mut l = 0.0;
        let mut last = placed.page(f(0.0));
        for i in 1..=16 {
            let p = placed.page(f(i as f32 / 16.0));
            l += (p - last).hypot();
            last = p;
        }
        l
    };
    let w = len(&|t| surface.at(t, 0.5));
    let h = len(&|t| surface.at(0.5, t));
    if h > 1e-9 && w > 1e-9 {
        w / h
    } else {
        1.0
    }
}

/// The mesh, Displace, grain and transparency that lay a design whose
/// page box is `b` on `surface` of the photo `placed`.
fn design_effects(b: Rect, placed: &Placed, surface: &Surface, look: &Look, area: &Area) -> Vec<Effect> {
    let size = area.size.clamp(0.05, 2.0);
    let aspect = look.aspect.max(1e-6);
    let d = if b.height() > 1e-9 { b.width() / b.height() } else { 1.0 };
    let (uw, vh) = match area.fit {
        Fit::Stretch => (size, size),
        Fit::Fit if d > aspect => (size, size * aspect / d),
        Fit::Fit => (size * d / aspect, size),
        Fit::Fill if d > aspect => (size * d / aspect, size),
        Fit::Fill => (size, size * aspect / d),
    };
    let (ox, oy) = (area.offset.0.clamp(-0.5, 0.5), area.offset.1.clamp(-0.5, 0.5));
    let place = |free: f64, at: f64, off: f64| {
        let x = free * at + off;
        if free >= 0.0 {
            x.clamp(0.0, free)
        } else {
            x
        }
    };
    let u0 = place(1.0 - uw, 0.5, ox);
    let v0 = place(1.0 - vh, look.anchor.clamp(0.0, 1.0), oy);
    let (uc, vc) = (u0 + uw / 2.0, v0 + vh / 2.0);
    // Turned in the printed proportions (v grows down: anticlockwise is
    // a negative turn here).
    let (sin, cos) = (-area.angle.to_radians()).sin_cos();
    let turn = |u: f64, v: f64| {
        if area.angle == 0.0 {
            return (u, v);
        }
        let (x, y) = ((u - uc) * aspect, v - vc);
        (uc + (x * cos - y * sin) / aspect, vc + x * sin + y * cos)
    };
    let n = MESH;
    let mut points = Vec::with_capacity(usize::from(n + 1).pow(2));
    for r in 0..=n {
        for c in 0..=n {
            let u = u0 + uw * f64::from(c) / f64::from(n);
            // Row 0 is the box's bottom (y up), the area's v grows down.
            let v = v0 + vh * (1.0 - f64::from(r) / f64::from(n));
            let (u, v) = turn(u, v);
            points.push(placed.page(surface.at(u as f32, v as f32)));
        }
    }
    let mut out = vec![Effect::MeshEnvelope {
        cols: n,
        rows: n,
        points: points.clone(),
    }];
    let shade = if area.light == Light::None {
        0.0
    } else {
        (look.shade * area.shading).clamp(0.0, 1.0)
    };
    let push = look.push * area.texture.clamp(0.0, 3.0) * placed.unit();
    let mut bounds = Rect::new(f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for p in &points {
        bounds = bounds.union_pt(*p);
    }
    if shade > 0.0 || push > 0.0 {
        if let Some(map) = placed.surface_map(bounds.inflate(push + 1.0, push + 1.0)) {
            out.push(Effect::Displace {
                map: Some(map),
                horizontal: push,
                vertical: push,
                shade: if shade > 0.0 { area.light.shade() } else { SurfaceShade::None },
                strength: shade,
            });
        }
    }
    if area.grain > 0.0 {
        out.push(Effect::Grain {
            amount: area.grain.clamp(0.0, 1.0),
            size: (placed.unit() * 1.2).clamp(0.05, 2.0),
            mono: true,
            seed: 7,
        });
    }
    let merge = match area.blend {
        Blend::Auto if look.multiply => MergeMode::Multiply,
        Blend::Auto => MergeMode::Normal,
        Blend::Mode(m) => m,
    };
    let opacity = area.opacity.clamp(0.0, 1.0);
    if merge != MergeMode::Normal || opacity < 1.0 {
        out.push(Effect::Transparency {
            mask: crate::mixed::uniform_mask((1.0 - opacity) * 100.0),
            merge,
            target: 2,
        });
    }
    out
}

/// A closed outline through page points.
fn closed_path(points: impl IntoIterator<Item = Point>) -> BezPath {
    let mut path = BezPath::new();
    for (i, p) in points.into_iter().enumerate() {
        if i == 0 {
            path.move_to(p);
        } else {
            path.line_to(p);
        }
    }
    path.close_path();
    path
}

/// The outline of the product on the background `bg` (page space): the
/// opaque part of a picture, a drawn object's outline.
fn product_outline(bg: &Shape) -> Option<BezPath> {
    match &bg.kind {
        ShapeKind::Bitmap { png, rect, .. } => {
            let p = tracedraw_core::alpha_outline::opaque_outline(png, *rect)?;
            Some(bg.transform * p)
        }
        _ => {
            let p = bg.page_path();
            (!p.elements().is_empty()).then_some(p)
        }
    }
}

/// The photo's encoded bytes, as JPEG kept beside the PNG every part of
/// the program reads, so a saved drawing stays small.
fn encode_photo(img: &image::RgbaImage) -> Option<(tracedraw_core::SharedBytes, image::RgbaImage)> {
    let rgb = image::DynamicImage::ImageRgba8(img.clone()).to_rgb8();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90)
        .encode_image(&rgb)
        .ok()?;
    let back = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg)
        .ok()?
        .to_rgba8();
    let png: tracedraw_core::SharedBytes = crate::bitmap_fx::encode(&back)?.into();
    tracedraw_core::jpeg_source::remember(&png, jpeg.as_slice().into());
    Some((png, back))
}

/// A box of width over height `aspect`, 90 % of the page at most, centred.
fn fit_on_page(page: Rect, aspect: f64) -> Rect {
    let aspect = if aspect.is_finite() && aspect > 1e-6 { aspect } else { 1.0 };
    let w = (page.width() * 0.9).min(page.height() * 0.9 * aspect);
    let h = w / aspect;
    let c = page.center();
    Rect::new(c.x - w / 2.0, c.y - h / 2.0, c.x + w / 2.0, c.y + h / 2.0)
}

/// The picture of a background: decoded, or drawn when it is not one.
fn background_image(symbols: &[tracedraw_core::Symbol], bg: &Shape, px: u32) -> Option<image::RgbaImage> {
    if let ShapeKind::Bitmap { png, .. } = &bg.kind {
        if let Ok(img) = image::load_from_memory(png) {
            return Some(img.to_rgba8());
        }
    }
    render_alone(symbols, std::slice::from_ref(bg), background_rect(bg), px)
}

impl App {
    /// The selected mockup group, if one is selected alone.
    pub fn selected_mockup(&self) -> Option<ShapeId> {
        let [id] = self.selection[..] else {
            return None;
        };
        let s = self.doc().find_shape(id)?;
        s.data.iter().any(|(k, _)| k == DATA_KEY).then_some(id)
    }

    /// The settings of the mockup `id` laid over `base` (what the docker
    /// shows when it is selected): its background, print areas and their
    /// looks. `None` when it is not a mockup.
    pub fn mockup_settings_of(&self, id: ShapeId, base: &MockupSettings) -> Option<MockupSettings> {
        let m = self.doc().find_shape(id)?;
        let template = m.data.iter().find(|(k, _)| k == DATA_KEY)?.1.clone();
        let mut s = base.clone();
        match m
            .data
            .iter()
            .find(|(k, _)| k == SETTINGS_KEY)
            .and_then(|(_, v)| serde_json::from_str::<Stored>(v).ok())
        {
            Some(st) => {
                s.template = st.template;
                s.areas = st.areas;
                s.one_per_area = st.one_per_area;
            }
            None => {
                s.template = template;
                s.areas = vec![Area::default()];
                s.one_per_area = false;
            }
        }
        if s.areas.is_empty() {
            s.areas.push(Area::default());
        }
        s.active = s.active.min(s.areas.len() - 1);
        s.background = None;
        if s.source() == Source::File {
            if let ShapeKind::Group { children } = &m.kind {
                if let Some(ShapeKind::Bitmap {
                    png,
                    width_px,
                    height_px,
                    ..
                }) = children.first().map(|c| &c.kind)
                {
                    let name = s.file.as_ref().map(|f| f.name.clone()).unwrap_or_default();
                    s.file = Some(PhotoFile {
                        png: png.clone(),
                        width: *width_px,
                        height: *height_px,
                        name,
                    });
                }
            }
        }
        Some(s)
    }

    /// The background's picture and place for the docker: the ready
    /// photo, the chosen object (or, with a mockup selected, its own
    /// background) or the picture file, `px` pixels wide at most.
    pub fn mockup_background_preview(&self, s: &MockupSettings, px: u32) -> Option<(image::RgbaImage, Rect)> {
        let doc = self.doc();
        match s.source() {
            Source::Product => {
                let t = template(&s.template)?;
                Some((photo(t, px), Rect::new(0.0, 0.0, f64::from(ph::REF_W), f64::from(ph::REF_H))))
            }
            Source::File => {
                let f = s.file.as_ref()?;
                let img = image::load_from_memory(&f.png).ok()?.to_rgba8();
                let rect = Rect::new(0.0, 0.0, f64::from(f.width.max(1)), f64::from(f.height.max(1)));
                Some((shrink(img, px), rect))
            }
            Source::Object => {
                let bg = match s.background.and_then(|id| take_shapes(doc, &[id]).pop()) {
                    Some(bg) => bg,
                    None => match self.selected_mockup().and_then(|id| doc.find_shape(id)).and_then(|m| unpack(doc, m)) {
                        Some(u) => u.background,
                        None => take_shapes(doc, &self.selection)
                            .into_iter()
                            .rev()
                            .find(|p| matches!(p.kind, ShapeKind::Bitmap { .. }))?,
                    },
                };
                let rect = background_rect(&bg);
                let img = background_image(&doc.symbols, &bg, px)?;
                Some((shrink(img, px), rect))
            }
        }
    }

    /// Build the mockup of the selection with `s` (see the module notes):
    /// a new one from the selected objects, or the same design again on
    /// another background or with other settings when a mockup is
    /// selected. `Err` holds the i18n key of what is missing.
    pub fn build_mockup(&mut self, s: &MockupSettings) -> Result<Built, &'static str> {
        self.build_mockup_at(s, PHOTO_PX)
    }

    /// [`App::build_mockup`] with the ready photo drawn `px` pixels wide.
    pub fn build_mockup_at(&mut self, s: &MockupSettings, px: u32) -> Result<Built, &'static str> {
        let doc = self.doc();
        let mut replaced = self.selection.clone();
        let existing = self
            .selected_mockup()
            .and_then(|id| doc.find_shape(id))
            .and_then(|m| unpack(doc, m));
        let (mut designs, old_bg) = match existing {
            Some(u) => (u.designs, Some(u.background)),
            None => (vec![take_shapes(doc, &self.selection)], None),
        };
        let page = self.page_rect();
        let source = s.source();
        let symbols = doc.symbols.clone();
        // The background.
        let bg: Shape = match source {
            Source::Product => {
                let t = template(&s.template).unwrap_or(&TEMPLATES[0]);
                let img = photo(t, px);
                let (png, img) = encode_photo(&img).ok_or("status.mockup_select_design")?;
                let rect = match &old_bg {
                    Some(b) => background_rect(b),
                    None => fit_on_page(page, f64::from(ph::REF_W / ph::REF_H)),
                };
                let mut shape = Shape::new(
                    self.engine.new_shape_id(),
                    ShapeKind::Bitmap {
                        rect,
                        width_px: img.width(),
                        height_px: img.height(),
                        png,
                        fx: None,
                    },
                );
                shape.stroke = None;
                shape.name = Some(crate::i18n::tr(t.key));
                shape
            }
            Source::Object => {
                let chosen = s
                    .background
                    .filter(|id| {
                        !self
                            .selected_mockup()
                            .and_then(|m| self.doc().find_shape(m))
                            .is_some_and(|m| holds(m, *id))
                    })
                    .and_then(|id| take_shapes(self.doc(), &[id]).pop());
                match (chosen, old_bg) {
                    (Some(b), _) => {
                        for d in &mut designs {
                            d.retain(|p| p.id != b.id);
                        }
                        if !replaced.contains(&b.id) {
                            replaced.push(b.id);
                        }
                        b
                    }
                    (None, Some(old)) => old,
                    (None, None) => {
                        // The topmost picture selected with the design.
                        let parts = &mut designs[0];
                        let at = parts
                            .iter()
                            .rposition(|p| matches!(p.kind, ShapeKind::Bitmap { .. }))
                            .ok_or(if parts.is_empty() {
                                "status.mockup_select_design"
                            } else {
                                "status.mockup_select_photo"
                            })?;
                        parts.remove(at)
                    }
                }
            }
            Source::File => {
                let f = s.file.as_ref().ok_or("status.mockup_open_picture")?;
                match old_bg {
                    Some(old) if matches!(&old.kind, ShapeKind::Bitmap { png, .. } if png[..] == f.png[..]) => old,
                    old => {
                        let rect = match &old {
                            Some(b) => {
                                let r = background_rect(b);
                                let aspect = f64::from(f.width.max(1)) / f64::from(f.height.max(1));
                                let h = r.width() / aspect;
                                let c = r.center();
                                Rect::new(r.x0, c.y - h / 2.0, r.x1, c.y + h / 2.0)
                            }
                            None => fit_on_page(page, f64::from(f.width.max(1)) / f64::from(f.height.max(1))),
                        };
                        let mut shape = Shape::new(
                            self.engine.new_shape_id(),
                            ShapeKind::Bitmap {
                                rect,
                                width_px: f.width,
                                height_px: f.height,
                                png: f.png.clone(),
                                fx: None,
                            },
                        );
                        shape.stroke = None;
                        shape.name = Some(if f.name.is_empty() {
                            crate::i18n::tr("mockup.file_photo")
                        } else {
                            f.name.clone()
                        });
                        shape
                    }
                }
            }
        };
        let rect = background_rect(&bg);
        let img = background_image(&symbols, &bg, px).ok_or("status.mockup_select_photo")?;
        let placed = Placed { img, rect };
        // The designs, one for every area.
        let areas = s.areas();
        let per_area = s.one_per_area && areas.len() > 1;
        let designs: Vec<Vec<Shape>> = if per_area {
            if designs.len() > 1 {
                designs.into_iter().filter(|d| !d.is_empty()).collect()
            } else {
                designs.into_iter().flatten().map(|p| vec![p]).collect()
            }
        } else {
            designs.into_iter().take(1).filter(|d| !d.is_empty()).collect()
        };
        if designs.is_empty() {
            return Err("status.mockup_select_design");
        }
        let template = template(&s.template).filter(|_| source == Source::Product);
        let product_outline = product_outline(&bg);
        let mut children = vec![bg];
        for (i, area) in areas.iter().enumerate() {
            let k = i % designs.len();
            let mut parts = designs[k].clone();
            if i >= designs.len() {
                let engine = &mut self.engine;
                parts = parts.iter().map(|p| p.with_fresh_ids(&mut || engine.new_shape_id())).collect();
            }
            let surface = s.surface(area);
            let look = match (template, area.shape) {
                (Some(t), AreaShape::Product) => Look {
                    aspect: f64::from(t.aspect),
                    anchor: f64::from(t.anchor),
                    multiply: t.multiply,
                    shade: t.shade,
                    push: t.push,
                },
                (Some(t), _) => Look {
                    aspect: printed_aspect(&placed, &surface),
                    anchor: 0.5,
                    multiply: t.multiply,
                    shade: t.shade,
                    push: t.push,
                },
                (None, _) => Look {
                    aspect: printed_aspect(&placed, &surface),
                    anchor: 0.5,
                    multiply: placed.mean_lightness(&surface) > 0.5,
                    shade: 0.6,
                    push: 1.5,
                },
            };
            let mut design = Shape::new(self.engine.new_shape_id(), ShapeKind::Group { children: parts });
            design.fill = Fill::None;
            design.stroke = None;
            design.name = Some(if areas.len() > 1 {
                crate::i18n::trf("mockup.design_n", &[("n", &(i + 1).to_string())])
            } else {
                crate::i18n::tr("mockup.design")
            });
            // The design in one colour (#5377).
            if let Some(c) = area.color {
                tracedraw_core::color_convert::map_shape_colors(&mut design, &|_| c);
            }
            let b = design.local_path().bounding_box();
            if !(b.width() > 0.0 || b.height() > 0.0) {
                return Err("status.mockup_select_design");
            }
            design.effects = design_effects(b, &placed, &surface, &look, area);
            let outline = match area.clip {
                Clip::None => None,
                Clip::Area => Some(closed_path(surface.ring(16).into_iter().map(|p| placed.page(p)))),
                Clip::Product => Some(
                    product_outline
                        .clone()
                        .unwrap_or_else(|| closed_path(surface.ring(16).into_iter().map(|p| placed.page(p)))),
                ),
            };
            let child = match outline {
                None => design,
                Some(path) => {
                    let mut frame = Shape::new(self.engine.new_shape_id(), ShapeKind::Path { path, closed: true });
                    frame.fill = Fill::None;
                    frame.stroke = None;
                    let mut clip = Shape::new(
                        self.engine.new_shape_id(),
                        ShapeKind::ClipFrame {
                            frame: Box::new(frame),
                            contents: vec![design],
                        },
                    );
                    clip.fill = Fill::None;
                    clip.stroke = None;
                    clip.name = Some(crate::i18n::tr("mockup.print_area"));
                    clip
                }
            };
            children.push(child);
        }
        let name = match (template, source) {
            (Some(t), _) => crate::i18n::tr(t.key),
            (None, Source::Object) => crate::i18n::tr("mockup.own_photo"),
            (None, _) => s
                .template
                .strip_prefix(SAVED)
                .map(str::to_string)
                .unwrap_or_else(|| crate::i18n::tr("mockup.file_photo")),
        };
        let mut group = Shape::new(self.engine.new_shape_id(), ShapeKind::Group { children });
        group.fill = Fill::None;
        group.stroke = None;
        group.name = Some(crate::i18n::trf("mockup.group_name", &[("name", &name)]));
        group.data = vec![
            (DATA_KEY.into(), s.template.clone()),
            (
                SETTINGS_KEY.into(),
                serde_json::to_string(&s.stored()).unwrap_or_default(),
            ),
        ];
        replaced.retain(|id| self.doc().find_shape(*id).is_some());
        Ok(Built { group, replaced })
    }

    /// Effects > Mockup's Apply: the mockup in place of the selection,
    /// one undo step, and selected.
    pub fn apply_mockup(&mut self, s: &MockupSettings) {
        let built = match self.build_mockup(s) {
            Ok(b) => b,
            Err(key) => {
                self.status = crate::i18n::tr(key);
                return;
            }
        };
        let Some(layer) = self.active_layer() else {
            return;
        };
        let id = built.group.id;
        let cmds = [
            Command::DeleteShapes {
                shapes: built.replaced,
            },
            Command::AddShape {
                layer,
                shape: built.group,
            },
        ];
        if let Err(e) = self.engine.run_batch("Mockup", &cmds) {
            self.status = e.to_string();
            return;
        }
        self.select(vec![id]);
    }

    /// The mockup as it would be applied, drawn `width` pixels wide over
    /// its background's box (the docker's live picture), and that box.
    pub fn mockup_preview(&mut self, s: &MockupSettings, width: u32) -> Option<(image::RgbaImage, Rect)> {
        let built = self.build_mockup_at(s, width.clamp(160, 900)).ok()?;
        let ShapeKind::Group { children } = &built.group.kind else {
            return None;
        };
        let area = background_rect(children.first()?);
        let img = render_alone(&self.doc().symbols, std::slice::from_ref(&built.group), area, width)?;
        Some((img, area))
    }

    /// Effects > Mockup's Use selected object: the selected object is the
    /// background from now on.
    pub fn choose_mockup_background(&mut self) {
        let [id] = self.selection[..] else {
            self.status = crate::i18n::tr("status.mockup_pick_one");
            return;
        };
        self.mockup.template = OWN_PHOTO.into();
        self.mockup.background = Some(id);
        let name = self
            .doc()
            .find_shape(id)
            .and_then(|s| s.name.clone())
            .unwrap_or_else(|| crate::i18n::tr("mockup.object"));
        self.status = crate::i18n::trf("status.mockup_background_set", &[("name", &name)]);
    }

    /// Effects > Mockup's Area from selection: the active print area takes
    /// the selected object's corners on the background (a four-node
    /// outline its nodes, anything else the corners of its box as it is
    /// turned and slanted).
    pub fn mockup_area_from_selection(&mut self) {
        let s = self.mockup.clone();
        let Some((_, bg)) = self.mockup_background_rect(&s) else {
            self.status = crate::i18n::tr("status.mockup_select_photo");
            return;
        };
        let shapes = self.selected_shapes();
        let [shape] = &shapes[..] else {
            self.status = crate::i18n::tr("status.mockup_pick_one");
            return;
        };
        let pts = quad_points(shape);
        let frac = |p: Point| {
            (
                ((p.x - bg.x0) / bg.width()) as f32,
                ((bg.y1 - p.y) / bg.height()) as f32,
            )
        };
        let corners = order_corners(pts.map(frac));
        let area = self.mockup.area_mut();
        let (bulge, wrap, arc) = match area.shape {
            AreaShape::Quad { bulge, wrap, arc, .. } => (bulge, wrap, arc),
            AreaShape::Product => (0.0, 0.0, 0.0),
        };
        area.shape = AreaShape::Quad {
            corners,
            bulge,
            wrap,
            arc,
        };
    }

    /// The background's place on the page for `s`: the selected mockup's
    /// own, the chosen object's, or where a new one would go.
    fn mockup_background_rect(&self, s: &MockupSettings) -> Option<(Source, Rect)> {
        let doc = self.doc();
        if let Some(u) = self.selected_mockup().and_then(|id| doc.find_shape(id)).and_then(|m| unpack(doc, m)) {
            return Some((s.source(), background_rect(&u.background)));
        }
        match s.source() {
            Source::Object => {
                let bg = s.background.and_then(|id| take_shapes(doc, &[id]).pop())?;
                Some((Source::Object, background_rect(&bg)))
            }
            Source::Product => Some((
                Source::Product,
                fit_on_page(self.page_rect(), f64::from(ph::REF_W / ph::REF_H)),
            )),
            Source::File => {
                let f = s.file.as_ref()?;
                Some((
                    Source::File,
                    fit_on_page(self.page_rect(), f64::from(f.width.max(1)) / f64::from(f.height.max(1))),
                ))
            }
        }
    }

    /// The selected mockup (or, with none, the selection's box) drawn as
    /// a picture `width` pixels wide for a client's approval, with
    /// `caption` in a band at its foot when there is one: a JPEG of
    /// `quality` over white, or a PNG see-through where nothing is drawn.
    pub fn mockup_image(&self, width: u32, caption: &str, format: Format, quality: u8) -> Option<Vec<u8>> {
        let doc = self.doc();
        let area = match self.selected_mockup().and_then(|id| doc.find_shape(id)) {
            Some(m) => {
                let parent = doc.parent_transform(m.id).unwrap_or(Affine::IDENTITY) * m.transform;
                let ShapeKind::Group { children } = &m.kind else {
                    return None;
                };
                let bg = children.first()?;
                match &bg.kind {
                    ShapeKind::Bitmap { .. } => (parent * bg.transform).transform_rect_bbox(bg.bounds_local()),
                    _ => {
                        let mut c = bg.clone();
                        c.transform = parent * bg.transform;
                        c.bounds()
                    }
                }
            }
            None => {
                let mut r: Option<Rect> = None;
                for id in &self.selection {
                    if let Some(b) = doc.find_shape(*id).map(|s| s.bounds()) {
                        r = Some(r.map_or(b, |a| a.union(b)));
                    }
                }
                r?
            }
        };
        if !(area.width() > 0.0 && area.height() > 0.0) {
            return None;
        }
        let width = width.clamp(200, 6000);
        let zoom = f64::from(width) / area.width();
        let photo_h = (area.height() * zoom).round().max(1.0) as u32;
        let band = if caption.trim().is_empty() {
            0
        } else {
            (f64::from(photo_h) * 0.08).round().max(24.0) as u32
        };
        let mut scratch = doc.clone();
        let page = scratch.pages.iter().find(|p| p.id == self.page)?.id;
        let full = Rect::new(area.x0, area.y0 - f64::from(band) / zoom, area.x1, area.y1);
        if band > 0 {
            let bh = f64::from(band) / zoom;
            let strip = Rect::new(area.x0, area.y0 - bh, area.x1, area.y0);
            let mut bar = Shape::new(scratch.ids_mut().shape(), ShapeKind::Rect { rect: strip, radius: 0.0, corners: None });
            bar.fill = Fill::Solid(Color::rgb8(255, 255, 255));
            bar.stroke = None;
            // Text sized to the band: about half its height, in points.
            let size_pt = bh * 0.45 / 0.3528;
            let mut text = Shape::new(
                scratch.ids_mut().shape(),
                ShapeKind::Text {
                    spans: vec![tracedraw_core::TextSpan::new(caption.trim(), self.text_font.clone(), size_pt)],
                    origin: Point::new(strip.x0 + bh * 0.4, strip.y0 + bh * 0.33),
                    frame: None,
                    align: Default::default(),
                    para: Default::default(),
                    on_path: None,
                },
            );
            text.fill = Fill::Solid(Color::rgb8(40, 40, 40));
            text.stroke = None;
            let p = scratch.pages.iter_mut().find(|p| p.id == page)?;
            let layer = p.layers.last_mut()?;
            layer.visible = true;
            layer.shapes.push(bar);
            layer.shapes.push(text);
        }
        let (w, h) = (width, photo_h + band);
        let opts = tracedraw_render::RenderOptions {
            width: w,
            height: h,
            view: tracedraw_render::ViewTransform {
                zoom,
                origin_x: -full.x0 * zoom,
                origin_y: full.y1 * zoom,
                stretch_y: 1.0,
            },
            ..Default::default()
        };
        let px = tracedraw_render::render_page(&scratch, page, &opts)?;
        let mut out = Vec::new();
        match format {
            Format::Jpg => {
                let mut img = image::RgbImage::new(w, h);
                for (o, p) in img.pixels_mut().zip(px.pixels()) {
                    let c = p.demultiply();
                    let a = f64::from(c.alpha()) / 255.0;
                    // Over white paper.
                    let ch = |v: u8| (f64::from(v) * a + 255.0 * (1.0 - a)).round() as u8;
                    *o = image::Rgb([ch(c.red()), ch(c.green()), ch(c.blue())]);
                }
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.clamp(50, 100))
                    .encode_image(&img)
                    .ok()?;
            }
            Format::Png => {
                let mut img = image::RgbaImage::new(w, h);
                for (o, p) in img.pixels_mut().zip(px.pixels()) {
                    let c = p.demultiply();
                    *o = image::Rgba([c.red(), c.green(), c.blue(), c.alpha()]);
                }
                out = crate::bitmap_fx::encode(&img)?;
            }
        }
        Some(out)
    }

    /// [`App::mockup_image`] as a JPEG of quality 92.
    pub fn mockup_jpeg(&self, width: u32, caption: &str) -> Option<Vec<u8>> {
        self.mockup_image(width, caption, Format::Jpg, 92)
    }

    /// Effects > Mockup's Export: the approval picture saved where the
    /// user says.
    pub fn export_mockup_jpeg(&mut self, s: &MockupSettings) {
        let Some(bytes) = self.mockup_image(s.jpeg_width, &s.caption, s.format, s.quality) else {
            self.status = crate::i18n::tr("status.mockup_select_design");
            return;
        };
        let dialog = match s.format {
            Format::Jpg => crate::files::Dialog::new()
                .add_filter("JPEG", &["jpg", "jpeg"])
                .set_file_name("mockup.jpg"),
            Format::Png => crate::files::Dialog::new()
                .add_filter("PNG", &["png"])
                .set_file_name("mockup.png"),
        };
        dialog.save_bytes(self, bytes);
    }

    /// Effects > Mockup's Open picture: a picture file as the background.
    pub fn open_mockup_picture(&mut self) {
        crate::files::Dialog::new()
            .add_filter(
                crate::i18n::tr("mockup.file_photo"),
                &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "gif"],
            )
            .pick_file(self, |app, path| {
                let name = path
                    .file_stem()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                match crate::files::read(&path).ok().and_then(|b| PhotoFile::from_bytes(&b, &name)) {
                    Some(f) => {
                        app.mockup.file = Some(f);
                        app.mockup.template = FILE_PHOTO.into();
                    }
                    None => app.status = crate::i18n::tr("status.mockup_bad_picture"),
                }
            });
    }

    /// Effects > Mockup's Save as template: the background and the print
    /// areas kept under `name`, to be picked like a ready product.
    pub fn save_mockup_template(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            self.status = crate::i18n::tr("status.mockup_template_name");
            return;
        }
        let s = self.mockup.clone();
        let Some(t) = self.mockup_template_from(&s, name) else {
            self.status = crate::i18n::tr("status.mockup_select_photo");
            return;
        };
        match saved::save(&t) {
            Ok(()) => {
                self.mockup.template = format!("{SAVED}{name}");
                self.mockup.file = Some(t.photo());
                self.status = crate::i18n::trf("status.mockup_template_saved", &[("name", name)]);
            }
            Err(e) => self.status = e,
        }
    }

    /// The template of `s` under `name`: its background as a picture and
    /// its print areas (the product's own turned into four corners).
    pub fn mockup_template_from(&self, s: &MockupSettings, name: &str) -> Option<saved::SavedTemplate> {
        let (png, width, height) = match s.source() {
            Source::File => {
                let f = s.file.as_ref()?;
                (f.png.clone(), f.width, f.height)
            }
            _ => {
                let (img, _) = self.mockup_background_preview(s, 2000)?;
                let png: tracedraw_core::SharedBytes = crate::bitmap_fx::encode(&img)?.into();
                (png, img.width(), img.height())
            }
        };
        let areas = s
            .areas()
            .into_iter()
            .map(|a| Area {
                shape: s.quad_of(&a),
                ..a
            })
            .collect();
        Some(saved::SavedTemplate {
            name: name.to_string(),
            png,
            width,
            height,
            areas,
            one_per_area: s.one_per_area,
        })
    }

    /// Pick the saved template `t`: its picture and print areas.
    pub fn use_saved_mockup(&mut self, t: &saved::SavedTemplate) {
        self.mockup.template = format!("{SAVED}{}", t.name);
        self.mockup.file = Some(t.photo());
        self.mockup.areas = if t.areas.is_empty() {
            vec![Area {
                shape: default_quad(),
                ..Default::default()
            }]
        } else {
            t.areas.clone()
        };
        self.mockup.active = 0;
        self.mockup.one_per_area = t.one_per_area;
    }

    /// Effects > Mockup's Export template: the chosen saved template (or
    /// the current settings) as a file to share.
    pub fn export_mockup_template(&mut self) {
        let s = self.mockup.clone();
        let name = s
            .template
            .strip_prefix(SAVED)
            .map(str::to_string)
            .unwrap_or_else(|| crate::i18n::tr("docker.mockup"));
        let Some(t) = self.mockup_template_from(&s, &name) else {
            self.status = crate::i18n::tr("status.mockup_select_photo");
            return;
        };
        crate::files::Dialog::new()
            .add_filter(crate::i18n::tr("mockup.template_file"), &[saved::EXT])
            .set_file_name(format!("{}.{}", crate::files::safe_file_name(&name), saved::EXT))
            .save_bytes(self, saved::to_json(&t).into_bytes());
    }

    /// Effects > Mockup's Import template: a shared template file kept
    /// with the user's own and picked.
    pub fn import_mockup_template(&mut self) {
        crate::files::Dialog::new()
            .add_filter(crate::i18n::tr("mockup.template_file"), &[saved::EXT, "json"])
            .pick_file(self, |app, path| {
                let t = crate::files::read_to_string(&path).ok().and_then(|j| saved::from_json(&j));
                match t {
                    Some(t) => {
                        if let Err(e) = saved::save(&t) {
                            app.status = e;
                        }
                        app.use_saved_mockup(&t);
                    }
                    None => app.status = crate::i18n::tr("status.mockup_bad_template"),
                }
            });
    }
}

/// `id` is `s` or lies inside it.
fn holds(s: &Shape, id: ShapeId) -> bool {
    if s.id == id {
        return true;
    }
    match &s.kind {
        ShapeKind::Group { children } => children.iter().any(|c| holds(c, id)),
        ShapeKind::ClipFrame { frame, contents } => holds(frame, id) || contents.iter().any(|c| holds(c, id)),
        _ => false,
    }
}

/// A picture made no wider than `px`.
fn shrink(img: image::RgbaImage, px: u32) -> image::RgbaImage {
    if img.width() <= px || px == 0 {
        return img;
    }
    let h = (f64::from(img.height()) * f64::from(px) / f64::from(img.width())).round().max(1.0) as u32;
    image::imageops::resize(&img, px, h, image::imageops::FilterType::Triangle)
}

/// Four page points of `shape`: a closed outline of four nodes its
/// nodes, anything else the corners of its own box as placed.
fn quad_points(shape: &Shape) -> [Point; 4] {
    if let ShapeKind::Path { path, .. } = &shape.kind {
        let mut pts = Vec::new();
        for el in path.elements() {
            match el {
                tracedraw_core::geometry::PathEl::MoveTo(p) | tracedraw_core::geometry::PathEl::LineTo(p) => pts.push(*p),
                tracedraw_core::geometry::PathEl::ClosePath => {}
                _ => {
                    pts.clear();
                    break;
                }
            }
        }
        if pts.len() == 5 && (pts[0] - pts[4]).hypot() < 1e-6 {
            pts.pop();
        }
        if let [a, b, c, d] = pts[..] {
            return [a, b, c, d].map(|p| shape.transform * p);
        }
    }
    let r = shape.bounds_local();
    [
        Point::new(r.x0, r.y1),
        Point::new(r.x1, r.y1),
        Point::new(r.x1, r.y0),
        Point::new(r.x0, r.y0),
    ]
    .map(|p| shape.transform * p)
}

/// Four points as top left, top right, bottom right, bottom left (y
/// down): clockwise round their middle, starting from the one nearest the
/// top left.
fn order_corners(p: [(f32, f32); 4]) -> [(f32, f32); 4] {
    let cx = p.iter().map(|q| q.0).sum::<f32>() / 4.0;
    let cy = p.iter().map(|q| q.1).sum::<f32>() / 4.0;
    let mut v = p.to_vec();
    v.sort_by(|a, b| {
        let ta = (a.1 - cy).atan2(a.0 - cx);
        let tb = (b.1 - cy).atan2(b.0 - cx);
        ta.partial_cmp(&tb).unwrap_or(std::cmp::Ordering::Equal)
    });
    let start = (0..4)
        .min_by(|&i, &j| {
            let s = |q: (f32, f32)| q.0 + q.1;
            s(v[i]).partial_cmp(&s(v[j])).unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or(0);
    [v[start], v[(start + 1) % 4], v[(start + 2) % 4], v[(start + 3) % 4]]
}

/// The user's saved mockup templates: one file each in the settings
/// folder's `mockups`, a JSON with the background picture (PNG, base64)
/// and the print areas, the same file Export template writes.
pub mod saved {
    use super::{Area, PhotoFile};
    use base64::Engine as _;
    use serde::{Deserialize, Serialize};
    use std::cell::RefCell;

    /// The template file's extension.
    pub const EXT: &str = "tdmockup";

    #[derive(Debug, Clone, PartialEq)]
    pub struct SavedTemplate {
        pub name: String,
        pub png: tracedraw_core::SharedBytes,
        pub width: u32,
        pub height: u32,
        pub areas: Vec<Area>,
        pub one_per_area: bool,
    }

    impl SavedTemplate {
        pub fn photo(&self) -> PhotoFile {
            PhotoFile {
                png: self.png.clone(),
                width: self.width,
                height: self.height,
                name: self.name.clone(),
            }
        }
    }

    #[derive(Serialize, Deserialize)]
    struct File {
        kind: String,
        version: u32,
        name: String,
        width: u32,
        height: u32,
        picture: String,
        areas: Vec<Area>,
        #[serde(default)]
        one_per_area: bool,
    }

    const KIND: &str = "tracedraw-mockup-template";

    pub fn to_json(t: &SavedTemplate) -> String {
        let f = File {
            kind: KIND.into(),
            version: 1,
            name: t.name.clone(),
            width: t.width,
            height: t.height,
            picture: base64::engine::general_purpose::STANDARD.encode(&t.png[..]),
            areas: t.areas.clone(),
            one_per_area: t.one_per_area,
        };
        serde_json::to_string(&f).unwrap_or_default()
    }

    pub fn from_json(s: &str) -> Option<SavedTemplate> {
        let f: File = serde_json::from_str(s).ok()?;
        if f.kind != KIND || f.name.trim().is_empty() {
            return None;
        }
        let png = base64::engine::general_purpose::STANDARD.decode(f.picture.as_bytes()).ok()?;
        let img = image::load_from_memory(&png).ok()?;
        Some(SavedTemplate {
            name: f.name.trim().to_string(),
            png: png.into(),
            width: img.width(),
            height: img.height(),
            areas: f.areas,
            one_per_area: f.one_per_area,
        })
    }

    fn dir() -> Option<std::path::PathBuf> {
        crate::settings::config_dir().map(|d| d.join("mockups"))
    }

    thread_local! {
        static LIST: RefCell<Option<Vec<SavedTemplate>>> = const { RefCell::new(None) };
    }

    /// The saved templates, by name (read once, again after a change).
    pub fn list() -> Vec<SavedTemplate> {
        LIST.with(|l| {
            if l.borrow().is_none() {
                let mut v: Vec<SavedTemplate> = dir()
                    .map(crate::files::list_dir)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|p| p.extension().is_some_and(|e| e == EXT))
                    .filter_map(|p| crate::files::read_to_string(&p).ok())
                    .filter_map(|j| from_json(&j))
                    .collect();
                v.sort_by_key(|t| t.name.to_lowercase());
                *l.borrow_mut() = Some(v);
            }
            l.borrow().clone().unwrap_or_default()
        })
    }

    fn forget() {
        LIST.with(|l| *l.borrow_mut() = None);
    }

    fn path_of(name: &str) -> Option<std::path::PathBuf> {
        Some(dir()?.join(format!("{}.{EXT}", crate::files::safe_file_name(name))))
    }

    /// Keep `t` (replacing one of the same name). `Err` is the message.
    pub fn save(t: &SavedTemplate) -> Result<(), String> {
        let path = path_of(&t.name).ok_or_else(|| crate::i18n::tr("status.mockup_no_folder"))?;
        if let Some(d) = path.parent() {
            crate::files::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        crate::files::write(&path, to_json(t)).map_err(|e| e.to_string())?;
        forget();
        Ok(())
    }

    /// Remove the saved template `name`.
    pub fn delete(name: &str) {
        if let Some(p) = path_of(name) {
            let _ = crate::files::remove(p);
        }
        forget();
    }
}
