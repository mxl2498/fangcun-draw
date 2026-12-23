//! Text fitted to a path once it is there: the selected fitted text, its
//! settings edited from the property bar, and dragging it along the path
//! and away from it with the Pick tool (see docs/behavior/text.md).

use crate::app::App;
use tracedraw_core::geometry::{ParamCurve as _, Shape as _};
use tracedraw_core::{
    document::{ShapeKind, TextAlign, TextOnPath},
    geometry::{Affine, BezPath, Point},
    Command, ShapeId,
};

/// The one selected text fitted to a path.
#[derive(Debug, Clone)]
pub struct FittedText {
    pub id: ShapeId,
    pub on_path: TextOnPath,
    pub align: TextAlign,
    /// From the text's path space to the page.
    pub to_page: Affine,
}

/// `text` fitted to `curve` (see `App::fit_text_to_path`), and the
/// text's transform with it: on a closed curve centred on the point
/// nearest `at`, else on its highest point; with `at`, as far from the
/// curve as `at` is, on its side. A text squeezed or
/// stretched on one axis (a side handle of the Pick tool) keeps the
/// letters' shape on the path: the squeeze goes into the characters'
/// width and the transform keeps only the even scale, the turn and the
/// place, so the letters standing on the sides of a circle are not
/// squeezed across (#3485).
pub fn fit(
    text: &tracedraw_core::Shape,
    curve: &tracedraw_core::Shape,
    at: Option<Point>,
) -> Option<(ShapeKind, Affine)> {
    let ShapeKind::Text {
        mut spans,
        mut origin,
        align,
        para,
        ..
    } = text.kind.clone()
    else {
        return None;
    };
    let mut transform = text.transform;
    if let Some(k) = squeeze(transform) {
        transform *= Affine::scale_non_uniform(1.0 / k, 1.0);
        origin = Point::new(origin.x * k, origin.y);
        for sp in &mut spans {
            let w = if sp.width_pct.is_finite() { sp.width_pct } else { 100.0 };
            sp.width_pct = (w * k).clamp(1.0, 10000.0);
        }
    }
    // The path turned and started as text sits on it (in page space,
    // where outside and top are seen), then in the text's local space.
    let (page_path, closed) = tracedraw_core::text_path::path_for_text_at(&curve.page_path(), at);
    let to_local = Affine::translate(-origin.to_vec2()) * transform.inverse();
    let path = to_local * page_path;
    let (align, offset) = crate::ops2::placement_on(&path, closed, align);
    let mut on_path = TextOnPath {
        path,
        offset,
        distance: 0.0,
        mirror: false,
        ..Default::default()
    };
    if let Some((_, d)) = at.and_then(|p| on_path.guide().nearest(to_local * p)) {
        if d.is_finite() {
            on_path.set_distance(d);
        }
    }
    Some((
        ShapeKind::Text {
            spans,
            origin,
            frame: None,
            align,
            para,
            on_path: Some(on_path),
        },
        transform,
    ))
}

/// How much wider than tall a text's transform draws it (its x axis's
/// length over its y axis's), when the two differ and stand square to
/// each other; `None` for an even scale or a slant.
fn squeeze(t: Affine) -> Option<f64> {
    let [a, b, c, d, _, _] = t.as_coeffs();
    let (sx, sy) = (a.hypot(b), c.hypot(d));
    if !(sx.is_finite() && sy.is_finite()) || sx < 1e-9 || sy < 1e-9 {
        return None;
    }
    let square = ((a * c + b * d) / (sx * sy)).abs() < 1e-6;
    let k = sx / sy;
    (square && (k - 1.0).abs() > 1e-6).then_some(k)
}

/// What Fit Text to Path shows while the pointer is near a path: the
/// letters and the line they would stand on, the point of the path
/// nearest the pointer, where the text begins (point and direction) and
/// its distance from the path, in page space.
#[derive(Debug, Clone)]
pub struct PathPreview {
    pub letters: BezPath,
    pub line: BezPath,
    pub nearest: Point,
    pub start: (Point, tracedraw_core::geometry::Vec2),
    pub distance: f64,
}

/// How far from an object's outline, in screen pixels, the pointer still
/// picks it for Fit Text to Path.
const PATH_REACH: f64 = 150.0;

impl App {
    /// The path Fit Text to Path would take at `p`: the object under the
    /// pointer, else the one whose outline is nearest within reach.
    /// Texts, pictures and groups are not paths.
    pub fn text_path_target(&self, p: Point) -> Option<ShapeId> {
        let doc = self.doc();
        let usable = |s: &tracedraw_core::Shape| {
            !matches!(
                s.kind,
                ShapeKind::Text { .. } | ShapeKind::Bitmap { .. } | ShapeKind::Group { .. }
            ) && !self.selection.contains(&s.id)
        };
        if let Some(id) = self.hit_test(p) {
            if doc.shape(id).ok().is_some_and(|(_, s)| usable(s)) {
                return Some(id);
            }
        }
        let reach = PATH_REACH / f64::from(self.view.zoom).max(1e-6);
        let mut best: Option<(f64, ShapeId)> = None;
        for s in self
            .page_layers()
            .into_iter()
            .filter(|l| l.visible && !l.locked)
            .flat_map(|l| l.shapes.iter())
            .filter(|s| s.visible && !s.locked && usable(s))
        {
            // Only objects whose box comes within reach are measured.
            if !s.bounds().inflate(reach, reach).contains(p) {
                continue;
            }
            let path = s.page_path();
            let d = path
                .segments()
                .map(|seg| {
                    tracedraw_core::geometry::ParamCurveNearest::nearest(&seg, p, 1e-3).distance_sq
                })
                .fold(f64::INFINITY, f64::min)
                .sqrt();
            if d <= reach && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, s.id));
            }
        }
        best.map(|(_, id)| id)
    }

    /// The preview of the selected text fitted to the path near `p`, while
    /// Fit Text to Path waits for its path; none with no text selected.
    pub fn text_path_preview(&self, p: Point) -> Option<PathPreview> {
        let doc = self.doc();
        let text = self.selection.iter().find_map(|id| {
            doc.shape(*id)
                .ok()
                .map(|(_, s)| s)
                .filter(|s| matches!(s.kind, ShapeKind::Text { .. }))
        })?;
        let target = self.text_path_target(p)?;
        let (_, curve) = doc.shape(target).ok()?;
        let (kind, transform) = fit(text, curve, Some(p))?;
        let ShapeKind::Text {
            spans,
            origin,
            align,
            para,
            on_path: Some(on_path),
            ..
        } = &kind
        else {
            return None;
        };
        let to_page = transform * Affine::translate(origin.to_vec2());
        let req = tracedraw_core::document::text_outline::TextRequest {
            spans,
            frame: None,
            align: *align,
            para,
            on_path: Some(on_path),
        };
        let letters = tracedraw_core::document::text_outline::outline(&req).unwrap_or_default();
        // The text's length as set straight: where along the line it begins.
        let straight = tracedraw_core::document::text_outline::TextRequest {
            on_path: None,
            ..req
        };
        let width = tracedraw_core::document::text_outline::outline(&straight)
            .map(|o| o.bounding_box().width())
            .unwrap_or(0.0);
        let base = on_path.baseline();
        let total = base.length();
        let steps = ((total / 1.0).ceil() as usize).clamp(2, 4000);
        let mut line = BezPath::new();
        for i in 0..=steps {
            if let Some((q, _)) = base.at(total * i as f64 / steps as f64) {
                if i == 0 {
                    line.move_to(q);
                } else {
                    line.line_to(q);
                }
            }
        }
        let begin = on_path.offset
            + match align {
                TextAlign::Center => (total - width) / 2.0,
                TextAlign::Right => total - width,
                _ => 0.0,
            };
        // The mark goes at the end of the run where the first letter is.
        let first_letter = tracedraw_core::document::text_outline::glyphs(&req)
            .and_then(|g| g.glyphs.into_iter().find(|g| !g.path.elements().is_empty()))
            .map(|g| g.path.bounding_box().center());
        let (a, b) = (base.at(begin)?, base.at(begin + width)?);
        let (sp, dir) = match first_letter {
            Some(c) if (c - b.0).hypot() < (c - a.0).hypot() => (b.0, -b.1),
            _ => a,
        };
        let guide = on_path.guide();
        let to_local = to_page.inverse();
        let (s_near, _) = guide.nearest(to_local * p)?;
        let (near, _) = guide.at(s_near)?;
        let dir_page = to_page * (sp + dir) - to_page * sp;
        let len = dir_page.hypot().max(1e-9);
        Some(PathPreview {
            letters: to_page * letters,
            line: to_page * line,
            nearest: to_page * near,
            start: (to_page * sp, dir_page / len),
            distance: on_path.distance,
        })
    }

    /// The selection is a single text fitted to a path.
    pub fn fitted_text(&self) -> Option<FittedText> {
        let [id] = self.selection.as_slice() else {
            return None;
        };
        // A text in a group too, reached with Ctrl+click (#4826).
        let s = self.doc().find_shape(*id)?;
        match &s.kind {
            ShapeKind::Text {
                on_path: Some(tp),
                origin,
                align,
                ..
            } => Some(FittedText {
                id: *id,
                on_path: tp.clone(),
                align: *align,
                to_page: s.transform * Affine::translate(origin.to_vec2()),
            }),
            _ => None,
        }
    }

    /// Change the selected fitted text's settings: one undo step, nothing
    /// done when `f` leaves them as they were.
    pub fn edit_fitted_text(&mut self, f: impl FnOnce(&mut TextOnPath, &mut TextAlign)) {
        let Some(ft) = self.fitted_text() else {
            return;
        };
        let Some(s) = self.doc().find_shape(ft.id) else {
            return;
        };
        let ShapeKind::Text {
            spans,
            origin,
            frame,
            para,
            ..
        } = s.kind.clone()
        else {
            return;
        };
        let (mut tp, mut align) = (ft.on_path.clone(), ft.align);
        f(&mut tp, &mut align);
        if tp == ft.on_path && align == ft.align {
            return;
        }
        self.run(Command::SetShapeKind {
            shape: ft.id,
            kind: ShapeKind::Text {
                spans,
                origin,
                frame,
                align,
                para,
                on_path: Some(tp),
            },
        });
    }

    /// Set the selected fitted text's mirrors to `h` and `v`, keeping the
    /// letters where they are along the path: mirrored horizontally the
    /// text is measured from the path's other end, so its offset turns
    /// round and a start placement becomes an end one (and back). One
    /// undo step.
    pub fn mirror_fitted_text(&mut self, h: bool, v: bool) {
        self.edit_fitted_text(|t, align| set_fitted_mirrors(t, align, h, v));
    }

    /// A handle dragged across mirrors the selection (with Ctrl, or
    /// Ctrl+Shift about the middle): a text fitted to a path flips its
    /// letters, as a mirrored object does, and stays on its path (#4588).
    /// On a path object left where it is, the text mirrors along that
    /// path: left to right it reads backwards, top to bottom its letters
    /// go to the path's other side, upside down; mirrored again it comes
    /// back where it was. A path mirrored with it (the object it lies on
    /// selected too, or the text's own curve) takes the text along, its
    /// letters flipped to the path's other side, which on the mirrored
    /// path is the mirror image of the text either way. The rest of the
    /// selection mirrors as usual, one step. False, doing nothing, without
    /// such texts.
    pub(crate) fn mirror_with_fitted_letters(&mut self, m: Affine, horizontal: bool) -> bool {
        // Whether the text's path mirrors with it: the path object it
        // follows is selected too, the curve is its own (Curve Text), or a
        // selected object lies where its path does (fitted to an object
        // without following it).
        let doc = self.doc();
        let texts: Vec<(ShapeId, bool)> = self
            .selection
            .iter()
            .filter_map(|id| {
                let s = doc.find_shape(*id)?;
                let ShapeKind::Text {
                    on_path: Some(tp),
                    origin,
                    ..
                } = &s.kind
                else {
                    return None;
                };
                let moved = match tp.source {
                    Some(src) => self.selection.contains(&src.shape),
                    None if tp.preset.is_some() => true,
                    None => {
                        let to_page = s.transform * Affine::translate(origin.to_vec2());
                        let b = (to_page * tp.path.clone()).bounding_box();
                        self.selection.iter().filter(|o| *o != id).any(|o| {
                            doc.find_shape(*o).is_some_and(|o| {
                                let c = o.bounds();
                                (c.x0 - b.x0).abs() < 0.5
                                    && (c.y0 - b.y0).abs() < 0.5
                                    && (c.x1 - b.x1).abs() < 0.5
                                    && (c.y1 - b.y1).abs() < 0.5
                            })
                        })
                    }
                };
                Some((*id, moved))
            })
            .collect();
        if texts.is_empty() {
            return false;
        }
        let all = self.selection.clone();
        let mark = self.engine.begin_group();
        let rest: Vec<ShapeId> = all
            .iter()
            .copied()
            .filter(|id| !texts.iter().any(|(t, _)| t == id))
            .collect();
        if !rest.is_empty() {
            // A path object the text follows takes it along as it moves.
            self.selection = rest;
            self.transform_selection(m);
        }
        let mut cmds = Vec::new();
        for (id, path_moved) in texts {
            let Some(s) = self.doc().find_shape(id) else {
                continue;
            };
            let ShapeKind::Text {
                spans,
                origin,
                frame,
                align,
                para,
                on_path: Some(mut tp),
            } = s.kind.clone()
            else {
                continue;
            };
            let to_page = s.transform * Affine::translate(origin.to_vec2());
            if to_page.determinant().abs() < 1e-12 {
                continue;
            }
            let mut align = align;
            let (h, v) = tp.mirrors();
            if path_moved && tp.source.is_none() {
                tp.path = to_page.inverse() * m * to_page * tp.path.clone();
            }
            if path_moved || !horizontal {
                set_fitted_mirrors(&mut tp, &mut align, h, !v);
            } else {
                set_fitted_mirrors(&mut tp, &mut align, !h, v);
            }
            cmds.push(Command::SetShapeKind {
                shape: id,
                kind: ShapeKind::Text {
                    spans,
                    origin,
                    frame,
                    align,
                    para,
                    on_path: Some(tp),
                },
            });
        }
        if let Err(e) = self.engine.run_batch("Mirror", &cmds) {
            self.status = e.to_string();
        }
        self.engine.end_group(mark, "Mirror");
        self.selection = all;
        true
    }

    /// The commands that mirror, by the page transform `m` (a reflection,
    /// left to right when `horizontal`), the selected texts fitted to a
    /// path (not ones inside groups), each text's path mirrored instead
    /// of its letters, so they still read (#3255): mirrored top to bottom
    /// a text on the outside of a circle's top comes to the inside of its
    /// bottom, reading left to right; mirrored left to right it keeps its
    /// side and moves to the mirrored place along the path (its path
    /// followed the other way, measured from the other end). The ids of
    /// the texts so mirrored come with them.
    pub(crate) fn mirror_fitted_texts(
        &self,
        m: Affine,
        horizontal: bool,
    ) -> (Vec<Command>, Vec<ShapeId>) {
        let mut cmds = Vec::new();
        let mut ids = Vec::new();
        for id in &self.selection {
            let Some(s) = self.doc().find_shape(*id) else {
                continue;
            };
            let ShapeKind::Text {
                spans,
                origin,
                frame,
                align,
                para,
                on_path: Some(tp),
            } = s.kind.clone()
            else {
                continue;
            };
            let to_page = s.transform * Affine::translate(origin.to_vec2());
            if to_page.determinant().abs() < 1e-12 {
                continue;
            }
            // A text following an object left out of the selection stays
            // on that object: its path mirrors about its own middle, so a
            // circle stays the same circle and the text goes to the other
            // side of it, where about the text's own middle the path
            // left the circle it follows (#5595).
            let m = if self.follows_unselected_object(*id, &tp, to_page) {
                let c = (to_page * tp.path.clone()).bounding_box().center();
                let flip = if horizontal {
                    Affine::scale_non_uniform(-1.0, 1.0)
                } else {
                    Affine::scale_non_uniform(1.0, -1.0)
                };
                Affine::translate(c.to_vec2()) * flip * Affine::translate(-c.to_vec2())
            } else {
                m
            };
            let local = to_page.inverse() * m * to_page;
            let mut tp = tp;
            tp.path = local * tp.path.clone();
            let mut align = align;
            if horizontal {
                tp.path = tp.path.reverse_subpaths();
                tp.offset = -tp.offset;
                align = match align {
                    TextAlign::Center => TextAlign::Center,
                    TextAlign::Right => TextAlign::Left,
                    _ => TextAlign::Right,
                };
            }
            ids.push(*id);
            cmds.push(Command::SetShapeKind {
                shape: *id,
                kind: ShapeKind::Text {
                    spans,
                    origin,
                    frame,
                    align,
                    para,
                    on_path: Some(tp),
                },
            });
        }
        (cmds, ids)
    }

    /// Whether the fitted text `id` (its guide `tp`, placed on the page by
    /// `to_page`) follows an object that is not selected: the object it
    /// was attached to, or, fitted to an object without following it, an
    /// object on the page lying where its path does (#5595).
    fn follows_unselected_object(&self, id: ShapeId, tp: &TextOnPath, to_page: Affine) -> bool {
        if let Some(src) = tp.source {
            return !self.selection.contains(&src.shape);
        }
        if tp.preset.is_some() {
            return false;
        }
        let b = (to_page * tp.path.clone()).bounding_box();
        let Ok(page) = self.doc().page(self.page) else {
            return false;
        };
        page.layers.iter().flat_map(|l| l.shapes.iter()).any(|o| {
            if o.id == id || self.selection.contains(&o.id) {
                return false;
            }
            let c = o.bounds();
            (c.x0 - b.x0).abs() < 0.5
                && (c.y0 - b.y0).abs() < 0.5
                && (c.x1 - b.x1).abs() < 0.5
                && (c.y1 - b.y1).abs() < 0.5
        })
    }

    /// Whether the selected fitted text follows a closed path.
    pub fn fitted_text_closed(&self) -> bool {
        self.fitted_text().is_some_and(|ft| {
            ft.on_path
                .path
                .elements()
                .iter()
                .any(|e| matches!(e, tracedraw_core::geometry::PathEl::ClosePath))
        })
    }

    /// On a closed path: centre the selected fitted text on the path's
    /// highest point (`bottom` false, both mirrors off: outside, upright)
    /// or on its lowest point (`bottom` true, both mirrors on: inside,
    /// reading left to right). One undo step; nothing on an open path.
    pub fn place_fitted_text_round(&mut self, bottom: bool) {
        let Some(ft) = self.fitted_text() else {
            return;
        };
        if !self.fitted_text_closed() || ft.to_page.determinant().abs() < 1e-12 {
            return;
        }
        let page = ft.to_page * ft.on_path.path.clone();
        let b = page.bounding_box();
        // The point nearest to one far above (or below) the middle is the
        // highest (or lowest) point of the path.
        let far = 10.0 * b.height().max(b.width()).max(1.0);
        let at = Point::new(b.center().x, if bottom { b.y0 - far } else { b.y1 + far });
        let (started, closed) = tracedraw_core::text_path::path_for_text_at(&page, Some(at));
        if !closed {
            return;
        }
        let local = ft.to_page.inverse() * started;
        self.edit_fitted_text(|t, align| {
            t.path = local;
            t.set_mirrors(bottom, bottom);
            // Half the baseline the letters stand on, which is longer or
            // shorter than the path when the text is set off it: half the
            // path put text with a distance off the middle (#193).
            t.offset = t.baseline().length() / 2.0;
            *align = TextAlign::Center;
        });
    }

    /// Which of the round placements the selected fitted text is in:
    /// `Some(false)` centred on the highest point (no mirrors),
    /// `Some(true)` on the lowest (both mirrors), else `None`.
    pub fn fitted_text_round_placement(&self) -> Option<bool> {
        let ft = self.fitted_text()?;
        if !self.fitted_text_closed() || ft.align != TextAlign::Center {
            return None;
        }
        let tp = &ft.on_path;
        let page = ft.to_page * tp.path.clone();
        let start = ft.to_page * tp.path.segments().next()?.start();
        let b = page.bounding_box();
        let length = tp.baseline().length();
        let half = (tp.offset.abs() - length / 2.0).abs() < 0.05;
        match tp.mirrors() {
            (false, false) if half && (start.y - b.y1).abs() < 0.05 => Some(false),
            (true, true) if half && (start.y - b.y0).abs() < 0.05 => Some(true),
            _ => None,
        }
    }

    /// The fitted text's settings with the pointer dragged from `start`
    /// to `current` (page): moved along the path by the way the pointer
    /// went along it, and away from it by the way it went across.
    pub fn along_path_settings(&self, start: Point, current: Point) -> Option<FittedText> {
        let mut ft = self.fitted_text()?;
        let to_local = ft.to_page.inverse();
        let guide = ft.on_path.guide();
        let (s0, d0) = guide.nearest(to_local * start)?;
        let (s1, d1) = guide.nearest(to_local * current)?;
        let mut ds = s1 - s0;
        // Round a closed path the short way.
        let total = guide.length();
        if guide.is_closed() && total > 0.0 {
            if ds > total / 2.0 {
                ds -= total;
            } else if ds < -total / 2.0 {
                ds += total;
            }
        }
        // Distance grows towards the letters' tops: the guide's left, or
        // its right when the letters are flipped.
        let mut across = if ft.on_path.flipped() {
            d0 - d1
        } else {
            d1 - d0
        };
        if self.settings.path_text_centre_snap {
            // Dragged round the path, a hand that drifts a little in or
            // out keeps the text on its line: it leaves the path only
            // when pulled more than 20 pixels across, and then from there
            // without a jump (#6696).
            let hold = 20.0 / f64::from(self.view.zoom.max(1e-3));
            across = across.signum() * (across.abs() - hold).max(0.0);
        }
        ft.on_path.offset += ds;
        if self.settings.path_text_centre_snap {
            // Held while the pointer stays within 20 pixels of the centre,
            // so the text locks there until pulled away; 8 pixels gave only
            // a slight tug (#6488).
            let tol = 20.0 / f64::from(self.view.zoom.max(1e-3));
            if let Some(shift) = self.centre_snap_shift(&ft, tol) {
                ft.on_path.offset += shift;
            }
        }
        let mut distance = ft.on_path.distance + across;
        // Tick snapping: away from the path in whole steps.
        let tick = self.settings.path_tick_mm;
        if self.settings.path_tick_snap && tick.is_finite() && tick > 1e-6 {
            distance = (distance / tick).round() * tick;
        }
        // Across the path the text keeps its place along it.
        ft.on_path.set_distance(distance);
        Some(ft)
    }

    /// Centre snapping of text dragged round a closed path (#5529): how
    /// far along the path the text has to move for its middle to sit on
    /// the path's top, bottom, left or right (on the page), when it is
    /// within `tol` mm of one of them.
    pub(crate) fn centre_snap_shift(&self, ft: &FittedText, tol: f64) -> Option<f64> {
        self.centre_snap(ft, tol).map(|(shift, _)| shift)
    }

    /// Where on the page a fitted text dragged along its path sits on one
    /// of the path's centres, with centre snapping on: the mark the drag
    /// shows there (#6488).
    pub fn along_path_centre_mark(&self, start: Point, current: Point) -> Option<Point> {
        if !self.settings.path_text_centre_snap {
            return None;
        }
        let ft = self.along_path_settings(start, current)?;
        let (_, at) = self.centre_snap(&ft, 0.05)?;
        let (q, _) = ft.on_path.baseline().at(at)?;
        Some(ft.to_page * q)
    }

    /// [`Self::centre_snap_shift`] and how far along the path the centre
    /// it snaps to lies.
    fn centre_snap(&self, ft: &FittedText, tol: f64) -> Option<(f64, f64)> {
        let s = self.doc().find_shape(ft.id)?;
        let ShapeKind::Text { spans, para, .. } = &s.kind else {
            return None;
        };
        let base = ft.on_path.baseline();
        if !base.is_closed() {
            return None;
        }
        let total = base.length();
        if total <= 1e-6 {
            return None;
        }
        let straight = tracedraw_core::document::text_outline::TextRequest {
            spans,
            frame: None,
            align: ft.align,
            para,
            on_path: None,
        };
        let width = tracedraw_core::document::text_outline::outline(&straight)
            .map(|o| o.bounding_box().width())
            .unwrap_or(0.0);
        let begin = ft.on_path.offset
            + match ft.align {
                TextAlign::Center => (total - width) / 2.0,
                TextAlign::Right => total - width,
                _ => 0.0,
            };
        let mid = begin + width / 2.0;
        // The path's four extremes on the page, by where along it they lie.
        let steps = ((total / 0.5).ceil() as usize).clamp(16, 4000);
        let mut ext = [(f64::INFINITY, 0.0), (f64::NEG_INFINITY, 0.0), (f64::INFINITY, 0.0), (f64::NEG_INFINITY, 0.0)];
        for i in 0..steps {
            let at = total * i as f64 / steps as f64;
            let Some((q, _)) = base.at(at) else { continue };
            let p = ft.to_page * q;
            if p.x < ext[0].0 {
                ext[0] = (p.x, at);
            }
            if p.x > ext[1].0 {
                ext[1] = (p.x, at);
            }
            if p.y < ext[2].0 {
                ext[2] = (p.y, at);
            }
            if p.y > ext[3].0 {
                ext[3] = (p.y, at);
            }
        }
        ext.iter()
            .map(|&(_, at)| {
                let d = (at - mid).rem_euclid(total);
                (if d > total / 2.0 { d - total } else { d }, at)
            })
            .filter(|(d, _)| d.abs() <= tol)
            .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
    }

    /// What a drag along the path shows: the letters' outline and the
    /// line they stand on, both in page space.
    pub fn along_path_preview(&self, start: Point, current: Point) -> Option<(BezPath, BezPath)> {
        let ft = self.along_path_settings(start, current)?;
        let s = self.doc().find_shape(ft.id)?;
        let ShapeKind::Text { spans, para, .. } = &s.kind else {
            return None;
        };
        let req = tracedraw_core::document::text_outline::TextRequest {
            spans,
            frame: None,
            align: ft.align,
            para,
            on_path: Some(&ft.on_path),
        };
        let letters = tracedraw_core::document::text_outline::outline(&req).unwrap_or_default();
        let base = ft.on_path.baseline();
        let total = base.length();
        let steps = ((total / 1.0).ceil() as usize).clamp(2, 4000);
        let mut line = BezPath::new();
        for i in 0..=steps {
            if let Some((p, _)) = base.at(total * i as f64 / steps as f64) {
                if i == 0 {
                    line.move_to(p);
                } else {
                    line.line_to(p);
                }
            }
        }
        Some((ft.to_page * letters, ft.to_page * line))
    }

    /// The end of a drag along the path: the new offset and distance, one
    /// undo step.
    pub fn finish_along_path(&mut self, start: Point, current: Point) {
        if (current - start).hypot() < 1e-9 {
            return;
        }
        let Some(ft) = self.along_path_settings(start, current) else {
            return;
        };
        self.edit_fitted_text(|tp, _| {
            tp.offset = ft.on_path.offset;
            tp.distance = ft.on_path.distance;
        });
    }
}

/// Set a fitted text's mirrors to `h` and `v`, keeping the letters where
/// they are along the path: mirrored horizontally the text is measured
/// from the path's other end, so its offset turns round and a start
/// placement becomes an end one (and back).
fn set_fitted_mirrors(t: &mut TextOnPath, align: &mut TextAlign, h: bool, v: bool) {
    // Flipped, the letters stand on the path's other side, whose line is
    // longer or shorter away from the path: the offset scales with it, as
    // when the distance changes (#193).
    let before = t.baseline().length();
    if t.mirrors().0 != h {
        t.offset = -t.offset;
        *align = match *align {
            TextAlign::Center => TextAlign::Center,
            TextAlign::Right => TextAlign::Left,
            _ => TextAlign::Right,
        };
    }
    t.set_mirrors(h, v);
    let after = t.baseline().length();
    if before > 1e-9 && after.is_finite() {
        t.offset *= after / before;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::document::{PathTextOrientation, PathTextVertical};
    use tracedraw_core::geometry::Rect;

    fn fitted_on_line(app: &mut App) -> ShapeId {
        let mut line = BezPath::new();
        line.move_to((10.0, 50.0));
        line.line_to((110.0, 50.0));
        let l = app
            .new_shape(ShapeKind::Path {
                path: line,
                closed: false,
            })
            .expect("line");
        app.start_text(Point::new(10.0, 120.0), None);
        app.text_insert("Path");
        app.finish_text();
        let t = app.selection[0];
        app.selection = vec![t, l];
        app.begin_fit_text_to_path();
        t
    }

    /// #2423: editing a text fitted to a path, the caret, the selection
    /// and clicks are where the letters stand on the path. The caret
    /// stayed where the text was before it was fitted (here 70 mm above
    /// the line), and moved along that straight line as letters were
    /// typed.
    #[test]
    fn the_caret_of_a_text_on_a_path_stands_on_the_path() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let t = fitted_on_line(&mut app);
        app.selection = vec![t];
        app.begin_text_edit(t);
        app.text_set_caret_at(2, false);
        let (top, bottom, _) = app.text_caret_geometry().expect("caret");
        for p in [top, bottom] {
            assert!((45.0..60.0).contains(&p.y), "{top:?} {bottom:?}");
            assert!((10.0..40.0).contains(&p.x), "{top:?} {bottom:?}");
        }
        // Typing moves it along the path.
        app.text_insert("XX");
        let (after, _, _) = app.text_caret_geometry().expect("caret");
        assert!(
            after.x > top.x + 1.0 && (45.0..60.0).contains(&after.y),
            "{after:?}"
        );
        // A click on the first letter puts the caret before or after it.
        let hit = app.text_hit_char(Point::new(11.0, 52.0));
        assert!(matches!(hit, Some(0 | 1)), "{hit:?}");
        // The selection lies on the path too.
        app.text_select_all();
        let (_, _, quads) = app.text_caret_geometry().expect("caret");
        assert!(!quads.is_empty());
        assert!(
            quads.iter().flatten().all(|p| (40.0..65.0).contains(&p.y)),
            "{quads:?}"
        );
    }

    /// #2714: round a circle the letters that go on past the path's
    /// start (the right half of a text centred on the top) could not be
    /// clicked or selected: a click there was taken a whole round back.
    /// A click on each letter now puts the caret beside that letter.
    #[test]
    fn every_letter_round_a_circle_can_be_clicked() {
        tracedraw_text::install();
        if tracedraw_text::fonts().families().is_empty() {
            return;
        }
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let e = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(40.0, 100.0, 140.0, 200.0),
                arc: None,
            })
            .expect("circle");
        app.start_text(Point::new(10.0, 20.0), None);
        let text = "ABCDEFGHIJKLMNOPQRSTUV";
        app.text_insert(text);
        app.finish_text();
        let t = app.selection[0];
        app.selection = vec![t, e];
        app.fit_text_to_path();
        app.selection = vec![t];
        app.begin_text_edit(t);
        let (layout, to_page) = app.text_layout_of(t).expect("layout");
        let line = layout.lines.first().expect("line").clone();
        assert_eq!(line.starts.len(), text.chars().count());
        let mut xs = Vec::new();
        for i in 0..line.starts.len() {
            let x = (line.starts[i] + line.ends[i]) / 2.0;
            let local = Point::new(x, line.baseline + line.ascent * 0.3);
            let page = to_page * layout.placed(local);
            xs.push(page.x);
            let hit = app.text_hit_char(page);
            assert!(
                hit == Some(i) || hit == Some(i + 1),
                "letter {i} at {page:?}: {hit:?}"
            );
        }
        // The letters run across both sides of the circle.
        let (lo, hi) = xs
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| {
                (a.min(*x), b.max(*x))
            });
        assert!(lo < 80.0 && hi > 100.0, "{lo} to {hi}");
    }

    /// #6717: the wavy underline of a misspelled word on a circle follows
    /// the circle, not a straight line from the word's start to its end.
    #[test]
    fn a_misspelled_word_round_a_circle_is_underlined_along_it() {
        tracedraw_text::install();
        if tracedraw_text::fonts().families().is_empty() {
            return;
        }
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        app.settings.spelling.underline_misspelled = true;
        app.settings.spelling.underline_every_text = true;
        let e = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(40.0, 100.0, 140.0, 200.0),
                arc: None,
            })
            .expect("circle");
        app.start_text(Point::new(10.0, 20.0), None);
        app.text_insert("qzxvbnqzxvbnqzxvbnqzxvbnqzxvbn");
        app.finish_text();
        let t = app.selection[0];
        app.selection = vec![t, e];
        app.fit_text_to_path();
        let marks = app.page_misspelled_marks();
        assert!(marks.len() > 4, "{marks:?}");
        // Every piece lies near the circle (centre 90,150, radius 50),
        // its middle as well as its ends.
        let centre = Point::new(90.0, 150.0);
        for (a, b, _) in marks.iter() {
            let mid = a.midpoint(*b);
            for q in [*a, *b, mid] {
                let r = (q - centre).hypot();
                assert!((r - 50.0).abs() < 4.0, "{q:?} {r}");
            }
        }
    }

    /// #2423: on a path going up the page the letters lie on their side,
    /// and so does the caret: across the path, not upright.
    #[test]
    fn the_caret_turns_with_the_path() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let mut line = BezPath::new();
        line.move_to((50.0, 10.0));
        line.line_to((50.0, 110.0));
        let l = app
            .new_shape(ShapeKind::Path {
                path: line,
                closed: false,
            })
            .expect("line");
        app.start_text(Point::new(100.0, 150.0), None);
        app.text_insert("Path");
        app.finish_text();
        let t = app.selection[0];
        app.selection = vec![t, l];
        app.begin_fit_text_to_path();
        app.selection = vec![t];
        app.begin_text_edit(t);
        app.text_set_caret_at(2, false);
        let (top, bottom, _) = app.text_caret_geometry().expect("caret");
        assert!((top.y - bottom.y).abs() < 0.5, "{top:?} {bottom:?}");
        assert!((top.x - bottom.x).abs() > 1.0, "{top:?} {bottom:?}");
        assert!(
            (35.0..60.0).contains(&top.x) && (10.0..40.0).contains(&top.y),
            "{top:?}"
        );
    }

    #[test]
    fn the_bar_settings_edit_the_text_with_undo_and_come_back_on_reselect() {
        let mut app = App::headless();
        let t = fitted_on_line(&mut app);
        assert!(app.fitted_text().is_some());
        app.edit_fitted_text(|tp, align| {
            tp.orientation = PathTextOrientation::Upright;
            tp.vertical = PathTextVertical::Center;
            tp.distance = 3.0;
            tp.offset = 7.0;
            tp.set_mirrors(true, false);
            *align = TextAlign::Right;
        });
        // Reselected: the values come back from the text.
        app.selection.clear();
        assert!(app.fitted_text().is_none());
        app.selection = vec![t];
        let ft = app.fitted_text().expect("fitted");
        assert_eq!(ft.on_path.orientation, PathTextOrientation::Upright);
        assert_eq!(ft.on_path.vertical, PathTextVertical::Center);
        assert_eq!((ft.on_path.distance, ft.on_path.offset), (3.0, 7.0));
        assert_eq!(ft.on_path.mirrors(), (true, false));
        assert_eq!(ft.align, TextAlign::Right);
        // One step back undoes all of it.
        app.undo();
        app.selection = vec![t];
        let ft = app.fitted_text().expect("fitted");
        assert_eq!(ft.on_path.orientation, PathTextOrientation::Rotate);
        assert_eq!(ft.on_path.distance, 0.0);
        // An edit that changes nothing adds no undo step.
        let before = app.engine.history_labels().0.len();
        app.edit_fitted_text(|_, _| {});
        assert_eq!(app.engine.history_labels().0.len(), before);
    }

    #[test]
    fn dragging_moves_the_text_along_and_away_from_the_path() {
        let mut app = App::headless();
        let t = fitted_on_line(&mut app);
        app.selection = vec![t];
        // 20 mm along the line and 4 mm above it.
        let ft = app
            .along_path_settings(Point::new(40.0, 50.0), Point::new(60.0, 54.0))
            .expect("settings");
        assert!((ft.on_path.offset - 20.0).abs() < 1e-6, "{:?}", ft.on_path);
        assert!((ft.on_path.distance - 4.0).abs() < 1e-6, "{:?}", ft.on_path);
        let (letters, line) = app
            .along_path_preview(Point::new(40.0, 50.0), Point::new(60.0, 54.0))
            .expect("preview");
        assert!(!line.elements().is_empty());
        let _ = letters;
        app.finish_along_path(Point::new(40.0, 50.0), Point::new(60.0, 54.0));
        let ft = app.fitted_text().expect("fitted");
        assert!((ft.on_path.offset - 20.0).abs() < 1e-6);
        assert!((ft.on_path.distance - 4.0).abs() < 1e-6);
        // Flipped letters grow away from the path on the other side.
        app.edit_fitted_text(|tp, _| tp.set_mirrors(false, true));
        let ft = app
            .along_path_settings(Point::new(40.0, 50.0), Point::new(40.0, 47.0))
            .expect("settings");
        assert!((ft.on_path.distance - 7.0).abs() < 1e-6, "{:?}", ft.on_path);
    }

    /// Tick snapping: a drag off the path moves the text in whole steps
    /// of the tick spacing; along the path it moves freely.
    #[test]
    fn tick_snapping_moves_the_text_off_the_path_in_steps() {
        let mut app = App::headless();
        let t = fitted_on_line(&mut app);
        app.selection = vec![t];
        app.settings.path_tick_snap = true;
        app.settings.path_tick_mm = 2.5;
        let ft = app
            .along_path_settings(Point::new(40.0, 50.0), Point::new(53.0, 54.0))
            .expect("settings");
        assert!((ft.on_path.distance - 5.0).abs() < 1e-6, "{:?}", ft.on_path);
        assert!((ft.on_path.offset - 13.0).abs() < 1e-6, "{:?}", ft.on_path);
        app.finish_along_path(Point::new(40.0, 50.0), Point::new(53.0, 51.0));
        let ft = app.fitted_text().expect("fitted");
        assert!(ft.on_path.distance.abs() < 1e-6, "{:?}", ft.on_path);
        // A spacing of nothing leaves the drag as it is.
        app.settings.path_tick_mm = 0.0;
        let ft = app
            .along_path_settings(Point::new(40.0, 50.0), Point::new(40.0, 51.3))
            .expect("settings");
        assert!((ft.on_path.distance - 1.3).abs() < 1e-6, "{:?}", ft.on_path);
        app.settings.path_tick_snap = false;
        app.settings.path_tick_mm = 2.5;
        let ft = app
            .along_path_settings(Point::new(40.0, 50.0), Point::new(40.0, 51.3))
            .expect("settings");
        assert!((ft.on_path.distance - 1.3).abs() < 1e-6, "{:?}", ft.on_path);
    }

    #[test]
    fn fit_text_to_path_with_nothing_selected_leaves_no_stray_text() {
        let mut app = App::headless();
        let e = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(40.0, 100.0, 140.0, 160.0),
                arc: None,
            })
            .expect("ellipse");
        let count = |app: &App| -> usize {
            app.doc().pages[0]
                .layers
                .iter()
                .map(|l| l.shapes.len())
                .sum()
        };
        // Picked, nothing typed, left: only the ellipse remains.
        app.selection.clear();
        app.begin_fit_text_to_path();
        app.fit_text_to_picked_path(e, None);
        assert_eq!(count(&app), 2);
        app.finish_text();
        assert_eq!(count(&app), 1);
        // Picked and typed: one text, on the path, no straight copy.
        app.selection.clear();
        app.begin_fit_text_to_path();
        app.fit_text_to_picked_path(e, None);
        app.text_insert("round");
        app.finish_text();
        assert_eq!(count(&app), 2);
        let texts: Vec<_> = app.doc().pages[0]
            .layers
            .iter()
            .flat_map(|l| &l.shapes)
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { on_path, .. } => Some(on_path.is_some()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec![true]);
        // Choosing the command again while typing an empty text drops it.
        app.start_text(Point::new(10.0, 10.0), None);
        app.begin_fit_text_to_path();
        assert_eq!(count(&app), 2);
    }

    /// #5529: with the option on, text dragged round a circle snaps
    /// when its middle reaches the circle's top, bottom, left or right.
    #[test]
    fn text_round_a_circle_snaps_to_its_centres() {
        tracedraw_text::install();
        if tracedraw_text::fonts().families().is_empty() {
            return;
        }
        let mut app = App::headless();
        let e = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(60.0, 110.0, 160.0, 210.0),
                arc: None,
            })
            .expect("circle");
        app.start_text(Point::new(10.0, 20.0), None);
        app.text_insert("CENTRE");
        app.finish_text();
        let t = app.selection[0];
        app.selection = vec![t, e];
        app.fit_text_to_path();
        app.selection = vec![t];
        let mut ft = app.fitted_text().expect("fitted");
        // Moved so its middle is on an extreme, then 1.5 mm past it.
        let d0 = app.centre_snap_shift(&ft, 1e9).expect("an extreme");
        ft.on_path.offset += d0;
        assert!(app.centre_snap_shift(&ft, 3.0).expect("on it").abs() < 0.6);
        ft.on_path.offset += 1.5;
        let back = app.centre_snap_shift(&ft, 3.0).expect("near it");
        assert!((back + 1.5).abs() < 0.6, "{back}");
        // A quarter of the way round is another extreme; between two
        // extremes nothing is near.
        ft.on_path.offset += 30.0;
        assert!(app.centre_snap_shift(&ft, 3.0).is_none());
    }

    /// #6488: dragged round a circle with centre snapping on, the text is
    /// held on a centre while the pointer stays within 20 pixels of it
    /// (8 gave only a slight tug), and a mark shows where it is held.
    #[test]
    fn text_dragged_round_a_circle_is_held_on_a_centre_with_a_mark() {
        tracedraw_text::install();
        if tracedraw_text::fonts().families().is_empty() {
            return;
        }
        let mut app = App::headless();
        app.view.zoom = 4.0;
        app.settings.path_text_centre_snap = true;
        let e = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(60.0, 110.0, 160.0, 210.0),
                arc: None,
            })
            .expect("circle");
        app.start_text(Point::new(10.0, 20.0), None);
        app.text_insert("CENTRE");
        app.finish_text();
        let t = app.selection[0];
        app.selection = vec![t, e];
        app.fit_text_to_path();
        app.selection = vec![t];
        let ft = app.fitted_text().expect("fitted");
        let d0 = app.centre_snap_shift(&ft, 1e9).expect("an extreme");
        // 4 mm (16 pixels) past a centre: held there.
        app.edit_fitted_text(|op, _| op.offset += d0 + 4.0);
        let p = Point::new(110.0, 110.0);
        let before = app.fitted_text().expect("fitted").on_path.offset;
        let held = app.along_path_settings(p, p).expect("drag").on_path.offset;
        assert!((held - (before - 4.0)).abs() < 0.6, "{held} from {before}");
        let mark = app.along_path_centre_mark(p, p).expect("a mark");
        let centre = Point::new(110.0, 160.0);
        let off = mark - centre;
        assert!(
            (off.x.abs() - 50.0).abs() < 0.5 && off.y.abs() < 0.5
                || (off.y.abs() - 50.0).abs() < 0.5 && off.x.abs() < 0.5,
            "on the circle's top, bottom or a side: {mark:?}"
        );
        // 8 mm (32 pixels) past it: free, and no mark.
        app.edit_fitted_text(|op, _| op.offset += 4.0);
        let before = app.fitted_text().expect("fitted").on_path.offset;
        let free = app.along_path_settings(p, p).expect("drag").on_path.offset;
        assert!((free - before).abs() < 1e-9);
        assert!(app.along_path_centre_mark(p, p).is_none());
    }

    /// #6696: with centre snapping on, text dragged round a circle by a
    /// hand that drifts a little in and out stays on the circle; a clear
    /// pull still moves it off, from there without a jump. With the
    /// option off the text follows the pointer across as before.
    #[test]
    fn text_dragged_round_a_circle_stays_on_it_when_the_hand_drifts() {
        tracedraw_text::install();
        if tracedraw_text::fonts().families().is_empty() {
            return;
        }
        let mut app = App::headless();
        app.view.zoom = 4.0;
        app.settings.path_text_centre_snap = true;
        let e = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(60.0, 110.0, 160.0, 210.0),
                arc: None,
            })
            .expect("circle");
        app.start_text(Point::new(10.0, 20.0), None);
        app.text_insert("CENTRE");
        app.finish_text();
        let t = app.selection[0];
        app.selection = vec![t, e];
        app.fit_text_to_path();
        app.selection = vec![t];
        let c = Point::new(110.0, 160.0);
        let on = |deg: f64, r: f64| {
            let a = deg.to_radians();
            Point::new(c.x + r * a.cos(), c.y + r * a.sin())
        };
        let start = on(90.0, 52.0);
        for i in 0..36 {
            // 2 mm (8 pixels) in or out of the press's line.
            let r = 52.0 + if i % 2 == 0 { 2.0 } else { -2.0 };
            let ft = app.along_path_settings(start, on(90.0 - 10.0 * i as f64, r)).unwrap();
            assert!(ft.on_path.distance.abs() < 1e-9, "{i}: {}", ft.on_path.distance);
        }
        // Pulled 10 mm (40 pixels) out: 5 mm off, past the 20 pixels held.
        let ft = app.along_path_settings(start, on(90.0, 62.0)).unwrap();
        assert!((ft.on_path.distance - 5.0).abs() < 0.05, "{}", ft.on_path.distance);
        // The option off: the text follows the pointer across.
        app.settings.path_text_centre_snap = false;
        let ft = app.along_path_settings(start, on(90.0, 54.0)).unwrap();
        assert!((ft.on_path.distance - 2.0).abs() < 0.05, "{}", ft.on_path.distance);
    }

    /// Text centred on the bottom of a circle stays centred there when it
    /// is moved off the path, in or out, from the bar or after the mirror
    /// buttons; it slid round the circle before (#193).
    /// A text squeezed with a side handle and fitted to a circle (#3485)
    /// lies on it as a text of that character width does: the squeeze
    /// goes into the letters, the transform keeps an even scale, so the
    /// letters on the sides of the circle are not squeezed across.
    #[test]
    fn a_squeezed_text_keeps_its_letters_on_a_circle() {
        tracedraw_text::install();
        if tracedraw_text::fonts().families().is_empty() {
            return;
        }
        let mut app = App::headless();
        let circle = |app: &mut App| {
            app.new_shape(ShapeKind::Ellipse {
                rect: Rect::new(60.0, 110.0, 160.0, 210.0),
                arc: None,
            })
            .expect("circle")
        };
        let text = |app: &mut App| {
            app.start_text(Point::new(10.0, 20.0), None);
            app.text_insert("ABCDEFGHIJK SAMPLE TEXT");
            app.finish_text();
            app.selection[0]
        };
        // Squeezed to half its width with the Pick tool.
        let t = text(&mut app);
        app.selection = vec![t];
        app.transform_selection(
            Affine::translate((10.0, 0.0))
                * Affine::scale_non_uniform(0.5, 1.0)
                * Affine::translate((-10.0, 0.0)),
        );
        let e = circle(&mut app);
        app.selection = vec![t, e];
        app.fit_text_to_path();
        let sh = app.doc().shape(t).expect("text").1.clone();
        let [a, b, c, d, _, _] = sh.transform.as_coeffs();
        assert!((a.hypot(b) - c.hypot(d)).abs() < 1e-9, "{:?}", sh.transform);
        let ShapeKind::Text { spans, on_path, .. } = &sh.kind else {
            panic!("a text");
        };
        assert!(on_path.is_some());
        assert!(spans.iter().all(|sp| (sp.width_pct - 50.0).abs() < 1e-9));
        // One undo: the squeezed straight text again.
        app.undo();
        let back = app.doc().shape(t).expect("text").1.clone();
        assert!(matches!(&back.kind, ShapeKind::Text { on_path: None, .. }));
        assert!((back.transform.as_coeffs()[0] - 0.5).abs() < 1e-9);
        app.redo();
        // As a text set at 50 % width and fitted to the same circle.
        let u = text(&mut app);
        app.selection = vec![u];
        app.set_char_attrs("Character Width", |sp| sp.width_pct = 50.0);
        let e2 = circle(&mut app);
        app.selection = vec![u, e2];
        app.fit_text_to_path();
        let box_of = |app: &App, id| {
            let sh = app.doc().shape(id).expect("text").1.clone();
            app.visual_bounds(&sh)
        };
        let (bt, bu) = (box_of(&app, t), box_of(&app, u));
        for (x, y) in [(bt.x0, bu.x0), (bt.y0, bu.y0), (bt.x1, bu.x1), (bt.y1, bu.y1)] {
            assert!((x - y).abs() < 0.05, "{bt:?} {bu:?}");
        }
    }

    #[test]
    fn distance_from_the_path_keeps_the_text_in_its_place() {
        tracedraw_text::install();
        if tracedraw_text::fonts().families().is_empty() {
            return;
        }
        let mut app = App::headless();
        let e = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(60.0, 110.0, 140.0, 190.0),
                arc: None,
            })
            .expect("circle");
        app.start_text(Point::new(10.0, 20.0), None);
        app.text_insert("BOTTOM TEXT");
        app.finish_text();
        let t = app.selection[0];
        app.selection = vec![t, e];
        app.fit_text_to_path();
        app.selection = vec![t];
        let middle = |app: &App| {
            let sh = app.doc().shape(t).expect("text").1.clone();
            app.visual_bounds(&sh).center()
        };
        // Moved round to the bottom, then both mirrors.
        app.place_fitted_text_round(false);
        let len = app.fitted_text().unwrap().on_path.guide().length();
        app.edit_fitted_text(|tp, _| tp.offset += len / 2.0);
        // The letters' box is not quite symmetric about their advance; the
        // place at no distance is the one kept.
        app.mirror_fitted_text(true, false);
        app.mirror_fitted_text(true, true);
        let x0 = middle(&app).x;
        assert!((x0 - 100.0).abs() < 1.0, "{x0}");
        for d in [4.0, -4.0, 8.0] {
            app.mirror_fitted_text(false, false);
            app.edit_fitted_text(|tp, _| tp.set_distance(d));
            app.mirror_fitted_text(true, false);
            app.mirror_fitted_text(true, true);
            let m = middle(&app);
            assert!((m.x - x0).abs() < 0.3, "distance {d}: {m:?}");
            assert!(m.y < 150.0, "under the middle: {m:?}");
            app.edit_fitted_text(|tp, _| tp.set_distance(d + 2.0));
            let m = middle(&app);
            assert!((m.x - x0).abs() < 0.3, "moved off to {}: {m:?}", d + 2.0);
        }
    }

    /// On an ellipse the placement list's Top and Bottom centre the text
    /// on the highest and lowest points: at the top outside and upright,
    /// at the bottom inside and reading left to right (both mirrors);
    /// each is one undo step and the bar shows it again.
    /// While Fit Text to Path waits for its path, the pointer near an
    /// ellipse shows the text on it, centred under the pointer and as far
    /// from it as the pointer; nothing far from every path; the click
    /// puts the text where the preview showed it.
    #[test]
    fn the_path_near_the_pointer_previews_the_text_and_a_click_places_it() {
        tracedraw_text::install();
        let mut app = App::headless();
        let e = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(40.0, 100.0, 140.0, 160.0),
                arc: None,
            })
            .expect("ellipse");
        app.start_text(Point::new(10.0, 20.0), None);
        app.text_insert("HOME");
        app.finish_text();
        let t = app.selection[0];
        app.begin_fit_text_to_path();
        assert!(app.pending_text_path);
        // 10 mm above the top of the ellipse (y grows upwards).
        let p = Point::new(90.0, 170.0);
        let pv = app.text_path_preview(p).expect("a preview");
        assert_eq!(app.text_path_target(p), Some(e));
        assert!((pv.distance - 10.0).abs() < 0.3, "{}", pv.distance);
        assert!((pv.nearest.x - 90.0).abs() < 0.5 && (pv.nearest.y - 160.0).abs() < 0.5);
        let b = pv.letters.bounding_box();
        assert!(b.y0 > 169.0, "the letters stand above the pointer: {b:?}");
        assert!((b.center().x - 90.0).abs() < 2.0, "centred: {b:?}");
        // The text begins left of the middle, on its line.
        assert!(pv.start.0.x < 90.0, "{:?} {b:?}", pv.start);
        // Far from every path: nothing.
        assert!(app.text_path_preview(Point::new(400.0, 400.0)).is_none());
        // The click (as `pending_click` does it).
        let target = app.text_path_target(p).expect("target");
        app.pending_text_path = false;
        app.fit_text_to_picked_path(target, Some(p));
        app.selection = vec![t];
        let ft = app.fitted_text().expect("fitted");
        assert!((ft.on_path.distance - 10.0).abs() < 0.3);
        let sh = app.doc().shape(t).expect("text").1.clone();
        let vb = app.visual_bounds(&sh);
        assert!(
            (vb.y1 - b.y1).abs() < 0.5 && (vb.x0 - b.x0).abs() < 0.5,
            "{vb:?} {b:?}"
        );
    }

    /// Mirror on the property bar with only a text fitted to a circle
    /// selected: the text stays on the circle, going to its other side,
    /// instead of its path mirroring about the text's own middle and
    /// leaving the circle (#5595).
    #[test]
    fn mirroring_a_text_alone_keeps_it_on_the_object_it_follows() {
        tracedraw_text::install();
        let mut app = App::headless();
        let rect = Rect::new(40.0, 100.0, 140.0, 200.0);
        let e = app
            .new_shape(ShapeKind::Ellipse { rect, arc: None })
            .expect("ellipse");
        app.start_text(Point::new(10.0, 20.0), None);
        app.text_insert("@sr_saborequinte");
        app.finish_text();
        let t = app.selection[0];
        app.selection = vec![t, e];
        app.fit_text_to_path();
        app.selection = vec![t];
        let path_box = |app: &App| {
            let ft = app.fitted_text().expect("fitted");
            (ft.to_page * ft.on_path.path.clone()).bounding_box()
        };
        for horizontal in [false, true, false, true] {
            app.mirror(horizontal);
            app.selection = vec![t];
            let b = path_box(&app);
            assert!(
                (b.x0 - rect.x0).abs() < 0.05
                    && (b.y0 - rect.y0).abs() < 0.05
                    && (b.x1 - rect.x1).abs() < 0.05
                    && (b.y1 - rect.y1).abs() < 0.05,
                "{horizontal}: {b:?}"
            );
        }
    }

    #[test]
    fn top_and_bottom_placement_on_a_closed_path() {
        tracedraw_text::install();
        let mut app = App::headless();
        let e = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(40.0, 100.0, 140.0, 160.0),
                arc: None,
            })
            .expect("ellipse");
        app.start_text(Point::new(10.0, 20.0), None);
        app.text_insert("HOME");
        app.finish_text();
        let t = app.selection[0];
        app.selection = vec![t, e];
        app.fit_text_to_path();
        app.selection = vec![t];
        assert!(app.fitted_text_closed());
        assert_eq!(app.fitted_text_round_placement(), Some(false));
        let start = |app: &App| {
            let ft = app.fitted_text().expect("fitted");
            let first = ft.on_path.path.segments().next().expect("segment").start();
            ft.to_page * first
        };
        app.place_fitted_text_round(true);
        assert_eq!(app.fitted_text_round_placement(), Some(true));
        let ft = app.fitted_text().expect("fitted");
        assert_eq!(ft.on_path.mirrors(), (true, true));
        assert_eq!(ft.align, TextAlign::Center);
        let s = start(&app);
        assert!(
            (s.x - 90.0).abs() < 0.05 && (s.y - 100.0).abs() < 0.05,
            "{s:?}"
        );
        let bottom_bounds = {
            let sh = app.doc().shape(t).expect("text").1.clone();
            app.visual_bounds(&sh)
        };
        app.undo();
        assert_eq!(app.fitted_text_round_placement(), Some(false));
        app.place_fitted_text_round(false);
        let s = start(&app);
        assert!(
            (s.x - 90.0).abs() < 0.05 && (s.y - 160.0).abs() < 0.05,
            "{s:?}"
        );
        // An open path has no top or bottom.
        let l = fitted_on_line(&mut app);
        app.selection = vec![l];
        assert!(!app.fitted_text_closed());
        let before = app.fitted_text().expect("fitted").on_path;
        app.place_fitted_text_round(true);
        assert_eq!(app.fitted_text().expect("fitted").on_path, before);
        if tracedraw_text::fonts().families().is_empty() {
            return;
        }
        // Centred under the bottom, inside the ellipse.
        let b = bottom_bounds;
        assert!((b.center().x - 90.0).abs() < 1.0, "{b:?}");
        assert!(b.y0 > 99.0 && b.y1 < 130.0, "{b:?}");
    }

    /// Bottom (and Top) centre text set off the path: the offset is half
    /// the baseline the letters stand on, not half the path, so text with
    /// a distance lands in the middle of the bottom, not an eighth of the
    /// way round (#193, the reporter's stamp had a distance of -8.4 mm).
    #[test]
    fn bottom_placement_centres_text_set_off_the_path() {
        tracedraw_text::install();
        let mut app = App::headless();
        let e = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(40.0, 100.0, 140.0, 200.0),
                arc: None,
            })
            .expect("ellipse");
        app.start_text(Point::new(10.0, 20.0), None);
        app.text_insert("ERNAKULAM");
        app.finish_text();
        let t = app.selection[0];
        app.selection = vec![t, e];
        app.fit_text_to_path();
        app.selection = vec![t];
        app.edit_fitted_text(|tp, _| tp.set_distance(-8.0));
        for bottom in [true, false] {
            app.place_fitted_text_round(bottom);
            assert_eq!(app.fitted_text_round_placement(), Some(bottom));
            let tp = app.fitted_text().expect("fitted").on_path;
            assert!((tp.distance + 8.0).abs() < 1e-9);
            let half = tp.baseline().length() / 2.0;
            assert!((tp.offset - half).abs() < 1e-6, "{} {half}", tp.offset);
            if tracedraw_text::fonts().families().is_empty() {
                continue;
            }
            let sh = app.doc().shape(t).expect("text").1.clone();
            let b = app.visual_bounds(&sh);
            assert!((b.center().x - 90.0).abs() < 1.0, "{bottom} {b:?}");
        }
    }

    /// #5929: while a text fitted to a path is scaled with the handles,
    /// the drag outline shows its letters scaled on the path it stays on,
    /// as the release leaves them; it showed the text and its path scaled
    /// together, away from the curve.
    #[test]
    fn the_drag_outline_of_a_scaled_fitted_text_stays_on_its_path() {
        use tracedraw_core::geometry::Shape as _;
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let t = fitted_on_line(&mut app);
        app.select(vec![t]);
        // About a point away from the line: the text and its path scaled
        // together leave the line.
        let corner = Affine::scale(2.0);
        assert!(app.resizes_fitted_text(t, corner, &[t]));
        let before = app.doc().shape(t).expect("text").1.clone();
        let shown = crate::canvas::transform_outline_paths(&app, &before, corner);
        let shown = shown
            .iter()
            .map(|p| p.bounding_box())
            .reduce(|a, b| a.union(b))
            .expect("an outline");
        app.transform_selection(corner);
        let after = app.doc().shape(t).expect("text").1.clone();
        let made = after.page_path().bounding_box();
        for (a, b) in [
            (shown.x0, made.x0),
            (shown.y0, made.y0),
            (shown.x1, made.x1),
            (shown.y1, made.y1),
        ] {
            assert!((a - b).abs() < 1e-6, "{shown:?} {made:?}");
        }
        // Not the text and its path scaled together.
        let scaled = before.page_path_after(corner).bounding_box();
        assert!((scaled.y0 - made.y0).abs() > 1.0, "{scaled:?} {made:?}");
    }

    /// #2962: scaling a text fitted to a path with the handles scales its
    /// letters, and the text stays on the path; the path was scaled with
    /// it, so the letters left the curve they were fitted to. With the
    /// curve selected too, both scale as before.
    #[test]
    fn scaling_a_text_on_a_path_scales_its_letters_not_the_path() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let t = fitted_on_line(&mut app);
        let line = app.doc().pages[0]
            .layers
            .iter()
            .flat_map(|l| l.shapes.iter())
            .map(|s| s.id)
            .find(|id| *id != t)
            .expect("line");
        let before = app.doc().shape(t).expect("text").1.clone();
        let (size, page_path) = match &before.kind {
            ShapeKind::Text {
                spans,
                on_path: Some(p),
                ..
            } => (spans[0].size_pt, before.transform * p.path.clone()),
            _ => panic!("a fitted text"),
        };
        app.select(vec![t]);
        let corner = Affine::translate((10.0, 50.0))
            * Affine::scale(2.0)
            * Affine::translate((-10.0, -50.0));
        assert!(app.resizes_fitted_text(t, corner, &[t]));
        app.transform_selection(corner);
        let after = app.doc().shape(t).expect("text").1.clone();
        assert_eq!(after.transform, before.transform);
        match &after.kind {
            ShapeKind::Text {
                spans,
                on_path: Some(p),
                ..
            } => {
                assert!(
                    (spans[0].size_pt - 2.0 * size).abs() < 1e-9,
                    "{}",
                    spans[0].size_pt
                );
                assert_eq!(after.transform * p.path.clone(), page_path);
            }
            _ => panic!("still fitted"),
        }
        // One undo step; a side handle stretches each letter, wider or
        // taller, its path left in place (#4442).
        app.undo();
        let width = match &before.kind {
            ShapeKind::Text { spans, .. } => spans[0].width_pct,
            _ => panic!("text"),
        };
        let side = Affine::scale_non_uniform(1.5, 1.0);
        app.select(vec![t]);
        app.transform_selection(side);
        let stretched = app.doc().shape(t).expect("text").1.clone();
        match &stretched.kind {
            ShapeKind::Text {
                spans,
                on_path: Some(p),
                ..
            } => {
                assert!((spans[0].size_pt - size).abs() < 1e-9, "as tall");
                assert!((spans[0].width_pct - 1.5 * width).abs() < 1e-9, "wider");
                assert_eq!(stretched.transform * p.path.clone(), page_path);
            }
            _ => panic!("text"),
        }
        app.undo();
        app.transform_selection(Affine::scale_non_uniform(1.0, 2.0));
        match &app.doc().shape(t).expect("text").1.kind {
            ShapeKind::Text { spans, .. } => {
                assert!((spans[0].size_pt - 2.0 * size).abs() < 1e-9, "taller");
                assert!((spans[0].width_pct - width / 2.0).abs() < 1e-9, "as wide");
            }
            _ => panic!("text"),
        }
        app.undo();
        // A mirror, a turn, or the curve scaled along: as before.
        assert!(!app.resizes_fitted_text(t, Affine::scale_non_uniform(-1.0, 1.0), &[t]));
        assert!(!app.resizes_fitted_text(t, Affine::rotate(0.3), &[t]));
        assert!(!app.resizes_fitted_text(t, corner, &[t, line]));
        app.select(vec![t, line]);
        app.transform_selection(corner);
        assert_eq!(
            app.doc().shape(t).expect("text").1.transform,
            corner * before.transform
        );
    }

    /// #6812: a text fitted to a path goes into a .cdr file as the
    /// outlines of its letters, no longer editable there; the status
    /// says so once it is saved, as it does for mesh fills. A .tdraw
    /// keeps it, and says nothing.
    #[test]
    fn saving_text_on_a_path_to_cdr_says_it_went_as_curves() {
        tracedraw_text::install();
        if tracedraw_text::fonts().families().is_empty() {
            return;
        }
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let e = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(60.0, 110.0, 140.0, 190.0),
                arc: None,
            })
            .expect("circle");
        app.start_text(Point::new(10.0, 20.0), None);
        app.text_insert("ROUND");
        app.finish_text();
        let t = app.selection[0];
        app.selection = vec![t, e];
        app.fit_text_to_path();
        assert_eq!(
            tracedraw_cdr::write::fitted_texts_saved_as_curves(app.doc()),
            1
        );
        let dir = std::env::temp_dir().join(format!("tracedraw-6812-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cdr = dir.join("round.cdr");
        app.save_to(cdr.clone());
        assert!(cdr.is_file(), "{}", app.status);
        assert!(app.status.contains("as curves"), "{}", app.status);
        app.save_to(dir.join("round.tdraw"));
        assert!(!app.status.contains("as curves"), "{}", app.status);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A text centred on the bottom of a circle and set off it, scaled
    /// with the handles, grows in place: its distance from the circle
    /// scales and the baseline it stands on changes length, so the
    /// offset along it goes with that length. Left as it was, the text
    /// drifted round the circle, further the bigger the scale, in the
    /// drag outline and on release.
    #[test]
    fn a_centred_text_on_a_circle_scaled_with_the_handles_keeps_its_place() {
        use tracedraw_core::geometry::Shape as _;
        tracedraw_text::install();
        if tracedraw_text::fonts().families().is_empty() {
            return;
        }
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        let e = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(60.0, 110.0, 140.0, 190.0),
                arc: None,
            })
            .expect("circle");
        app.start_text(Point::new(10.0, 20.0), None);
        app.text_insert("HOME");
        app.finish_text();
        let t = app.selection[0];
        app.selection = vec![t, e];
        app.fit_text_to_path();
        app.selection = vec![t];
        app.place_fitted_text_round(true);
        app.edit_fitted_text(|tp, _| tp.set_distance(6.0));
        let middle = |app: &App| {
            let sh = app.doc().shape(t).expect("text").1.clone();
            app.visual_bounds(&sh).center()
        };
        let before = middle(&app);
        assert!((before.x - 100.0).abs() < 1.5, "{before:?}");
        // The letters' box is not quite symmetric about their advance, and
        // the asymmetry grows with the scale; the drift this guards
        // against is some centimetres.
        for k in [1.5, 2.0] {
            let corner = Affine::translate((20.0, 80.0))
                * Affine::scale(k)
                * Affine::translate((-20.0, -80.0));
            assert!(app.resizes_fitted_text(t, corner, &[t]));
            // The drag outline shows where the release leaves the text.
            let shape = app.doc().shape(t).expect("text").1.clone();
            let outline = crate::canvas::transform_outline_paths(&app, &shape, corner);
            let shown = outline
                .iter()
                .map(|p| p.bounding_box())
                .reduce(|a, b| a.union(b))
                .expect("an outline")
                .center();
            app.select(vec![t]);
            app.transform_selection(corner);
            let after = middle(&app);
            assert!(
                (after.x - before.x).abs() < 3.0,
                "scale {k}: {before:?} became {after:?}"
            );
            let released = app.doc().shape(t).expect("text").1.clone();
            let made = released.page_path().bounding_box().center();
            assert!(
                (shown.x - made.x).abs() < 1e-6 && (shown.y - made.y).abs() < 1e-6,
                "scale {k}: outline {shown:?}, release {made:?}"
            );
            app.undo();
            assert!((middle(&app).x - before.x).abs() < 1e-6);
        }
    }
}
