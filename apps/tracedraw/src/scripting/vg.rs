//! The object model VBA macros for drawing suites use, for JavaScript
//! compiled from VBA (`scripting::run_vgcore`): `Application`,
//! `ActiveDocument`, `ActivePage`, `ActiveLayer`, `ActiveSelection`,
//! 1-based `Shapes` and `ShapeRange`, `Shape` with its `Fill`, `Outline`,
//! `Curve` and `Text`, `Color`, lengths in `ActiveDocument.Unit` and the
//! `cdr*` constants, under the names and values those macros expect.
//!
//! The model is JavaScript ([`PRELUDE`]); it reads and changes the
//! drawing through the `vg_*` methods of the script host below, which
//! work in page millimetres with y up from the page's lower left corner.
//! See docs/behavior/vba.md, "Object model".

use super::{id_arg, num, HostInner};
use serde_json::{json, Value};
use tracedraw_core::{
    document::{Shape, ShapeKind},
    geometry::Affine,
    Color, Command, Fill, LayerId, PageId, ShapeId, Stroke,
};

/// What the app shows that macros read but a drawing does not hold.
#[derive(Debug, Clone, Default)]
pub(super) struct AppView {
    /// The app's units, by name ("Millimeters").
    pub units: String,
    /// The centre of the drawing window, page millimetres.
    pub center: (f64, f64),
    /// The nodes selected with the Shape tool (object, node index).
    pub nodes: Vec<(u64, usize)>,
    /// The colour profiles in use: RGB, CMYK, grayscale.
    pub profiles: [String; 3],
    /// The palettes of the Palette Manager (`Application.Palettes`): each
    /// name with its named colours.
    pub palettes: Vec<(String, Vec<(String, Color)>)>,
    /// View > Simulate Overprints is on.
    pub simulate_overprints: bool,
    /// The page sizes the user saved, which name a page's paper before
    /// the built-in ones (`Page.Paper`).
    pub page_sizes: Vec<crate::settings::PageSizePreset>,
}

impl AppView {
    pub fn of(app: &crate::app::App) -> AppView {
        let c = app.view.visible_page_rect(app.canvas_rect).center();
        let p = &app.settings.color;
        let doc_cmyk = app.doc().cmyk_profile.as_ref().map(|d| d.name.clone());
        AppView {
            units: format!("{:?}", app.units),
            center: (c.x, c.y),
            nodes: app
                .node_selection
                .iter()
                .map(|(s, i)| (s.raw(), *i))
                .collect(),
            profiles: [
                p.rgb_profile.clone(),
                doc_cmyk.unwrap_or_else(|| p.cmyk_profile.clone()),
                p.gray_profile.clone(),
            ],
            palettes: app
                .palettes
                .iter()
                .map(|p| (p.display_name(), p.colors.clone()))
                .collect(),
            simulate_overprints: app.simulate_overprints,
            page_sizes: app.settings.page_sizes.clone(),
        }
    }
}

/// A palette for macros: its name and its colours, each with its name.
fn palette_json(name: &str, colors: &[(String, Color)]) -> Value {
    json!({
        "name": name,
        "colors": colors
            .iter()
            .map(|(n, c)| json!({"name": n, "color": c}))
            .collect::<Vec<_>>(),
    })
}

/// The colours pictures among `shapes` (in groups and frames too) use
/// most, up to `max` a picture, joined to `out` when not there yet.
/// Pixels are counted in steps of 8 a channel, so noise does not split
/// one colour into many; fully transparent pixels are left out.
fn bitmap_colors(shapes: &[Shape], max: usize, out: &mut Vec<Color>) {
    for s in shapes {
        match &s.kind {
            ShapeKind::Bitmap { png, .. } => {
                let Ok(img) = crate::files::decode_picture(png) else {
                    continue;
                };
                let img = img.to_rgba8();
                let mut counts = std::collections::HashMap::<[u8; 3], u64>::new();
                for p in img.pixels() {
                    if p[3] == 0 {
                        continue;
                    }
                    let q = |v: u8| (v & 0xF8) | 0x04;
                    *counts.entry([q(p[0]), q(p[1]), q(p[2])]).or_default() += 1;
                }
                let mut ranked: Vec<_> = counts.into_iter().collect();
                ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                for ([r, g, b], _) in ranked.into_iter().take(max) {
                    let c = Color::rgb8(r, g, b);
                    if !out.contains(&c) {
                        out.push(c);
                    }
                }
            }
            ShapeKind::Group { children } => bitmap_colors(children, max, out),
            ShapeKind::ClipFrame { frame, contents } => {
                bitmap_colors(std::slice::from_ref(frame), max, out);
                bitmap_colors(contents, max, out);
            }
            _ => {}
        }
    }
}

fn ids(a: &Value, key: &str) -> Vec<ShapeId> {
    a.get(key)
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|v| v.as_u64()).map(ShapeId).collect())
        .unwrap_or_default()
}

fn kind_tag(k: &ShapeKind) -> &'static str {
    match k {
        ShapeKind::Rect { .. } => "rect",
        ShapeKind::Ellipse { .. } => "ellipse",
        ShapeKind::Polygon { .. } => "polygon",
        ShapeKind::Path { .. } => "path",
        ShapeKind::Text { .. } => "text",
        ShapeKind::Group { .. } => "group",
        ShapeKind::ClipFrame { .. } => "clipframe",
        ShapeKind::Table(_) => "table",
        ShapeKind::SymbolInstance { .. } => "symbol",
        ShapeKind::Bitmap { .. } => "bitmap",
    }
}

impl HostInner {
    /// The name of a spot colour's ink: the drawing's ink list first, then
    /// a spot colour of that ink in an open palette. `None` for colours
    /// that are not spot colours, or an ink nobody names.
    fn ink_name(&self, c: Color) -> Option<String> {
        let Color::Spot { ink, .. } = c else {
            return None;
        };
        if let Some(i) = self.doc.ink(ink) {
            return Some(i.name.clone());
        }
        self.view
            .palettes
            .iter()
            .flat_map(|(_, colors)| colors)
            .find(|(_, pc)| matches!(pc, Color::Spot { ink: i, .. } if *i == ink))
            .map(|(n, _)| n.clone())
    }

    /// A spot colour a macro applies whose ink the drawing does not have
    /// yet: the ink joins the drawing's list under its palette name, so
    /// exports print it on a plate of its own.
    fn add_ink_for(&mut self, c: Color) -> Result<(), String> {
        let Color::Spot {
            ink,
            c: cc,
            m,
            y,
            k,
            ..
        } = c
        else {
            return Ok(());
        };
        if self.doc.ink(ink).is_some() {
            return Ok(());
        }
        let name = self
            .ink_name(c)
            .unwrap_or_else(|| format!("Spot {ink:08x}"));
        let mut inks = self.doc.inks.clone();
        inks.push(tracedraw_core::document::Ink {
            id: ink,
            name,
            cmyk: [cc, m, y, k],
        });
        self.run(Command::SetInks { inks })
    }
    /// The top-level layer holding `id` (nested objects: their outermost
    /// group's layer).
    pub(super) fn layer_of(&self, id: ShapeId) -> Result<LayerId, String> {
        let top = self.doc.ancestors(id).first().copied().unwrap_or(id);
        self.doc
            .locate(top)
            .map(|(l, _)| l)
            .map_err(|e| e.to_string())
    }

    /// The page a layer belongs to; master layers count as the active
    /// page's.
    fn page_of_layer(&self, layer: LayerId) -> PageId {
        self.doc
            .pages
            .iter()
            .find(|p| p.layers.iter().any(|l| l.id == layer))
            .map(|p| p.id)
            .unwrap_or(self.page)
    }

    /// Break an object's contour, blend or extrude into plain objects in
    /// its place in the stack: the object keeps its id, the steps get new
    /// ones. The ids come back bottom first.
    fn break_effects_apart(&mut self, s: &Shape) -> Result<Vec<u64>, String> {
        let (layer, index) = self.doc.locate(s.id).map_err(|e| e.to_string())?;
        let above = self
            .doc
            .layer(layer)
            .ok()
            .and_then(|l| l.shapes.get(index + 1).map(|o| o.id));
        let mut fresh = Vec::new();
        let parts = tracedraw_core::live::break_apart(s, || {
            let id = std::sync::Arc::make_mut(&mut self.doc).ids_mut().shape();
            fresh.push(id);
            id
        });
        if let Some(last) = fresh.last() {
            self.next_id = self.next_id.max(last.raw() + 1);
        }
        self.run(Command::DeleteShapes {
            shapes: vec![s.id],
        })?;
        let added: Vec<ShapeId> = parts.iter().map(|p| p.id).collect();
        for p in parts {
            self.run(Command::AddShape { layer, shape: p })?;
        }
        if let Some(reference) = above {
            self.run(Command::OrderRelative {
                shapes: added.clone(),
                reference,
                in_front: false,
            })?;
        }
        Ok(added.iter().map(|i| i.raw()).collect())
    }

    /// A copy of `s` with new ids for it and everything inside it, and no
    /// identity of its own yet (the engine gives one).
    pub(super) fn fresh_ids(&mut self, mut s: Shape) -> Shape {
        match &mut s.kind {
            ShapeKind::Group { children } => {
                let kids = std::mem::take(children);
                *children = kids.into_iter().map(|c| self.fresh_ids(c)).collect();
            }
            ShapeKind::ClipFrame { frame, contents } => {
                let f = std::mem::replace(
                    frame.as_mut(),
                    Shape::new(ShapeId(0), ShapeKind::Group { children: vec![] }),
                );
                **frame = self.fresh_ids(f);
                let kids = std::mem::take(contents);
                *contents = kids.into_iter().map(|c| self.fresh_ids(c)).collect();
            }
            _ => {}
        }
        s.id = self.new_id();
        s.uid = None;
        s
    }

    /// Group objects lying on layers into one group placed where the
    /// lowest of them was, without the drawing minting the group's id
    /// itself (so the id is the same when the batch replays).
    pub(super) fn group_shapes(&mut self, members: &[ShapeId]) -> Result<ShapeId, String> {
        let mut located: Vec<(ShapeId, LayerId, usize)> = members
            .iter()
            .map(|id| {
                self.doc
                    .locate(*id)
                    .map(|(l, i)| (*id, l, i))
                    .map_err(|e| e.to_string())
            })
            .collect::<Result<_, _>>()?;
        if located.is_empty() {
            return Err("nothing to group".into());
        }
        let rank = |doc: &tracedraw_core::Document, l: LayerId| {
            doc.all_layers()
                .position(|x| x.id == l)
                .unwrap_or(usize::MAX)
        };
        located.sort_by_key(|(_, l, i)| (rank(&self.doc, *l), *i));
        let (layer, insert_at) = (located[0].1, located[0].2);
        let children: Vec<Shape> = located
            .iter()
            .filter_map(|(id, _, _)| self.doc.find_shape(*id).cloned())
            .collect();
        self.run(Command::DeleteShapes {
            shapes: located.iter().map(|(id, _, _)| *id).collect(),
        })?;
        let gid = self.new_id();
        let mut group = Shape::new(gid, ShapeKind::Group { children });
        group.stroke = None;
        group.fill = Fill::None;
        self.run(Command::AddShape {
            layer,
            shape: group,
        })?;
        let n = self.doc.layer(layer).map(|l| l.shapes.len()).unwrap_or(1);
        self.run(Command::Reorder {
            shape: gid,
            layer,
            index: insert_at.min(n - 1),
        })?;
        Ok(gid)
    }

    fn info(&self, id: ShapeId) -> Result<Value, String> {
        let s = self
            .doc
            .find_shape(id)
            .ok_or_else(|| format!("no shape {}", id.raw()))?;
        let on_page = self.doc.shape_on_page(id).unwrap_or_else(|| s.clone());
        let [a, b, ..] = on_page.transform.as_coeffs();
        let parent = self.doc.ancestors(id).last().map(|p| p.raw());
        let (children, frame, contents): (Vec<u64>, Option<u64>, Vec<u64>) = match &s.kind {
            ShapeKind::Group { children } => {
                (children.iter().map(|c| c.id.raw()).collect(), None, vec![])
            }
            ShapeKind::ClipFrame { frame, contents } => (
                vec![],
                Some(frame.id.raw()),
                contents.iter().map(|c| c.id.raw()).collect(),
            ),
            _ => (vec![], None, vec![]),
        };
        let layer = self.layer_of(id).ok();
        let page = layer.map(|l| self.page_of_layer(l)).unwrap_or(self.page);
        let effects: Vec<Value> = s
            .effects
            .iter()
            .filter_map(|e| {
                serde_json::to_value(e)
                    .ok()
                    .and_then(|v| v.get("effect").cloned())
            })
            .collect();
        Ok(json!({
            "id": id.raw(),
            "kind": kind_tag(&s.kind),
            "qr": s.qr.is_some(),
            "name": s.name.clone().unwrap_or_default(),
            "locked": s.locked,
            "visible": s.visible,
            "opacity": s.opacity,
            "overprint_fill": s.overprint_fill,
            "overprint_outline": s.overprint_outline,
            "layer": layer.map(|l| l.raw()),
            "page": page.raw(),
            "parent": parent,
            "children": children,
            "frame": frame,
            "contents": contents,
            "data": s.data,
            "fill": s.fill,
            "stroke": s.stroke,
            "rotation": b.atan2(a).to_degrees(),
            "effects": effects,
            "uid": s.uid,
            "transparency_mask": s.effects.iter().find_map(|e| match e {
                tracedraw_core::live::Effect::Transparency { mask, .. } => Some(match mask {
                    Fill::Fountain(_) => "fountain",
                    Fill::Pattern(_) => "pattern",
                    Fill::Texture(_) => "texture",
                    _ => "uniform",
                }),
                _ => None,
            }),
        }))
    }

    /// The box of the objects; with `outline`, widened by half of each
    /// object's outline, as CorelDRAW's `GetBoundingBox(..., True)`
    /// gives it (#2165: crop marks are placed from it).
    fn bounds_with(
        &self,
        list: &[ShapeId],
        outline: bool,
    ) -> Option<tracedraw_core::geometry::Rect> {
        fn half_outline(s: &Shape) -> f64 {
            let own = s.stroke.as_ref().map_or(0.0, |k| k.width.max(0.0) / 2.0);
            match &s.kind {
                ShapeKind::Group { children } => {
                    children.iter().map(half_outline).fold(own, f64::max)
                }
                _ => own,
            }
        }
        list.iter()
            .filter_map(|id| self.doc.shape_on_page(*id))
            .map(|s| {
                let b = s.bounds();
                if outline {
                    let h = half_outline(&s);
                    b.inflate(h, h)
                } else {
                    b
                }
            })
            .reduce(|a, b| a.union(b))
    }

    /// The `vg_*` methods; `None` for a name that is not one of them.
    pub(super) fn vg_call(&mut self, method: &str, a: &Value) -> Result<Option<Value>, String> {
        Ok(Some(match method {
            "vg_doc" => json!({
                "title": self.doc.title,
                "file": self.file,
                "page": self.page.raw(),
                "layer": self.layer.map(|l| l.raw()),
                "pages": self.doc.pages.iter().map(|p| p.id.raw()).collect::<Vec<_>>(),
                "selection": self.selection.iter().map(|s| s.raw()).collect::<Vec<_>>(),
                // A new title alone is no change to save (#4512).
                "changed": self.commands.iter().skip(self.clean_at).any(|c| !matches!(c, Command::SetTitle { .. })),
                "dpi": self.doc.metadata.resolution_dpi,
                "units": self.view.units,
                "view": [self.view.center.0, self.view.center.1],
                "profiles": self.view.profiles,
                "master": self.doc.master.iter().map(|l| l.id.raw()).collect::<Vec<_>>(),
                "simulate_overprints": self.view.simulate_overprints,
            }),
            "vg_info" => self.info(ShapeId(id_arg(a, "id")?))?,
            "vg_default_stroke" => {
                serde_json::to_value(Stroke::default()).map_err(|e| e.to_string())?
            }
            "vg_exists" => json!({"yes": self.doc.find_shape(ShapeId(id_arg(a, "id")?)).is_some()}),
            "vg_bounds" => {
                let list = ids(a, "ids");
                let outline = a.get("outline").and_then(|v| v.as_bool()).unwrap_or(false);
                match self.bounds_with(&list, outline) {
                    Some(b) => json!({"x0": b.x0, "y0": b.y0, "x1": b.x1, "y1": b.y1}),
                    None => json!({"x0": 0.0, "y0": 0.0, "x1": 0.0, "y1": 0.0}),
                }
            }
            "vg_transform" => {
                let list = ids(a, "ids");
                let m: Vec<f64> = a
                    .get("m")
                    .and_then(|m| m.as_array())
                    .map(|m| m.iter().filter_map(|v| v.as_f64()).collect())
                    .unwrap_or_default();
                if m.len() != 6 || m.iter().any(|v| !v.is_finite()) {
                    return Err("bad transform".into());
                }
                if !list.is_empty() {
                    self.run(Command::TransformShapes {
                        shapes: list,
                        transform: Affine::new([m[0], m[1], m[2], m[3], m[4], m[5]]),
                    })?;
                }
                json!({})
            }
            "vg_kind" => {
                let s = self.shape(id_arg(a, "id")?)?;
                serde_json::to_value(&s.kind).map_err(|e| e.to_string())?
            }
            "vg_set_kind" => {
                let shape = ShapeId(id_arg(a, "id")?);
                let kind: ShapeKind =
                    serde_json::from_value(a.get("kind").cloned().unwrap_or(Value::Null))
                        .map_err(|e| format!("not a shape: {e}"))?;
                self.run(Command::SetShapeKind { shape, kind })?;
                json!({})
            }
            "vg_set_fill" => {
                let fill: Fill =
                    serde_json::from_value(a.get("fill").cloned().unwrap_or(Value::Null))
                        .map_err(|e| format!("not a fill: {e}"))?;
                let shapes = ids(a, "ids");
                if !shapes.is_empty() {
                    if let Fill::Solid(c) = &fill {
                        self.add_ink_for(*c)?;
                    }
                    self.run(Command::SetFill { shapes, fill })?;
                }
                json!({})
            }
            "vg_set_stroke" => {
                let stroke: Option<Stroke> = match a.get("stroke") {
                    None | Some(Value::Null) => None,
                    Some(v) => Some(
                        serde_json::from_value(v.clone())
                            .map_err(|e| format!("not an outline: {e}"))?,
                    ),
                };
                let shapes = ids(a, "ids");
                if !shapes.is_empty() {
                    self.run(Command::SetStroke { shapes, stroke })?;
                }
                json!({})
            }
            "vg_props" => {
                let shapes = ids(a, "ids");
                if shapes.is_empty() {
                    return Ok(Some(json!({})));
                }
                let flag = |k: &str| a.get(k).and_then(|v| v.as_bool());
                if let Some(locked) = flag("locked") {
                    self.run(Command::SetLocked {
                        shapes: shapes.clone(),
                        locked,
                    })?;
                }
                if let Some(visible) = flag("visible") {
                    self.run(Command::SetVisible {
                        shapes: shapes.clone(),
                        visible,
                    })?;
                }
                if flag("overprint_fill").is_some() || flag("overprint_outline").is_some() {
                    self.run(Command::SetOverprint {
                        shapes: shapes.clone(),
                        fill: flag("overprint_fill"),
                        outline: flag("overprint_outline"),
                    })?;
                }
                if let Some(o) = a.get("opacity").and_then(|v| v.as_f64()) {
                    self.run(Command::SetOpacity {
                        shapes: shapes.clone(),
                        opacity: o.clamp(0.0, 1.0),
                    })?;
                }
                json!({})
            }
            "vg_set_data" => {
                let shape = ShapeId(id_arg(a, "id")?);
                let data: Vec<(String, String)> =
                    serde_json::from_value(a.get("data").cloned().unwrap_or(Value::Null))
                        .map_err(|e| e.to_string())?;
                self.run(Command::SetObjectData { shape, data })?;
                json!({})
            }
            "vg_order" => {
                let list = ids(a, "ids");
                let op = a.get("op").and_then(|v| v.as_str()).unwrap_or("front");
                for id in list {
                    let (layer, i) = self.doc.locate(id).map_err(|e| e.to_string())?;
                    let n = self.doc.layer(layer).map(|l| l.shapes.len()).unwrap_or(1);
                    match op {
                        "front_of" | "back_of" => {
                            let reference = ShapeId(id_arg(a, "ref")?);
                            self.run(Command::OrderRelative {
                                shapes: vec![id],
                                reference,
                                in_front: op == "front_of",
                            })?;
                        }
                        _ => {
                            let index = match op {
                                "front" => n - 1,
                                "back" => 0,
                                "forward" => (i + 1).min(n - 1),
                                _ => i.saturating_sub(1),
                            };
                            self.run(Command::Reorder {
                                shape: id,
                                layer,
                                index,
                            })?;
                        }
                    }
                }
                json!({})
            }
            "vg_group" => {
                let list = ids(a, "ids");
                // One object makes a group of one, as macros expect when
                // they group whatever a page holds (#4512).
                if list.is_empty() {
                    return Err("nothing to group".into());
                }
                json!({"id": self.group_shapes(&list)?.raw()})
            }
            "vg_ungroup" => {
                let all = a.get("all").and_then(|v| v.as_bool()).unwrap_or(false);
                let mut out = Vec::new();
                let mut todo = vec![ShapeId(id_arg(a, "id")?)];
                while let Some(g) = todo.pop() {
                    let s = self.shape(g.raw())?;
                    let ShapeKind::Group { children } = &s.kind else {
                        out.push(g.raw());
                        continue;
                    };
                    let kids: Vec<ShapeId> = children.iter().map(|c| c.id).collect();
                    self.run(Command::Ungroup { group: g })?;
                    for k in kids {
                        let nested = matches!(
                            self.doc.find_shape(k).map(|s| &s.kind),
                            Some(ShapeKind::Group { .. })
                        );
                        if all && nested {
                            todo.push(k);
                        } else {
                            out.push(k.raw());
                        }
                    }
                }
                json!({"ids": out})
            }
            "vg_combine" => {
                let list = ids(a, "ids");
                if list.is_empty() {
                    return Err("nothing to combine".into());
                }
                let keep = list[0];
                self.run(Command::Combine {
                    shapes: list.clone(),
                    style: None,
                })?;
                let id = if self.doc.find_shape(keep).is_some() {
                    keep
                } else {
                    list.iter()
                        .copied()
                        .find(|id| self.doc.find_shape(*id).is_some())
                        .ok_or("combine left nothing")?
                };
                json!({"id": id.raw()})
            }
            "vg_break_apart" => {
                let id = ShapeId(id_arg(a, "id")?);
                let s = self.shape(id.raw())?;
                // A contour, blend or extrude breaks into the object and its
                // steps, as Break Apart does from the menu (#5147).
                if s.effects.iter().any(|e| {
                    matches!(
                        e,
                        tracedraw_core::live::Effect::Contour { .. }
                            | tracedraw_core::live::Effect::Blend { .. }
                            | tracedraw_core::live::Effect::Extrude { .. }
                    )
                }) {
                    let out = self.break_effects_apart(&s)?;
                    self.selection = out.iter().map(|i| ShapeId(*i)).collect();
                    return Ok(Some(json!({ "ids": out })));
                }
                let path = match &s.kind {
                    ShapeKind::Path { path, .. } => path.clone(),
                    _ => s.local_path(),
                };
                // One curve per subpath: the first keeps the object.
                let mut parts: Vec<tracedraw_core::BezPath> = Vec::new();
                for el in path.elements() {
                    if matches!(el, tracedraw_core::geometry::PathEl::MoveTo(_)) || parts.is_empty()
                    {
                        parts.push(tracedraw_core::BezPath::new());
                    }
                    if let Some(p) = parts.last_mut() {
                        p.push(*el);
                    }
                }
                let closed = |p: &tracedraw_core::BezPath| {
                    p.elements()
                        .iter()
                        .any(|e| matches!(e, tracedraw_core::geometry::PathEl::ClosePath))
                };
                let mut out = vec![id.raw()];
                if parts.len() > 1 {
                    let layer = self.layer_of(id)?;
                    let first = parts.remove(0);
                    self.run(Command::SetShapeKind {
                        shape: id,
                        kind: ShapeKind::Path {
                            closed: closed(&first),
                            path: first,
                        },
                    })?;
                    for p in parts {
                        let mut piece = s.clone();
                        piece.kind = ShapeKind::Path {
                            closed: closed(&p),
                            path: p,
                        };
                        let piece = self.fresh_ids(piece);
                        out.push(piece.id.raw());
                        self.run(Command::AddShape {
                            layer,
                            shape: piece,
                        })?;
                    }
                }
                // The pieces come out selected, as from the menu: macros
                // read them back from `ActiveSelectionRange` (#5147).
                self.selection = out.iter().map(|i| ShapeId(*i)).collect();
                json!({"ids": out})
            }
            "vg_boolean" => {
                use tracedraw_core::shaping::{overlay, Op};
                let target = ShapeId(id_arg(a, "target")?);
                let others = ids(a, "others");
                let op = a.get("op").and_then(|v| v.as_str()).unwrap_or("weld");
                let t = self.doc.shape_on_page(target).ok_or("no target")?;
                let mut result = t.page_path();
                for o in &others {
                    let p = self.doc.shape_on_page(*o).ok_or("no shape")?.page_path();
                    result = overlay(
                        &result,
                        &p,
                        match op {
                            "trim" => Op::Trim,
                            "intersect" => Op::Intersect,
                            _ => Op::Weld,
                        },
                    );
                }
                if result.elements().is_empty() {
                    return Ok(Some(json!({"id": Value::Null})));
                }
                let layer = self.layer_of(target)?;
                let id = self.new_id();
                let mut shape = Shape::new(
                    id,
                    ShapeKind::Path {
                        path: result,
                        closed: true,
                    },
                );
                shape.fill = t.fill.clone();
                shape.stroke = t.stroke.clone();
                shape.opacity = t.opacity;
                self.run(Command::AddShape { layer, shape })?;
                let leave_target = a
                    .get("leave_target")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let leave_source = a
                    .get("leave_source")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let mut gone: Vec<ShapeId> = Vec::new();
                if !leave_target {
                    gone.push(target);
                }
                if !leave_source {
                    gone.extend(others.iter().copied());
                }
                if !gone.is_empty() {
                    self.run(Command::DeleteShapes {
                        shapes: gone.clone(),
                    })?;
                    self.selection.retain(|s| !gone.contains(s));
                }
                json!({"id": id.raw()})
            }
            "vg_duplicate" => {
                let (dx, dy) = (num(a, "dx", 0.0), num(a, "dy", 0.0));
                let mut out = Vec::new();
                for id in ids(a, "ids") {
                    let layer = self.layer_of(id)?;
                    let Some(s) = self.doc.shape_on_page(id) else {
                        continue;
                    };
                    let mut copy = self.fresh_ids(s);
                    copy.transform_by(Affine::translate((dx, dy)));
                    out.push(copy.id.raw());
                    self.run(Command::AddShape { layer, shape: copy })?;
                }
                json!({"ids": out})
            }
            // Copy, Cut and Paste (#2165: a tiling macro copies its crop
            // marks and pastes them for the other side).
            "vg_copy" | "vg_cut" => {
                let list: Vec<ShapeId> = ids(a, "ids")
                    .into_iter()
                    .filter(|id| self.doc.shape_on_page(*id).is_some())
                    .collect();
                if list.is_empty() {
                    return Err("nothing to copy".into());
                }
                self.clip = list
                    .iter()
                    .filter_map(|id| self.doc.shape_on_page(*id))
                    .collect();
                if method == "vg_cut" {
                    self.run(Command::DeleteShapes {
                        shapes: list.clone(),
                    })?;
                    self.selection.retain(|s| !list.contains(s));
                }
                json!({})
            }
            "vg_paste" => {
                if self.clip.is_empty() {
                    return Err("the clipboard is empty".into());
                }
                let layer = self.layer_for(a)?;
                let mut out = Vec::new();
                for s in self.clip.clone() {
                    let copy = self.fresh_ids(s);
                    out.push(copy.id);
                    self.run(Command::AddShape { layer, shape: copy })?;
                }
                // What is pasted is selected.
                self.selection = out.clone();
                json!({"ids": out.iter().map(|i| i.raw()).collect::<Vec<_>>()})
            }
            "vg_delete" => {
                let list: Vec<ShapeId> = ids(a, "ids")
                    .into_iter()
                    .filter(|id| self.doc.find_shape(*id).is_some())
                    .collect();
                if !list.is_empty() {
                    self.run(Command::DeleteShapes {
                        shapes: list.clone(),
                    })?;
                    self.selection.retain(|s| !list.contains(s));
                }
                json!({})
            }
            "vg_add_shape" => {
                let layer = self.layer_for(a)?;
                let kind: ShapeKind =
                    serde_json::from_value(a.get("kind").cloned().unwrap_or(Value::Null))
                        .map_err(|e| format!("not a shape: {e}"))?;
                let mut s = Shape::new(ShapeId(0), kind);
                if let Some(f) = a.get("fill").filter(|v| !v.is_null()) {
                    s.fill = serde_json::from_value(f.clone()).map_err(|e| e.to_string())?;
                }
                match a.get("stroke") {
                    Some(Value::Null) => s.stroke = None,
                    Some(v) => {
                        s.stroke =
                            Some(serde_json::from_value(v.clone()).map_err(|e| e.to_string())?)
                    }
                    None => {}
                }
                self.add(layer, s)?
            }
            "vg_set_title" => {
                // `Document.Name` set: the drawing's title (#4512).
                let title = a.get("title").and_then(|t| t.as_str()).unwrap_or("").to_string();
                self.run(Command::SetTitle { title })?;
                json!({})
            }
            "vg_use_layer_page" => {
                // Drawing or importing on a layer of another page makes
                // that page the active one (#4512); a master layer leaves
                // it alone.
                let layer = LayerId(id_arg(a, "layer")?);
                self.page = self.page_of_layer(layer);
                json!({})
            }
            "vg_page" if id_arg(a, "page")? == 0 => {
                // The master page: the layers drawn on every page.
                let size = self.doc.page(self.page).map(|p| p.size).unwrap_or_default();
                let master: Vec<u64> = self.doc.master.iter().map(|l| l.id.raw()).collect();
                json!({"name": "Master Page", "w": size.width, "h": size.height, "index": 0,
                       "layers": master, "master": master})
            }
            "vg_page" => {
                let pid = PageId(id_arg(a, "page")?);
                let (i, p) = self
                    .doc
                    .pages
                    .iter()
                    .enumerate()
                    .find(|(_, p)| p.id == pid)
                    .ok_or("no page")?;
                // The paper the size is, by name ("A4"), or "" for a
                // size of its own (#1255).
                let paper = crate::ui::dialogs::paper_name(p.size, &self.view.page_sizes)
                    .unwrap_or_default();
                json!({
                    "name": p.name, "w": p.size.width, "h": p.size.height, "index": i + 1,
                    "paper": paper,
                    "layers": p.layers.iter().map(|l| l.id.raw()).collect::<Vec<_>>(),
                    "master": self.doc.master.iter().map(|l| l.id.raw()).collect::<Vec<_>>(),
                })
            }
            "vg_paper_size" => {
                // The size of a paper by name, the user's saved sizes
                // first, portrait.
                let name = a.get("name").and_then(|n| n.as_str()).unwrap_or("");
                let size = self
                    .view
                    .page_sizes
                    .iter()
                    .find(|p| p.name.eq_ignore_ascii_case(name))
                    .map(|p| (p.width_mm, p.height_mm))
                    .or_else(|| {
                        crate::ui::dialogs::paper_presets()
                            .into_iter()
                            .find(|(n, _)| n.eq_ignore_ascii_case(name))
                            .map(|(_, s)| (s.width, s.height))
                    });
                match size {
                    Some((w, h)) => json!({"w": w.min(h), "h": w.max(h)}),
                    None => json!({}),
                }
            }
            "vg_rename_page" => {
                let page = PageId(id_arg(a, "page")?);
                let name = a
                    .get("name")
                    .and_then(|n| n.as_str())
                    .unwrap_or("")
                    .to_string();
                self.run(Command::RenamePage { page, name })?;
                json!({})
            }
            "vg_delete_page" => {
                let page = PageId(id_arg(a, "page")?);
                if self.doc.pages.len() < 2 {
                    return Err("a drawing keeps one page at least".into());
                }
                self.run(Command::DeletePage { page })?;
                if self.page == page {
                    self.page = self.doc.pages[0].id;
                    self.layer = self.doc.pages[0].layers.last().map(|l| l.id);
                }
                json!({})
            }
            "vg_insert_pages" => {
                let count = num(a, "count", 1.0).max(1.0) as usize;
                // 0-based place for the first new page; at the end by default.
                let at = a
                    .get("at")
                    .and_then(|v| v.as_u64())
                    .map(|v| v as usize)
                    .unwrap_or(self.doc.pages.len());
                let size = self
                    .doc
                    .page(self.page)
                    .map(|p| p.size)
                    .unwrap_or(tracedraw_core::document::paper::A4);
                let mut out = Vec::new();
                for k in 0..count {
                    self.run(Command::AddPage {
                        name: None,
                        size,
                        layer: None,
                    })?;
                    let page = self.doc.pages.last().map(|p| p.id).ok_or("no page")?;
                    let to = (at + k).min(self.doc.pages.len() - 1);
                    if to != self.doc.pages.len() - 1 {
                        self.run(Command::MovePage { page, to })?;
                    }
                    out.push(page.raw());
                }
                json!({"ids": out})
            }
            "vg_layer" => {
                let id = LayerId(id_arg(a, "layer")?);
                let l = self.doc.layer(id).map_err(|e| e.to_string())?;
                let master = self.doc.master.iter().any(|m| m.id == id);
                json!({"name": l.name, "visible": l.visible, "printable": l.printable,
                       "locked": l.locked, "master": master,
                       "page": self.page_of_layer(id).raw()})
            }
            "vg_layer_set" => {
                let layer = LayerId(id_arg(a, "layer")?);
                if let Some(printable) = a.get("printable").and_then(|v| v.as_bool()) {
                    self.run(Command::SetLayerPrintable { layer, printable })?;
                }
                if let Some(locked) = a.get("locked").and_then(|v| v.as_bool()) {
                    self.run(Command::SetLayerLocked { layer, locked })?;
                }
                json!({})
            }
            // Layer.MoveAbove / MoveBelow (#5176): next to a layer of the
            // same page (or both master layers); later layers lie on top.
            "vg_layer_move" => {
                let layer = LayerId(id_arg(a, "layer")?);
                let other = LayerId(id_arg(a, "other")?);
                let above = a.get("above").and_then(|v| v.as_bool()).unwrap_or(true);
                if layer == other {
                    return Ok(Some(json!({})));
                }
                let lists = std::iter::once(&self.doc.master).chain(self.doc.pages.iter().map(|p| &p.layers));
                let mut order: Option<Vec<LayerId>> = None;
                for l in lists {
                    if l.iter().any(|x| x.id == layer) && l.iter().any(|x| x.id == other) {
                        order = Some(l.iter().map(|x| x.id).filter(|id| *id != layer).collect());
                    }
                }
                let order = order.ok_or("the layers are not on the same page")?;
                let j = order.iter().position(|id| *id == other).ok_or("no layer")?;
                let index = if above { j + 1 } else { j };
                self.run(Command::ReorderLayer { layer, index })?;
                json!({})
            }
            "vg_delete_layer" => {
                let layer = LayerId(id_arg(a, "layer")?);
                self.run(Command::DeleteLayer { layer })?;
                if self.layer == Some(layer) {
                    self.layer = self
                        .doc
                        .page(self.page)
                        .ok()
                        .and_then(|p| p.layers.last().map(|l| l.id));
                }
                json!({})
            }
            "vg_length" => {
                use kurbo::ParamCurveArclen;
                let s = self
                    .doc
                    .shape_on_page(ShapeId(id_arg(a, "id")?))
                    .ok_or("no shape")?;
                let path = s.page_path();
                let len: f64 = path.segments().map(|seg| seg.arclen(1e-4)).sum();
                json!({"length": len})
            }
            // SubPath.Segments and Segment (#5176): each segment between two
            // nodes with its kind, control points and length, page mm.
            "curve_segments" => {
                let s = self.shape(id_arg(a, "id")?)?;
                let segs = curve_segments(&s);
                json!({"segments": segs.iter().map(|g| {
                    let pts: Vec<f64> = g.points().iter().flat_map(|p| [p.x, p.y]).collect();
                    json!({"sub": g.sub, "start": g.start, "end": g.end,
                           "curve": g.is_curve(), "p": pts, "length": g.length()})
                }).collect::<Vec<_>>()})
            }
            // Segment.GetPointPositionAt (#5176): `kind` 0 the curve's own
            // parameter, 1 a share of the length (0..1), 2 a length in mm
            // from the start.
            "segment_point" => {
                let s = self.shape(id_arg(a, "id")?)?;
                let segs = curve_segments(&s);
                let i = a.get("seg").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let g = segs.get(i).ok_or("no segment")?;
                let kind = a.get("kind").and_then(|v| v.as_u64()).unwrap_or(1);
                let p = g.point_at(num(a, "offset", 0.0), kind);
                json!({"x": p.x, "y": p.y})
            }
            // Application.VBE changed the macro's project (#5175).
            "vbe_put" => {
                self.vbe = a.get("project").cloned();
                json!({})
            }
            // Application.FontList: the families the font lists offer.
            "vg_fonts" => json!({"families": tracedraw_text::fonts().families()}),
            "vg_palettes" => json!({
                "palettes": self
                    .view
                    .palettes
                    .iter()
                    .map(|(name, colors)| palette_json(name, colors))
                    .collect::<Vec<_>>(),
            }),
            "vg_doc_palette" => {
                let colors: Vec<(String, Color)> = self
                    .doc
                    .palette
                    .iter()
                    .map(|c| (self.ink_name(*c).unwrap_or_default(), *c))
                    .collect();
                palette_json(&self.doc.title, &colors)
            }
            // Document.AddColorsToDocPalette (#5835): every colour the
            // drawing uses joins the document palette after the ones
            // already there; with AddBitmapColors, also the colours
            // pictures use most, up to MaxBitmapColors a picture.
            "vg_add_doc_colors" => {
                let mut colors = self.doc.palette.clone();
                let all: Vec<Shape> = self
                    .doc
                    .all_layers()
                    .flat_map(|l| l.shapes.iter().cloned())
                    .collect();
                crate::app::App::colors_of(&all, &mut colors);
                if a.get("bitmaps").and_then(|v| v.as_bool()).unwrap_or(false) {
                    let max = a.get("max").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let max = if max >= 1.0 {
                        max.min(256.0) as usize
                    } else {
                        16
                    };
                    bitmap_colors(&all, max, &mut colors);
                }
                if colors != self.doc.palette {
                    self.run(Command::SetDocumentPalette { colors })?;
                }
                json!({})
            }
            // Palette.RemoveColor / AddColor on the document palette (#5835).
            "vg_doc_palette_remove" => {
                let i = num(a, "index", 0.0);
                let mut colors = self.doc.palette.clone();
                if !(i >= 1.0 && (i as usize) <= colors.len()) {
                    return Err(format!("The index is out of range: {i}"));
                }
                colors.remove(i as usize - 1);
                self.run(Command::SetDocumentPalette { colors })?;
                json!({})
            }
            "vg_doc_palette_add" => {
                let c: Color = a
                    .get("color")
                    .cloned()
                    .and_then(|v| serde_json::from_value(v).ok())
                    .ok_or("missing colour")?;
                let mut colors = self.doc.palette.clone();
                let i = num(a, "index", 0.0);
                let at = if i >= 1.0 {
                    (i as usize - 1).min(colors.len())
                } else {
                    colors.len()
                };
                colors.insert(at, c);
                self.run(Command::SetDocumentPalette { colors })?;
                json!({})
            }
            "vg_ink_name" => {
                let ink = a.get("ink").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let c = Color::Spot {
                    ink,
                    tint: 1.0,
                    c: 0.0,
                    m: 0.0,
                    y: 0.0,
                    k: 0.0,
                };
                json!({"name": self.ink_name(c).unwrap_or_default()})
            }
            "vg_color" => {
                let c: Color = a
                    .get("color")
                    .cloned()
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or(Color::BLACK);
                let model = a.get("model").and_then(|m| m.as_str()).unwrap_or("RGB");
                let out = c.convert_to(model);
                let [r, g, b] = c.to_rgb8();
                json!({"color": out, "rgb": [r, g, b], "hex": c.to_hex()})
            }
            "vg_save" => {
                if self.trust == super::Trust::Untrusted {
                    return Err("saving is not available here".into());
                }
                let path = &super::macro_path(
                    a.get("path")
                        .and_then(|p| p.as_str())
                        .ok_or("missing path")?,
                );
                let p = std::path::Path::new(path);
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let data = match ext.as_str() {
                    "cdr" => tracedraw_cdr::write::document_to_cdr(&self.doc),
                    _ => tracedraw_text::fonts()
                        .with_carried_fonts(&self.doc)
                        .to_json()
                        .map_err(|e| e.to_string())?
                        .into_bytes(),
                };
                crate::files::write(p, data).map_err(|e| e.to_string())?;
                self.file = Some(path.to_string());
                json!({})
            }
            "vg_export" => {
                if self.trust == super::Trust::Untrusted {
                    return Err("export is not available here: no file access".into());
                }
                let path = &super::macro_path(
                    a.get("path")
                        .and_then(|p| p.as_str())
                        .ok_or("missing path")?,
                );
                let p = std::path::Path::new(path);
                let ext = a
                    .get("format")
                    .and_then(|f| f.as_str())
                    .filter(|f| !f.is_empty())
                    .map(|f| f.to_ascii_lowercase())
                    .or_else(|| {
                        p.extension()
                            .and_then(|e| e.to_str())
                            .map(|e| e.to_ascii_lowercase())
                    })
                    .unwrap_or_default();
                let page = a
                    .get("page")
                    .and_then(|v| v.as_u64())
                    .map(PageId)
                    .unwrap_or(self.page);
                let idx = self
                    .doc
                    .pages
                    .iter()
                    .position(|pg| pg.id == page)
                    .unwrap_or(0);
                // Range = cdrSelection: the selected objects alone, on a
                // page their size (#5134).
                let selection: Vec<Shape> =
                    if a.get("selection").and_then(|v| v.as_bool()) == Some(true) {
                        self.selection
                            .iter()
                            .filter_map(|id| self.doc.shape_on_page(*id))
                            .collect()
                    } else {
                        Vec::new()
                    };
                let picked = (!selection.is_empty())
                    .then(|| crate::export::shapes_document(&self.doc, selection));
                let (doc, idx, page) = match &picked {
                    Some(d) => (d, 0, d.pages[0].id),
                    None => (&*self.doc, idx, page),
                };
                let dpi = num(a, "dpi", 0.0);
                let size_px = (num(a, "w", 0.0), num(a, "h", 0.0));
                let raster = |doc: &tracedraw_core::Document| -> Result<image::RgbaImage, String> {
                    let pg = doc.page(page).map_err(|e| e.to_string())?;
                    // A width in pixels wins over the resolution.
                    let dpi = if size_px.0 > 0.0 {
                        size_px.0 * 25.4 / pg.size.width.max(1e-9)
                    } else if size_px.1 > 0.0 {
                        size_px.1 * 25.4 / pg.size.height.max(1e-9)
                    } else if dpi > 0.0 {
                        dpi
                    } else {
                        96.0
                    };
                    let pm = tracedraw_render::render_page_export_image(doc, page, dpi)
                        .ok_or("render failed")?;
                    let img =
                        image::RgbaImage::from_raw(pm.width(), pm.height(), pm.data().to_vec())
                            .ok_or("render failed")?;
                    Ok(if size_px.0 > 0.0 && size_px.1 > 0.0 {
                        image::imageops::resize(
                            &img,
                            size_px.0 as u32,
                            size_px.1 as u32,
                            image::imageops::FilterType::Lanczos3,
                        )
                    } else {
                        img
                    })
                };
                let encode =
                    |img: &image::RgbaImage, fmt: image::ImageFormat| -> Result<Vec<u8>, String> {
                        let mut out = std::io::Cursor::new(Vec::new());
                        if fmt == image::ImageFormat::Jpeg {
                            image::DynamicImage::ImageRgba8(img.clone())
                                .to_rgb8()
                                .write_to(&mut out, fmt)
                                .map_err(|e| e.to_string())?;
                        } else {
                            img.write_to(&mut out, fmt).map_err(|e| e.to_string())?;
                        }
                        Ok(out.into_inner())
                    };
                let data = match ext.as_str() {
                    "svg" => tracedraw_io::svg::page_to_svg(doc, idx).into_bytes(),
                    "pdf" if a.get("current_page").and_then(|v| v.as_bool()) == Some(true) => {
                        // PDFSettings.PublishRange = pdfCurrentPage.
                        let one = if doc.master.iter().any(|l| l.page_range.is_some()) {
                            doc.with_master_layers_on_pages(&[idx])
                        } else {
                            let mut one = doc.clone();
                            one.pages.retain(|pg| pg.id == page);
                            one
                        };
                        tracedraw_io::pdf::document_to_pdf(&one)
                    }
                    "pdf" => tracedraw_io::pdf::document_to_pdf(doc),
                    "eps" | "ps" => tracedraw_io::eps::document_to_ps(doc).into_bytes(),
                    "cdr" => tracedraw_cdr::write::document_to_cdr(doc),
                    // Version 8 and older: the classic AI file; newer
                    // versions (and none given) the PDF-based one.
                    "ai" if (1..=8).contains(&(num(a, "version", 0.0) as i64)) => {
                        tracedraw_io::ai::page_to_ai8(&tracedraw_io::for_output(doc), idx)
                            .into_bytes()
                    }
                    "ai" => {
                        let mut one = doc.clone();
                        one.pages.retain(|pg| pg.id == page);
                        tracedraw_io::pdf::document_to_pdf(&tracedraw_io::for_output(&one))
                    }
                    "dxf" => tracedraw_io::dxf::page_to_dxf(&tracedraw_io::for_output(doc), idx)
                        .into_bytes(),
                    "emf" => tracedraw_io::emf::page_to_emf(&tracedraw_io::for_output(doc), idx),
                    "wmf" => tracedraw_io::emf::page_to_wmf(&tracedraw_io::for_output(doc), idx),
                    "plt" | "hpgl" => {
                        tracedraw_io::plt::page_to_plt(&tracedraw_io::for_output(doc), idx)
                            .into_bytes()
                    }
                    "tdraw" => tracedraw_text::fonts()
                        .with_carried_fonts(doc)
                        .to_json()
                        .map_err(|e| e.to_string())?
                        .into_bytes(),
                    "png" => encode(&raster(doc)?, image::ImageFormat::Png)?,
                    "jpg" | "jpeg" => encode(&raster(doc)?, image::ImageFormat::Jpeg)?,
                    "bmp" => encode(&raster(doc)?, image::ImageFormat::Bmp)?,
                    "tif" | "tiff" => encode(&raster(doc)?, image::ImageFormat::Tiff)?,
                    "gif" => encode(&raster(doc)?, image::ImageFormat::Gif)?,
                    "webp" => encode(&raster(doc)?, image::ImageFormat::WebP)?,
                    other => return Err(format!("this format cannot be exported: {other}")),
                };
                crate::files::write(p, data).map_err(|e| e.to_string())?;
                json!({})
            }
            "vg_move_to_layer" => {
                let shape = ShapeId(id_arg(a, "id")?);
                let layer = LayerId(id_arg(a, "layer")?);
                let index = self
                    .doc
                    .layer(layer)
                    .map(|l| l.shapes.len())
                    .map_err(|e| e.to_string())?;
                self.run(Command::Reorder {
                    shape,
                    layer,
                    index,
                })?;
                json!({})
            }
            "vg_zorder" => {
                let id = ShapeId(id_arg(a, "id")?);
                let top = self.doc.ancestors(id).first().copied().unwrap_or(id);
                let (layer, i) = self.doc.locate(top).map_err(|e| e.to_string())?;
                let rank = self
                    .doc
                    .all_layers()
                    .position(|l| l.id == layer)
                    .unwrap_or(0);
                json!({"rank": rank as f64 * 1e6 + i as f64})
            }
            "vg_place_inside" => {
                let contents = ids(a, "ids");
                let frame = ShapeId(id_arg(a, "frame")?);
                self.run(Command::PlaceInside { contents, frame })?;
                json!({})
            }
            "vg_clear_shadow" => {
                self.run(Command::SetShadow {
                    shapes: vec![ShapeId(id_arg(a, "id")?)],
                    shadow: None,
                })?;
                json!({})
            }
            "vg_view" => {
                // ActiveView.Type: the enhanced view with overprints turns
                // View > Simulate Overprints on, another view type off.
                if let Some(on) = a.get("simulate_overprints").and_then(|v| v.as_bool()) {
                    self.view.simulate_overprints = on;
                    self.simulate_overprints = Some(on);
                }
                json!({})
            }
            "vg_status" => {
                self.status = a.get("text").and_then(|t| t.as_str()).map(str::to_string);
                json!({})
            }
            "vg_node_selection" => {
                let id = id_arg(a, "id")?;
                let list: Vec<usize> = self
                    .view
                    .nodes
                    .iter()
                    .filter(|(s, _)| *s == id)
                    .map(|(_, i)| *i)
                    .collect();
                json!({"indices": list})
            }
            "vg_guides" => {
                use tracedraw_core::document::GuideLine;
                let page = PageId(id_arg(a, "page")?);
                // Page 0: the master page's guidelines, on every page (#4315).
                let guides = if page.0 == 0 {
                    &self.doc.master_guides
                } else {
                    &self.doc.page(page).map_err(|e| e.to_string())?.guides
                };
                let list: Vec<Value> = guides
                    .iter()
                    .map(|g| match g.line {
                        GuideLine::Horizontal { y } => json!({"x": 0.0, "y": y, "angle": 0.0}),
                        GuideLine::Vertical { x } => json!({"x": x, "y": 0.0, "angle": 90.0}),
                        GuideLine::Angled { x, y, angle } => {
                            json!({"x": x, "y": y, "angle": angle})
                        }
                    })
                    .collect();
                json!({"guides": list})
            }
            "vg_add_guide" | "vg_set_guide" => {
                use tracedraw_core::document::GuideLine;
                let page = PageId(id_arg(a, "page")?);
                let (x, y) = (num(a, "x", 0.0), num(a, "y", 0.0));
                let angle = num(a, "angle", 0.0).rem_euclid(180.0);
                let line = if angle.abs() < 1e-9 {
                    GuideLine::Horizontal { y }
                } else if (angle - 90.0).abs() < 1e-9 {
                    GuideLine::Vertical { x }
                } else {
                    GuideLine::Angled { x, y, angle }
                };
                if page.0 == 0 {
                    let mut guides = self.doc.master_guides.clone();
                    let index = if method == "vg_add_guide" {
                        guides.push(line.into());
                        guides.len() - 1
                    } else {
                        let index = id_arg(a, "index")? as usize;
                        let g = guides.get_mut(index).ok_or("no such guideline")?;
                        g.line = line;
                        index
                    };
                    self.run(Command::SetMasterGuides { guides })?;
                    json!({"index": index})
                } else if method == "vg_add_guide" {
                    self.run(Command::AddGuide {
                        page,
                        guide: line.into(),
                    })?;
                    let n = self.doc.page(page).map(|p| p.guides.len()).unwrap_or(1);
                    json!({"index": n - 1})
                } else {
                    let index = id_arg(a, "index")? as usize;
                    let mut guide = self
                        .doc
                        .page(page)
                        .ok()
                        .and_then(|p| p.guides.get(index).cloned())
                        .ok_or("no such guideline")?;
                    guide.line = line;
                    self.run(Command::MoveGuide { page, index, guide })?;
                    json!({})
                }
            }
            "vg_delete_guide" => {
                let page = PageId(id_arg(a, "page")?);
                let index = id_arg(a, "index")? as usize;
                if page.0 == 0 {
                    let mut guides = self.doc.master_guides.clone();
                    if index < guides.len() {
                        guides.remove(index);
                        self.run(Command::SetMasterGuides { guides })?;
                    }
                } else if self
                    .doc
                    .page(page)
                    .is_ok_and(|p| index < p.guides.len())
                {
                    self.run(Command::DeleteGuide { page, index })?;
                }
                json!({})
            }
            "vg_unlock_all" => {
                let page = id_arg(a, "page")?;
                let layers: Vec<&tracedraw_core::document::Layer> = if page == 0 {
                    self.doc.master.iter().collect()
                } else {
                    self.doc
                        .page(PageId(page))
                        .map(|p| p.layers.iter().collect())
                        .unwrap_or_default()
                };
                let shapes: Vec<ShapeId> = layers
                    .iter()
                    .flat_map(|l| l.shapes.iter().filter(|s| s.locked).map(|s| s.id))
                    .collect();
                if !shapes.is_empty() {
                    self.run(Command::SetLocked {
                        shapes,
                        locked: false,
                    })?;
                }
                json!({})
            }
            "vg_area" => {
                use kurbo::Shape as _;
                let s = self
                    .doc
                    .shape_on_page(ShapeId(id_arg(a, "id")?))
                    .ok_or("no shape")?;
                let path = s.page_path();
                // Each closed subpath's area; holes (opposite winding) count
                // against the total, as the even-odd fill draws them.
                let mut parts: Vec<tracedraw_core::BezPath> = Vec::new();
                for el in path.elements() {
                    if matches!(el, tracedraw_core::geometry::PathEl::MoveTo(_)) || parts.is_empty()
                    {
                        parts.push(tracedraw_core::BezPath::new());
                    }
                    if let Some(p) = parts.last_mut() {
                        p.push(*el);
                    }
                }
                let areas: Vec<f64> = parts.iter().map(|p| p.area().abs()).collect();
                let total = path.area().abs();
                json!({"total": total, "subpaths": areas})
            }
            "vg_bitmap" => {
                let s = self.shape(id_arg(a, "id")?)?;
                let ShapeKind::Bitmap {
                    width_px,
                    height_px,
                    png,
                    ..
                } = &s.kind
                else {
                    return Err("not a bitmap".into());
                };
                let on_page = self.doc.shape_on_page(s.id).unwrap_or_else(|| s.clone());
                let b = on_page.bounds();
                // The PNG header's colour type: 0 gray, 2 RGB, 3 palette,
                // 4 gray with alpha, 6 RGB with alpha.
                let ctype = png.get(25).copied().unwrap_or(6);
                let img = crate::bitmap_fx::decode(png);
                let transparent = img
                    .as_ref()
                    .map(|i| i.pixels().any(|p| p.0[3] < 255))
                    .unwrap_or(false);
                let gray_only = img
                    .as_ref()
                    .map(|i| i.pixels().all(|p| p.0[0] == p.0[1] && p.0[1] == p.0[2]))
                    .unwrap_or(false);
                let bw = gray_only
                    && img
                        .as_ref()
                        .map(|i| i.pixels().all(|p| p.0[0] == 0 || p.0[0] == 255))
                        .unwrap_or(false);
                let mode = match ctype {
                    3 => "paletted",
                    0 | 4 if bw => "bw",
                    0 | 4 => "gray",
                    _ if bw => "bw",
                    _ if gray_only => "gray",
                    _ => "rgb",
                };
                json!({"w": width_px, "h": height_px, "width_mm": b.width(), "height_mm": b.height(),
                       "mode": mode, "transparent": transparent})
            }
            "vg_bitmap_resample" | "vg_bitmap_mode" => {
                let id = ShapeId(id_arg(a, "id")?);
                let s = self.shape(id.raw())?;
                let ShapeKind::Bitmap { rect, png, .. } = &s.kind else {
                    return Err("not a bitmap".into());
                };
                let img = crate::bitmap_fx::decode(png).ok_or("the bitmap cannot be read")?;
                let out = if method == "vg_bitmap_resample" {
                    let w = num(a, "w", img.width() as f64).round().max(1.0) as u32;
                    let h = num(a, "h", img.height() as f64).round().max(1.0) as u32;
                    let how = if a
                        .get("anti_alias")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true)
                    {
                        crate::resample::Method::Smooth
                    } else {
                        crate::resample::Method::Pixels
                    };
                    crate::resample::resample(&img, w, h, how)
                } else {
                    use crate::bitmap_modes::{ConvertMode, ConvertOptions};
                    let mode = match a.get("mode").and_then(|m| m.as_str()).unwrap_or("rgb") {
                        "bw" => ConvertMode::BlackWhite,
                        "gray" => ConvertMode::Grayscale,
                        "paletted" => ConvertMode::Paletted,
                        "cmyk" => ConvertMode::Cmyk,
                        _ => ConvertMode::Rgb,
                    };
                    crate::bitmap_modes::convert_pixels(
                        &img,
                        &ConvertOptions {
                            mode,
                            dithered: a.get("dithered").and_then(|v| v.as_bool()).unwrap_or(false),
                            ..Default::default()
                        },
                    )
                };
                let encoded =
                    crate::bitmap_fx::encode(&out).ok_or("the bitmap cannot be written")?;
                self.run(Command::SetShapeKind {
                    shape: id,
                    kind: ShapeKind::Bitmap {
                        rect: *rect,
                        width_px: out.width(),
                        height_px: out.height(),
                        png: encoded.into(),
                        fx: None,
                    },
                })?;
                json!({})
            }
            "vg_bitmap_trace" => {
                // Bitmap.Trace(...).Finish (#4537): the bitmap traced with
                // the preset the macro names and the values it set, the
                // curves grouped over the bitmap as Trace Bitmap places
                // them.
                use crate::trace::{ColorMode, Preset, Remove};
                let id = ShapeId(id_arg(a, "id")?);
                let s = self.shape(id.raw())?;
                let ShapeKind::Bitmap {
                    rect,
                    width_px,
                    height_px,
                    png,
                    ..
                } = &s.kind
                else {
                    return Err("not a bitmap".into());
                };
                let (rect, w, h) = (*rect, *width_px, *height_px);
                let preset = match a.get("preset").and_then(|v| v.as_str()).unwrap_or("logo") {
                    "line_art" => Preset::LineArt,
                    "detailed_logo" => Preset::DetailedLogo,
                    "clipart" => Preset::Clipart,
                    "low_quality" => Preset::LowQualityImage,
                    "high_quality" => Preset::HighQualityImage,
                    "technical" => Preset::Technical,
                    "line_drawing" => Preset::LineDrawing,
                    _ => Preset::Logo,
                };
                let mut st = preset.settings();
                if let Some(v) = a.get("detail").and_then(|v| v.as_f64()) {
                    st.detail = v.clamp(0.0, 100.0);
                }
                if let Some(v) = a.get("smoothing").and_then(|v| v.as_f64()) {
                    st.smoothing = v.clamp(0.0, 100.0);
                }
                if let Some(v) = a.get("corner_smoothness").and_then(|v| v.as_f64()) {
                    st.corner_smoothness = v.clamp(0.0, 100.0);
                }
                if let Some(v) = a.get("colors").and_then(|v| v.as_u64()) {
                    st.colors = (v as u32).clamp(2, 256);
                }
                match a.get("mode").and_then(|v| v.as_str()) {
                    Some("bw") => st.mode = ColorMode::BlackWhite,
                    Some("gray") => st.mode = ColorMode::Grayscale,
                    Some("rgb") => st.mode = ColorMode::Rgb,
                    _ => {}
                }
                if let Some(v) = a.get("remove_background").and_then(|v| v.as_bool()) {
                    st.remove = if v { Remove::Background } else { Remove::None };
                }
                if let Some(v) = a.get("color_tolerance").and_then(|v| v.as_f64()) {
                    st.color_tolerance = v.clamp(0.0, 50.0);
                }
                if let Some(v) = a.get("merge_adjacent").and_then(|v| v.as_bool()) {
                    st.merge_adjacent = v;
                }
                if let Some(v) = a.get("remove_overlap").and_then(|v| v.as_bool()) {
                    st.remove_overlap = v;
                }
                if let Some(v) = a.get("group_by_color").and_then(|v| v.as_bool()) {
                    st.group_by_color = v;
                }
                let delete = a
                    .get("delete_original")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let img = crate::bitmap_fx::decode(png).ok_or("the bitmap cannot be read")?;
                let traced = crate::trace::trace(&img, &st);
                let stroke_px = crate::trace::last_stroke_width_px();
                let children = crate::ops2::traced_shapes(&st, traced, w, h, rect, stroke_px, &mut || {
                    self.new_id()
                });
                if children.is_empty() {
                    return Ok(Some(json!({"id": null})));
                }
                let layer = self.layer_of(id)?;
                let gid = self.new_id();
                let mut group = Shape::new(gid, ShapeKind::Group { children });
                group.transform = s.transform;
                group.name = Some(crate::i18n::tr("trace.result_name"));
                self.run(Command::AddShape {
                    layer,
                    shape: group,
                })?;
                if delete {
                    self.run(Command::DeleteShapes { shapes: vec![id] })?;
                    self.selection.retain(|x| *x != id);
                }
                json!({"id": gid.raw()})
            }
            "vg_to_bitmap" => {
                let list = ids(a, "ids");
                let shapes: Vec<Shape> = list
                    .iter()
                    .filter_map(|id| self.doc.shape_on_page(*id))
                    .collect();
                let Some(bounds) = shapes.iter().map(|s| s.bounds()).reduce(|x, y| x.union(y))
                else {
                    return Err("nothing to convert".into());
                };
                let dpi = num(a, "dpi", 300.0).clamp(36.0, 2400.0);
                let transparent = a
                    .get("transparent")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let anti_alias = a
                    .get("anti_alias")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let mut tmp = tracedraw_core::Document::new(
                    "tmp",
                    tracedraw_core::Size::new(bounds.width().max(0.1), bounds.height().max(0.1)),
                );
                tmp.symbols = self.doc.symbols.clone();
                let l = tmp.pages[0].layers[0].id;
                for s in &shapes {
                    let mut c = s.clone();
                    c.transform_by(Affine::translate((-bounds.x0, -bounds.y0)));
                    if let Ok(layer) = tmp.layer_mut(l) {
                        layer.shapes.push(c);
                    }
                }
                let page = tmp.pages[0].id;
                let zoom = dpi / 25.4;
                let w = (bounds.width() * zoom).ceil().max(1.0) as u32;
                let h = (bounds.height() * zoom).ceil().max(1.0) as u32;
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
                        anti_alias,
                        ..tracedraw_render::RenderOptions::default()
                    },
                )
                .ok_or("render failed")?;
                let mut img =
                    image::RgbaImage::from_raw(w, h, pm.data().to_vec()).ok_or("render failed")?;
                // Premultiplied pixels back to plain ones, on white unless
                // the bitmap keeps its transparency.
                for p in img.pixels_mut() {
                    let al = p.0[3] as f32 / 255.0;
                    for k in 0..3 {
                        let c = if al > 0.0 { p.0[k] as f32 / al } else { 0.0 };
                        p.0[k] = if transparent {
                            c.round().min(255.0) as u8
                        } else {
                            (c * al + 255.0 * (1.0 - al)).round().min(255.0) as u8
                        };
                    }
                    if !transparent {
                        p.0[3] = 255;
                    }
                }
                {
                    use crate::bitmap_modes::{ConvertMode, ConvertOptions};
                    let mode = match a.get("mode").and_then(|m| m.as_str()).unwrap_or("rgb") {
                        "bw" => Some(ConvertMode::BlackWhite),
                        "gray" => Some(ConvertMode::Grayscale),
                        "paletted" => Some(ConvertMode::Paletted),
                        _ => None,
                    };
                    if let Some(mode) = mode {
                        img = crate::bitmap_modes::convert_pixels(
                            &img,
                            &ConvertOptions {
                                mode,
                                dithered: a
                                    .get("dithered")
                                    .and_then(|v| v.as_bool())
                                    .unwrap_or(false),
                                ..Default::default()
                            },
                        );
                    }
                }
                let png = crate::bitmap_fx::encode(&img).ok_or("encode failed")?;
                let layer = self.layer_of(list[0])?;
                let id = self.new_id();
                let mut bitmap = Shape::new(
                    id,
                    ShapeKind::Bitmap {
                        rect: bounds,
                        width_px: w,
                        height_px: h,
                        png: png.into(),
                        fx: None,
                    },
                );
                bitmap.fill = Fill::None;
                bitmap.stroke = None;
                bitmap.overprint_fill = a
                    .get("overprint")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                self.run(Command::DeleteShapes {
                    shapes: list.clone(),
                })?;
                self.selection.retain(|s| !list.contains(s));
                self.run(Command::AddShape {
                    layer,
                    shape: bitmap,
                })?;
                json!({"id": id.raw()})
            }
            "vg_overflow" => {
                let s = self
                    .doc
                    .shape_on_page(ShapeId(id_arg(a, "id")?))
                    .ok_or("no shape")?;
                let over = crate::text_editing::layout_of_text_shape(&s, Affine::IDENTITY)
                    .map(|(l, _)| l.overflow)
                    .unwrap_or(false);
                json!({"overflow": over})
            }
            "vg_effects" => {
                let s = self.shape(id_arg(a, "id")?)?;
                let mut list: Vec<Value> = s
                    .effects
                    .iter()
                    .enumerate()
                    .map(|(i, e)| {
                        let kind = serde_json::to_value(e)
                            .ok()
                            .and_then(|v| v.get("effect").cloned())
                            .unwrap_or(Value::Null);
                        json!({"kind": kind, "index": i})
                    })
                    .collect();
                if let Some(sh) = &s.shadow {
                    list.push(
                        json!({"kind": "shadow", "color": sh.color, "opacity": sh.opacity,
                                     "blur": sh.blur, "dx": sh.offset.x, "dy": sh.offset.y}),
                    );
                }
                if let ShapeKind::Text {
                    on_path: Some(_), ..
                } = &s.kind
                {
                    list.push(json!({"kind": "textonpath"}));
                }
                json!({"effects": list})
            }
            "vg_add_contour" => {
                // Shape.CreateContour: a contour effect of `steps` rings
                // `offset` mm apart, outside, inside or to the centre,
                // stepping from the object's fill colour to `fill`.
                let id = ShapeId(id_arg(a, "id")?);
                let s = self.shape(id.raw())?;
                let direction = num(a, "direction", 2.0) as i64;
                let offset = num(a, "offset", 1.0).abs();
                if offset <= 0.0 {
                    return Err("the contour offset must be more than 0".into());
                }
                let fill_to = a
                    .get("fill")
                    .cloned()
                    .and_then(|v| serde_json::from_value(v).ok())
                    .or(match s.fill {
                        Fill::Solid(c) => Some(c),
                        _ => None,
                    })
                    .unwrap_or(Color::WHITE);
                let mut effects = s.effects.clone();
                effects.push(tracedraw_core::live::Effect::Contour {
                    steps: (num(a, "steps", 1.0).max(1.0) as u32).min(999),
                    offset,
                    outside: direction == 2,
                    to_center: direction == 0,
                    both: false,
                    fill_to,
                    outline_to: None,
                    fill_end_to: None,
                    color_blend: 0,
                    corners: Some(tracedraw_core::shaping::Join::Miter),
                    accel_objects: 0.0,
                    accel_colors: 0.0,
                });
                let index = effects.len() - 1;
                self.run(Command::SetEffects { shape: id, effects })?;
                json!({"index": index})
            }
            "vg_outline_to_object" => {
                // Outline.ConvertToObject: a filled curve of the outline's
                // shape and colour, right above the object; the object
                // loses its outline.
                let id = ShapeId(id_arg(a, "id")?);
                let layer = self.layer_of(id)?;
                let s = self.doc.shape_on_page(id).ok_or("no shape")?;
                let Some(st) = s.stroke.clone() else {
                    return Err("the object has no outline".into());
                };
                let path =
                    crate::tools2::outline_object_path(&s).ok_or("the outline draws nothing")?;
                let oid = self.new_id();
                let mut o = Shape::new(oid, ShapeKind::Path { path, closed: true });
                o.fill = Fill::Solid(st.color);
                o.stroke = None;
                o.overprint_fill = s.overprint_outline;
                self.run(Command::AddShape { layer, shape: o })?;
                self.run(Command::OrderRelative {
                    shapes: vec![oid],
                    reference: id,
                    in_front: true,
                })?;
                self.run(Command::SetStroke {
                    shapes: vec![id],
                    stroke: None,
                })?;
                json!({"id": oid.raw()})
            }
            "vg_copy_to_layer" => {
                // ShapeRange.CopyToLayer: copies on the given layer, where
                // the objects are on their page.
                let layer = LayerId(
                    a.get("layer")
                        .and_then(|v| v.as_u64())
                        .ok_or("missing layer")?,
                );
                if self.doc.layer(layer).is_err() {
                    return Err("no such layer".into());
                }
                let mut out = Vec::new();
                for id in ids(a, "ids") {
                    let Some(s) = self.doc.shape_on_page(id) else {
                        continue;
                    };
                    let copy = self.fresh_ids(s);
                    out.push(copy.id.raw());
                    self.run(Command::AddShape { layer, shape: copy })?;
                }
                json!({"ids": out})
            }
            "vg_separate" => {
                // The object and its effects become plain objects, as
                // Flatten Effects makes them; a drop shadow becomes a
                // curve of its colour and opacity under the object (its
                // blur is not kept).
                let id = ShapeId(id_arg(a, "id")?);
                let mut s = self.shape(id.raw())?;
                let layer = self.layer_of(id)?;
                let mut fresh = Vec::new();
                if let Some(sh) = s.shadow {
                    let on_page = self.doc.shape_on_page(id).ok_or("no shape")?;
                    let path = Affine::translate(sh.offset) * on_page.page_path();
                    let sid = self.new_id();
                    let mut shadow = Shape::new(sid, ShapeKind::Path { path, closed: true });
                    shadow.fill = Fill::Solid(sh.color);
                    shadow.stroke = None;
                    shadow.opacity = sh.opacity.clamp(0.0, 1.0);
                    self.run(Command::SetShadow {
                        shapes: vec![id],
                        shadow: None,
                    })?;
                    self.run(Command::AddShape {
                        layer,
                        shape: shadow,
                    })?;
                    self.run(Command::OrderRelative {
                        shapes: vec![sid],
                        reference: id,
                        in_front: false,
                    })?;
                    fresh.push(sid.raw());
                    s.shadow = None;
                    if s.effects.is_empty() {
                        fresh.push(id.raw());
                        return Ok(Some(json!({"ids": fresh})));
                    }
                }
                let next = self.doc.ids().peek_next();
                let mut k = 0u64;
                let parts = tracedraw_core::live::break_apart(&s, || {
                    let id = ShapeId(next + k);
                    k += 1;
                    id
                });
                self.run(Command::DeleteShapes { shapes: vec![id] })?;
                for p in parts {
                    // The object itself keeps its id, as macros tell it
                    // from the pieces its effects leave by its StaticID.
                    let p = if p.id == id { p } else { self.fresh_ids(p) };
                    fresh.push(p.id.raw());
                    self.run(Command::AddShape { layer, shape: p })?;
                }
                json!({"ids": fresh})
            }
            _ => return Ok(None),
        }))
    }
}

/// The JavaScript object model.
/// One segment of a curve as macros see it (#5176): from node `start` to
/// node `end` (path element indices), in subpath `sub` (0-based).
#[derive(Debug, Clone, Copy)]
pub(super) struct Segment {
    pub sub: usize,
    pub start: usize,
    pub end: usize,
    pub seg: kurbo::PathSeg,
}

impl Segment {
    pub fn is_curve(&self) -> bool {
        !matches!(self.seg, kurbo::PathSeg::Line(_))
    }

    /// Start, first control point, second control point, end. A straight
    /// segment has its control points on its ends.
    pub fn points(&self) -> [kurbo::Point; 4] {
        match self.seg.to_cubic() {
            kurbo::CubicBez { p0, p1, p2, p3 } => [p0, p1, p2, p3],
        }
    }

    pub fn length(&self) -> f64 {
        use kurbo::ParamCurveArclen;
        self.seg.arclen(1e-6)
    }

    /// The point at `offset`: `kind` 0 is the curve's own parameter
    /// (0..1), 1 a share of the length (0..1), 2 a length from the start.
    pub fn point_at(&self, offset: f64, kind: u64) -> kurbo::Point {
        use kurbo::{ParamCurve, ParamCurveArclen};
        let offset = if offset.is_finite() { offset } else { 0.0 };
        let t = match kind {
            0 => offset.clamp(0.0, 1.0),
            _ => {
                let len = self.length();
                let want = if kind == 2 { offset } else { offset * len };
                let want = want.clamp(0.0, len);
                if want <= 0.0 {
                    0.0
                } else if want >= len {
                    1.0
                } else {
                    self.seg.inv_arclen(want, 1e-6)
                }
            }
        };
        self.seg.eval(t)
    }
}

/// The segments of a shape's curve in page coordinates, in the order of
/// its nodes; a closed subpath ends with the segment back to its first
/// node. Other objects read as the curve they draw.
pub(super) fn curve_segments(s: &Shape) -> Vec<Segment> {
    use kurbo::{PathEl, PathSeg};
    // Found on the curve as stored, as its nodes are, then placed.
    let owned;
    let path = match &s.kind {
        ShapeKind::Path { path, .. } => path,
        _ => {
            owned = s.local_path();
            &owned
        }
    };
    let t = s.transform;
    let els = path.elements();
    let mut out = Vec::new();
    let mut sub = 0usize;
    let mut started = false;
    let (mut start_pt, mut start_ix) = (kurbo::Point::ZERO, 0usize);
    let (mut last_pt, mut last_ix) = (kurbo::Point::ZERO, 0usize);
    for (i, el) in els.iter().enumerate() {
        // The element that draws back onto the first node: the subpath's
        // own closing (its end is the first node, not a node of its own).
        let closes_onto_start = || {
            matches!(els.get(i + 1), Some(PathEl::ClosePath))
        };
        let seg_to = |end: kurbo::Point| -> Option<(kurbo::Point, usize)> {
            if closes_onto_start() && end.distance(start_pt) < 1e-9 {
                Some((start_pt, start_ix))
            } else {
                None
            }
        };
        match *el {
            PathEl::MoveTo(p) => {
                if started {
                    sub += 1;
                }
                started = true;
                start_pt = p;
                start_ix = i;
                last_pt = p;
                last_ix = i;
            }
            PathEl::LineTo(p) | PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => {
                let seg = match *el {
                    PathEl::LineTo(p) => PathSeg::Line(kurbo::Line::new(last_pt, p)),
                    PathEl::QuadTo(c, p) => PathSeg::Quad(kurbo::QuadBez::new(last_pt, c, p)),
                    PathEl::CurveTo(c1, c2, p) => {
                        PathSeg::Cubic(kurbo::CubicBez::new(last_pt, c1, c2, p))
                    }
                    _ => continue,
                };
                let end = seg_to(p).map(|(_, ix)| ix).unwrap_or(i);
                out.push(Segment { sub, start: last_ix, end, seg: t * seg });
                last_pt = p;
                last_ix = end;
            }
            PathEl::ClosePath => {
                if last_pt.distance(start_pt) >= 1e-9 {
                    out.push(Segment {
                        sub,
                        start: last_ix,
                        end: start_ix,
                        seg: t * PathSeg::Line(kurbo::Line::new(last_pt, start_pt)),
                    });
                }
                last_pt = start_pt;
                last_ix = start_ix;
            }
        }
    }
    out
}

pub(super) const PRELUDE: &str = include_str!("vg_model.js");

/// The object model with the parameter names of its methods set as
/// `__params`, read from its source: the script engine does not keep the
/// source of class methods, and macros pass arguments by name
/// (`CreateArtisticText(..., Font:="Arial", Size:=10)`).
pub(super) fn prelude() -> &'static str {
    static FULL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FULL.get_or_init(|| format!("{PRELUDE}\n{}", param_names_js(PRELUDE)))
}

/// `Owner.prototype.Method.__params = [...]` (or `Owner.Method` for
/// static methods and object literals) for every method of `src` written
/// as `class Owner {` / `const Owner = {` with members indented two
/// spaces, or as `Owner.prototype.Method = function (...)`. Parameter
/// names are lower case, as named arguments are matched.
fn param_names_js(src: &str) -> String {
    fn names(list: &str) -> Vec<String> {
        list.split(',')
            .map(|p| p.split('=').next().unwrap_or("").trim())
            .filter(|p| !p.is_empty() && !p.starts_with("..."))
            .map(|p| p.to_ascii_lowercase())
            .collect()
    }
    fn ident(s: &str) -> Option<&str> {
        let end = s
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))
            .unwrap_or(s.len());
        let id = &s[..end];
        (!id.is_empty() && !id.starts_with(|c: char| c.is_ascii_digit())).then_some(id)
    }
    let mut out = String::new();
    let mut emit = |target: String, params: Vec<String>| {
        if params.is_empty() {
            return;
        }
        let list = params
            .iter()
            .map(|p| format!("{p:?}"))
            .collect::<Vec<_>>()
            .join(",");
        out.push_str(&format!(
            "try {{ if (typeof {target} === 'function' && !{target}.__params) {target}.__params = [{list}]; }} catch (e) {{}}\n"
        ));
    };
    // (owner, members belong to its prototype)
    let mut owner: Option<(String, bool)> = None;
    for line in src.lines() {
        if let Some(rest) = line.strip_prefix("class ") {
            owner = ident(rest).map(|n| (n.to_string(), true));
            continue;
        }
        if let Some(rest) = line.strip_prefix("const ") {
            if let Some(n) = ident(rest) {
                if rest[n.len()..].trim_start().starts_with("= {") {
                    owner = Some((n.to_string(), false));
                    continue;
                }
            }
        }
        if line.starts_with('}') {
            owner = None;
        }
        // Owner.prototype.Method = function (a, b) {
        if let Some(i) = line.find(".prototype.") {
            let head = &line[..i];
            if let Some(cls) = ident(head.trim_start()) {
                let rest = &line[i + ".prototype.".len()..];
                if let Some(m) = ident(rest) {
                    let tail = rest[m.len()..].trim_start();
                    if let Some(f) = tail.strip_prefix("= function") {
                        if let (Some(a), Some(b)) = (f.find('('), f.find(')')) {
                            if a < b && head.trim_start() == cls {
                                emit(format!("{cls}.prototype.{m}"), names(&f[a + 1..b]));
                            }
                        }
                    }
                }
            }
            continue;
        }
        let Some((cls, proto)) = &owner else {
            continue;
        };
        let Some(member) = line.strip_prefix("  ") else {
            continue;
        };
        if member.starts_with(' ') {
            continue;
        }
        let (member, is_static) = match member.strip_prefix("static ") {
            Some(m) => (m, true),
            None => (member, false),
        };
        if member.starts_with("get ") || member.starts_with("set ") {
            continue;
        }
        let Some(m) = ident(member) else {
            continue;
        };
        if m == "constructor" {
            continue;
        }
        let tail = &member[m.len()..];
        let Some(args) = tail.strip_prefix('(') else {
            continue;
        };
        let Some(close) = args.find(')') else {
            continue;
        };
        if !args[close + 1..].trim_start().starts_with('{') {
            continue;
        }
        let target = if *proto && !is_static {
            format!("{cls}.prototype.{m}")
        } else {
            format!("{cls}.{m}")
        };
        emit(target, names(&args[..close]));
    }
    out
}

#[cfg(test)]
#[path = "vg_tests.rs"]
mod tests;
