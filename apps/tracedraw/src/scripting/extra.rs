//! Script host methods for dimensions (#2348) and symbols (#2343):
//! `create_dimension`, `dimension_info`, `symbols`, `create_symbol`,
//! `place_symbol`, `shape_children` and `symbolize_groups`. See
//! docs/behavior/scripting.md, "Dimensions" and "Symbols".

use super::{id_arg, num, HostInner};
use crate::dimensions::{Dimension, Measure};
use serde_json::{json, Value};
use tracedraw_core::{
    document::{Shape, ShapeKind},
    geometry::{Affine, Point, Rect},
    Command, Fill, LayerId, ShapeId, Symbol,
};

/// What makes two groups copies of each other for `symbolize_groups`:
/// each object that is not text, in order, by its kind, its box from
/// the corner of their common box (to a tenth of a millimetre) and its
/// fill. A copy only moved (by itself or its objects) matches; a
/// recoloured or reshaped one does not.
fn fingerprint(objects: &[&Shape]) -> Option<(String, Point)> {
    let boxes: Vec<Rect> = objects.iter().map(|s| s.bounds()).collect();
    let all = boxes.iter().copied().reduce(|a, b| a.union(b))?;
    if !all.is_finite() {
        return None;
    }
    let origin = Point::new(all.x0, all.y0);
    let tenth = |v: f64| (v * 10.0).round() as i64;
    let mut out = String::new();
    for (s, b) in objects.iter().zip(&boxes) {
        let fill = serde_json::to_string(&s.fill).unwrap_or_default();
        out.push_str(&format!(
            "{}|{}|{}|{}|{}|{fill};",
            crate::ui::dockers::kind_id(&s.kind),
            tenth(b.x0 - origin.x),
            tenth(b.y0 - origin.y),
            tenth(b.width()),
            tenth(b.height()),
        ));
    }
    Some((out, origin))
}

fn is_text(s: &Shape) -> bool {
    matches!(s.kind, ShapeKind::Text { .. })
}

/// A group's objects that are not text, and its text objects.
fn split_group(s: &Shape) -> Option<(Vec<&Shape>, Vec<&Shape>)> {
    let ShapeKind::Group { children } = &s.kind else {
        return None;
    };
    Some(children.iter().partition(|c| !is_text(c)))
}

/// The objects a symbol draws, for matching: a group's objects that are
/// not text, or the one object.
fn definition_objects(def: &Shape) -> Vec<&Shape> {
    match split_group(def) {
        Some((graphics, _)) => graphics,
        None => vec![def],
    }
}

/// How near an object a script's dimension point has to be to hold to
/// it, mm: the 3 decimals a recorded macro writes, and some.
const SCRIPT_ANCHOR_REACH: f64 = 0.01;

fn point(a: &Value, x: &str, y: &str) -> Point {
    Point::new(num(a, x, 0.0), num(a, y, 0.0))
}

impl HostInner {
    pub(super) fn extra_call(&mut self, method: &str, a: &Value) -> Result<Option<Value>, String> {
        Ok(Some(match method {
            // A live dimension: from (x1, y1) to (x2, y2), its line (or
            // an angle's arc) through (tx, ty), in the Dimension tool's
            // style and units. `kind`: "parallel" (as measured),
            // "horizontal", "vertical", "auto" (the larger of the two
            // spans, as the Horizontal or Vertical tool does) or
            // "angular" (at (cx, cy) from the first point to the second).
            "create_dimension" => {
                let layer = self.layer_for(a)?;
                let p1 = point(a, "x1", "y1");
                let p2 = point(a, "x2", "y2");
                let at = point(a, "tx", "ty");
                let kind = a.get("kind").and_then(|v| v.as_str()).unwrap_or("parallel");
                let flat = |horizontal: bool| {
                    if horizontal {
                        Point::new(p2.x, p1.y)
                    } else {
                        Point::new(p1.x, p2.y)
                    }
                };
                let measure = match kind {
                    "parallel" | "slanted" => Measure::Linear { a: p1, b: p2, at },
                    "horizontal" => Measure::Linear {
                        a: p1,
                        b: flat(true),
                        at,
                    },
                    "vertical" => Measure::Linear {
                        a: p1,
                        b: flat(false),
                        at,
                    },
                    "auto" => Measure::Linear {
                        a: p1,
                        b: flat((p2.x - p1.x).abs() >= (p2.y - p1.y).abs()),
                        at,
                    },
                    "angular" => Measure::Angular {
                        center: point(a, "cx", "cy"),
                        a: p1,
                        b: p2,
                        at,
                    },
                    other => return Err(format!("unknown dimension kind {other}")),
                };
                let mut d = Dimension::new(measure, self.dims.style.clone());
                // Held to the objects its points are on, as the tool's
                // dimensions are, so it follows them (#2348).
                d.anchors = crate::dimensions::anchors_on(
                    &self.doc.layers_for_page(self.page).unwrap_or_default(),
                    &d,
                    SCRIPT_ANCHOR_REACH,
                );
                let ids = [self.new_id(), self.new_id(), self.new_id()];
                let group = self.new_id();
                let g =
                    crate::dimensions::group_of(d, ids, group, &self.dims.font, self.dims.units);
                self.run(Command::AddShape { layer, shape: g })?;
                self.selection = vec![group];
                let info = self.dimension_info(group)?;
                json!({"id": group.raw(), "value": info["value"], "text": info["text"]})
            }
            "dimension_info" => self.dimension_info(ShapeId(id_arg(a, "id")?))?,
            // A dimension's style, as `set_dimension_style` names it; null
            // for an object that is not a dimension.
            "dimension_style" => {
                let s = self.shape(id_arg(a, "id")?)?;
                match Dimension::of(&s) {
                    Some(d) => serde_json::to_value(&d.style).map_err(|e| e.to_string())?,
                    None => Value::Null,
                }
            }
            // The style of the dimensions among `ids` (objects that are
            // not dimensions are left alone): the settings `style` names,
            // by the names a style is saved with (`text_size` in points,
            // `font`, `precision`...), as the Dimension bar sets them
            // (#4026). Answers how many dimensions changed.
            "set_dimension_style" => {
                let changes = a
                    .get("style")
                    .and_then(|v| v.as_object())
                    .ok_or("missing style")?
                    .clone();
                let ids: Vec<u64> = a
                    .get("ids")
                    .and_then(|v| v.as_array())
                    .map(|v| v.iter().filter_map(|x| x.as_u64()).collect())
                    .unwrap_or_default();
                // A setting the style does not have is an error even
                // where no dimension is given.
                crate::dimensions::style_with(&Default::default(), &changes)?;
                let mut count = 0;
                for raw in ids {
                    let s = self.shape(raw)?;
                    let Some(mut d) = Dimension::of(&s) else {
                        continue;
                    };
                    d.style = crate::dimensions::style_with(&d.style, &changes)?;
                    let parts = match &s.kind {
                        tracedraw_core::ShapeKind::Group { children } if children.len() == 3 => {
                            [children[0].id, children[1].id, children[2].id]
                        }
                        _ => [self.new_id(), self.new_id(), self.new_id()],
                    };
                    let cmds = crate::dimensions::redraw_with(
                        &self.doc,
                        &s,
                        &d,
                        parts,
                        &self.dims.font,
                        self.dims.units,
                    );
                    for c in cmds {
                        self.run(c)?;
                    }
                    count += 1;
                }
                json!({ "count": count })
            }
            "symbols" => {
                let list: Vec<Value> = self
                    .doc
                    .symbols
                    .iter()
                    .enumerate()
                    .map(|(i, s)| json!({"index": i, "name": s.name}))
                    .collect();
                json!({ "symbols": list })
            }
            // A symbol from the objects `ids` (else the selection), which
            // an instance of it replaces where they were.
            "create_symbol" => {
                let mut ids: Vec<ShapeId> = a
                    .get("ids")
                    .and_then(|v| v.as_array())
                    .map(|arr| arr.iter().filter_map(|v| v.as_u64()).map(ShapeId).collect())
                    .unwrap_or_default();
                if ids.is_empty() {
                    ids = self.selection.clone();
                }
                let shapes: Vec<Shape> = ids
                    .iter()
                    .map(|id| self.shape(id.raw()))
                    .collect::<Result<_, _>>()?;
                let Some(first) = ids.first() else {
                    return Err("create_symbol needs objects".into());
                };
                let layer = self.layer_of(*first)?;
                let b = shapes
                    .iter()
                    .map(|s| s.bounds())
                    .reduce(|x, y| x.union(y))
                    .unwrap_or_default();
                let mut def = if shapes.len() == 1 {
                    shapes[0].clone()
                } else {
                    let mut g = Shape::new(ShapeId(0), ShapeKind::Group { children: shapes });
                    g.fill = Fill::None;
                    g
                };
                def.transform_by(Affine::translate((-b.x0, -b.y0)));
                def.id = ShapeId(0);
                let index = self.doc.symbols.len();
                let name = self.symbol_name(a, index);
                self.run(Command::AddSymbol {
                    symbol: Symbol {
                        name: name.clone(),
                        shape: def,
                    },
                })?;
                self.run(Command::DeleteShapes { shapes: ids })?;
                let id = self.place(layer, index, Affine::translate((b.x0, b.y0)))?;
                self.selection = vec![id];
                json!({"index": index, "name": name, "id": id.raw()})
            }
            // An instance of symbol `index` with its corner at (x, y).
            "place_symbol" => {
                let layer = self.layer_for(a)?;
                let index = num(a, "index", 0.0).max(0.0) as usize;
                if index >= self.doc.symbols.len() {
                    return Err(format!("no symbol {index}"));
                }
                let t = Affine::translate((num(a, "x", 0.0), num(a, "y", 0.0)));
                let id = self.place(layer, index, t)?;
                self.selection = vec![id];
                json!({"id": id.raw()})
            }
            "shape_children" => {
                let s = self.shape(id_arg(a, "id")?)?;
                let children: Vec<Value> = match &s.kind {
                    ShapeKind::Group { children } => children
                        .iter()
                        .map(|c| {
                            let b = s.transform.transform_rect_bbox(c.bounds());
                            json!({
                                "id": c.id.raw(),
                                "name": c.name.clone().unwrap_or_default(),
                                "type": crate::ui::dockers::kind_id(&c.kind),
                                "is_text": is_text(c),
                                "bbox": [b.x0, b.y0, b.width(), b.height()],
                            })
                        })
                        .collect(),
                    // A clip frame's children are its contents (D#5190),
                    // with their boxes where they show on the page.
                    ShapeKind::ClipFrame { contents, .. } => contents
                        .iter()
                        .map(|c| {
                            let b = self
                                .doc
                                .shape_on_page(c.id)
                                .map(|p| p.bounds())
                                .unwrap_or_else(|| c.bounds());
                            json!({
                                "id": c.id.raw(),
                                "name": c.name.clone().unwrap_or_default(),
                                "type": crate::ui::dockers::kind_id(&c.kind),
                                "is_text": is_text(c),
                                "bbox": [b.x0, b.y0, b.width(), b.height()],
                            })
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                json!({ "children": children })
            }
            "frame_info" => self.frame_info(ShapeId(id_arg(a, "id")?))?,
            "place_inside_frame" => {
                let frame = ShapeId(id_arg(a, "frame")?);
                let ids: Vec<ShapeId> = a
                    .get("ids")
                    .and_then(|v| v.as_array())
                    .map(|l| l.iter().filter_map(|v| v.as_u64()).map(ShapeId).collect())
                    .unwrap_or_default();
                let centered = a.get("centered").and_then(|v| v.as_bool()).unwrap_or(false);
                self.place_inside_frame(&ids, frame, centered)?;
                json!({ "id": frame.raw() })
            }
            "extract_from_frame" => {
                let ids = self.extract_from_frame(ShapeId(id_arg(a, "id")?))?;
                json!({ "ids": ids.iter().map(|i| i.raw()).collect::<Vec<_>>() })
            }
            "fit_to_frame" => {
                let id = ShapeId(id_arg(a, "id")?);
                let mode = match a.get("mode").and_then(|v| v.as_str()).unwrap_or("proportional") {
                    "center" | "centre" => crate::ui::clip_bar::FitContents::Center,
                    "proportional" | "fit" => crate::ui::clip_bar::FitContents::FitProportionally,
                    "fill" | "cover" => crate::ui::clip_bar::FitContents::FillProportionally,
                    "stretch" => crate::ui::clip_bar::FitContents::Stretch,
                    other => {
                        return Err(format!(
                            "unknown fit mode {other}: use proportional, fill, stretch or center"
                        ))
                    }
                };
                self.fit_to_frame(id, mode)?;
                json!({})
            }
            "create_clip_frame" => {
                let layer = self.layer_for(a)?;
                let (x, y) = (num(a, "x", 0.0), num(a, "y", 0.0));
                let (w, h) = (num(a, "w", 0.0), num(a, "h", 0.0));
                if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
                    return Err("a clip frame needs a width and a height above 0".into());
                }
                let id = self.new_id();
                let mut shape = Shape::new(
                    id,
                    ShapeKind::Rect {
                        rect: Rect::new(x, y, x + w, y + h),
                        radius: 0.0,
                        corners: None,
                    },
                );
                shape.stroke = Some(tracedraw_core::Stroke::default());
                self.run(Command::AddShape { layer, shape })?;
                self.run(Command::PlaceInside {
                    contents: Vec::new(),
                    frame: id,
                })?;
                self.selection = vec![id];
                json!({ "id": id.raw() })
            }
            "symbolize_groups" => self.symbolize_groups(ShapeId(id_arg(a, "id")?), a)?,
            _ => return Ok(None),
        }))
    }

    /// The clip frame that holds `id` among its contents, if any.
    fn frame_of(&self, id: ShapeId) -> Option<ShapeId> {
        let parent = *self.doc.ancestors(id).last()?;
        match &self.doc.find_shape(parent)?.kind {
            ShapeKind::ClipFrame { contents, .. } if contents.iter().any(|c| c.id == id) => {
                Some(parent)
            }
            _ => None,
        }
    }

    /// The ids of a clip frame's contents; empty for another object.
    fn frame_contents(&self, id: ShapeId) -> Vec<ShapeId> {
        match self.doc.find_shape(id).map(|s| &s.kind) {
            Some(ShapeKind::ClipFrame { contents, .. }) => contents.iter().map(|c| c.id).collect(),
            _ => Vec::new(),
        }
    }

    /// What a script reads about clip frames (D#5190): whether the object
    /// is one, what it holds, and the frame it sits in.
    fn frame_info(&self, id: ShapeId) -> Result<Value, String> {
        let s = self.shape(id.raw())?;
        let is_frame = matches!(s.kind, ShapeKind::ClipFrame { .. });
        Ok(json!({
            "is_frame": is_frame,
            "contents": self.frame_contents(id).iter().map(|i| i.raw()).collect::<Vec<_>>(),
            "parent": self.frame_of(id).map(|p| p.raw()),
        }))
    }

    /// The objects go into `frame` (which becomes a clip frame, or takes
    /// more contents when it is one); with `centered` their middle is
    /// moved onto the frame's first. One undo step with the rest of the
    /// script.
    fn place_inside_frame(
        &mut self,
        ids: &[ShapeId],
        frame: ShapeId,
        centered: bool,
    ) -> Result<(), String> {
        self.shape(frame.raw())?;
        for id in ids {
            self.shape(id.raw())?;
            if *id == frame {
                return Err("an object cannot go inside itself".into());
            }
            if self.frame_of(*id).is_some() {
                return Err(format!(
                    "{} is inside a clip frame already: take it out with ExtractFromFrame first",
                    id.raw()
                ));
            }
            if self.doc.shape(*id).is_err() {
                return Err(format!(
                    "{} is inside a group: only objects on a layer go into a frame",
                    id.raw()
                ));
            }
        }
        if centered && !ids.is_empty() {
            let b = ids
                .iter()
                .filter_map(|i| self.doc.shape_on_page(*i).map(|s| s.bounds()))
                .reduce(|a, b| a.union(b));
            let f = self.doc.shape_on_page(frame).map(|s| s.bounds());
            if let (Some(b), Some(f)) = (b, f) {
                let (dx, dy) = (f.center().x - b.center().x, f.center().y - b.center().y);
                if dx.abs() > 1e-9 || dy.abs() > 1e-9 {
                    self.run(Command::TransformShapes {
                        shapes: ids.to_vec(),
                        transform: Affine::translate((dx, dy)),
                    })?;
                }
            }
        }
        self.run(Command::PlaceInside {
            contents: ids.to_vec(),
            frame,
        })?;
        self.drop_missing_selection();
        Ok(())
    }

    /// Out of a clip frame onto the page, where it shows: a clip frame
    /// gives up all its contents (and becomes the plain object it was
    /// made from); an object inside one comes out alone and the frame
    /// keeps the rest (empty, it stays a frame). Returns the objects
    /// that came out.
    fn extract_from_frame(&mut self, id: ShapeId) -> Result<Vec<ShapeId>, String> {
        let s = self.shape(id.raw())?;
        if matches!(s.kind, ShapeKind::ClipFrame { .. }) {
            let out = self.frame_contents(id);
            self.run(Command::ExtractContents { clip: id })?;
            return Ok(out);
        }
        let clip = self
            .frame_of(id)
            .ok_or_else(|| format!("{} is not inside a clip frame", id.raw()))?;
        let rest: Vec<ShapeId> = self
            .frame_contents(clip)
            .into_iter()
            .filter(|c| *c != id)
            .collect();
        self.run(Command::ExtractContents { clip })?;
        self.run(Command::PlaceInside {
            contents: rest,
            frame: clip,
        })?;
        Ok(vec![id])
    }

    /// Fit Contents from a script: a clip frame's contents, or one object
    /// inside a frame, moved and scaled to the frame's box as `mode` says.
    fn fit_to_frame(
        &mut self,
        id: ShapeId,
        mode: crate::ui::clip_bar::FitContents,
    ) -> Result<(), String> {
        let s = self.shape(id.raw())?;
        let (clip, shapes) = if matches!(s.kind, ShapeKind::ClipFrame { .. }) {
            (id, self.frame_contents(id))
        } else {
            let clip = self.frame_of(id).ok_or_else(|| {
                format!("{} is neither a clip frame nor inside one", id.raw())
            })?;
            (clip, vec![id])
        };
        let Some(frame) = self.doc.shape_on_page(clip).map(|c| c.bounds()) else {
            return Ok(());
        };
        let Some(inner) = shapes
            .iter()
            .filter_map(|i| self.doc.shape_on_page(*i).map(|s| s.bounds()))
            .reduce(|a, b| a.union(b))
        else {
            return Ok(());
        };
        let t = crate::ops2::fit_contents_transform(inner, frame, mode);
        if t != Affine::IDENTITY {
            self.run(Command::TransformShapes { shapes, transform: t })?;
        }
        Ok(())
    }

    fn dimension_info(&self, id: ShapeId) -> Result<Value, String> {
        let s = self.shape(id.raw())?;
        let d = Dimension::of(&s)
            .ok_or_else(|| format!("{} is not a dimension", id.raw()))?
            .transformed(s.transform);
        let pts: Vec<[f64; 2]> = (0..3u8)
            .filter_map(|i| d.point(i))
            .map(|p| [p.x, p.y])
            .collect();
        let kind = match d.measure {
            Measure::Linear { .. } => "linear",
            Measure::Angular { .. } => "angular",
        };
        Ok(json!({
            "kind": kind,
            "value": d.value(),
            "text": d.label(self.dims.units),
            "points": pts,
        }))
    }

    fn symbol_name(&self, a: &Value, index: usize) -> String {
        match a.get("name").and_then(|v| v.as_str()) {
            Some(n) if !n.trim().is_empty() => n.to_string(),
            _ => format!("Symbol {}", index + 1),
        }
    }

    /// Add an instance of symbol `index` placed by `t` to `layer`.
    fn place(&mut self, layer: LayerId, index: usize, t: Affine) -> Result<ShapeId, String> {
        let id = self.new_id();
        self.run(Command::AddShape {
            layer,
            shape: instance(id, index, t),
        })?;
        Ok(id)
    }

    /// Every top-level group whose objects that are not text copy those
    /// of the group `sample` (see [`fingerprint`]) becomes an instance of
    /// one symbol, made from the sample's objects or an existing symbol
    /// that draws the same. A group with text keeps its text beside the
    /// instance, in a group, so each label stays editable (#2343).
    fn symbolize_groups(&mut self, sample: ShapeId, a: &Value) -> Result<Value, String> {
        let s = self.shape(sample.raw())?;
        let (graphics, _) = split_group(&s).ok_or("symbolize_groups needs a group")?;
        let (key, origin) = fingerprint(&graphics).ok_or("the group has no objects to match")?;
        // An existing symbol that draws the same, else a new one.
        let found = self.doc.symbols.iter().position(|sym| {
            fingerprint(&definition_objects(&sym.shape)).is_some_and(|(k, _)| k == key)
        });
        let (index, name) = match found {
            Some(i) => (i, self.doc.symbols[i].name.clone()),
            None => {
                let index = self.doc.symbols.len();
                let name = self.symbol_name(a, index);
                let children: Vec<Shape> = graphics.iter().map(|c| (*c).clone()).collect();
                let mut def = Shape::new(ShapeId(0), ShapeKind::Group { children });
                def.fill = Fill::None;
                def.stroke = None;
                def.transform_by(Affine::translate((-origin.x, -origin.y)));
                self.run(Command::AddSymbol {
                    symbol: Symbol {
                        name: name.clone(),
                        shape: def,
                    },
                })?;
                (index, name)
            }
        };
        // The top-level groups of every page, with their layer.
        let groups: Vec<(LayerId, Shape)> = self
            .doc
            .pages
            .iter()
            .flat_map(|p| p.layers.iter())
            .flat_map(|l| l.shapes.iter().map(move |s| (l.id, s)))
            .filter(|(_, s)| matches!(s.kind, ShapeKind::Group { .. }))
            .map(|(l, s)| (l, s.clone()))
            .collect();
        let (mut replaced, mut with_text, mut skipped) = (0, 0, 0);
        let mut ids = Vec::new();
        for (layer, g) in groups {
            let Some((graphics, texts)) = split_group(&g) else {
                continue;
            };
            let Some((k, at)) = fingerprint(&graphics) else {
                skipped += 1;
                continue;
            };
            if k != key {
                skipped += 1;
                continue;
            }
            let texts: Vec<Shape> = texts.into_iter().cloned().collect();
            self.run(Command::DeleteShapes { shapes: vec![g.id] })?;
            let place = Affine::translate((at.x, at.y));
            let id = if texts.is_empty() {
                self.place(layer, index, g.transform * place)?
            } else {
                // The labels stay text, grouped with the instance.
                with_text += 1;
                let mut children = vec![instance(self.new_id(), index, place)];
                children.extend(texts);
                let mut grouped = Shape::new(self.new_id(), ShapeKind::Group { children });
                grouped.transform = g.transform;
                grouped.name = g.name.clone();
                grouped.fill = Fill::None;
                grouped.stroke = None;
                let id = grouped.id;
                self.run(Command::AddShape {
                    layer,
                    shape: grouped,
                })?;
                id
            };
            replaced += 1;
            ids.push(id.raw());
        }
        self.drop_missing_selection();
        Ok(json!({
            "replaced": replaced,
            "with_text": with_text,
            "skipped": skipped,
            "symbol_index": index,
            "symbol_name": name,
            "ids": ids,
        }))
    }
}

/// An instance of symbol `index` placed by `t`.
fn instance(id: ShapeId, index: usize, t: Affine) -> Shape {
    let mut inst = Shape::new(id, ShapeKind::SymbolInstance { index });
    inst.transform = t;
    inst.fill = Fill::None;
    inst.stroke = None;
    inst
}

#[cfg(test)]
#[path = "extra_tests.rs"]
mod tests;
