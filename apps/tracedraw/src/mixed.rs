//! Editing a selection whose objects have different outlines, fills or
//! transparency: the editors show the values that differ as mixed, and a
//! change sends only the attribute that was edited, so every object keeps
//! its own values for the rest (see `tracedraw_core::patch`).

use crate::app::App;
use crate::effects_ui::TransparencySettings;
use tracedraw_core::document::{Shape, ShapeKind};
use tracedraw_core::geometry::Affine;
use tracedraw_core::live::{Effect, MergeMode};
use tracedraw_core::patch::{
    fill_changes, fill_mixed, stroke_changes, stroke_mixed, FillField, FillMix, StrokeField,
    StrokeMix,
};
use tracedraw_core::{Command, Corners, Fill, Stroke};

/// The objects a group stands for when its fill or outline is shown:
/// everything inside it, at any depth; other objects stand for
/// themselves.
fn leaves(s: &Shape, out: &mut Vec<Shape>) {
    match &s.kind {
        ShapeKind::Group { children } if !children.is_empty() => {
            for c in children {
                leaves(c, out);
            }
        }
        // A clip frame's fill and outline are its frame's (the object
        // drawn); the contents keep their own.
        ShapeKind::ClipFrame { frame, .. } => leaves(frame, out),
        _ => out.push(s.clone()),
    }
}

/// [`leaves`] by reference, without copies.
fn leaf_refs<'a>(s: &'a Shape, out: &mut Vec<&'a Shape>) {
    match &s.kind {
        ShapeKind::Group { children } if !children.is_empty() => {
            for c in children {
                leaf_refs(c, out);
            }
        }
        ShapeKind::ClipFrame { frame, .. } => leaf_refs(frame, out),
        _ => out.push(s),
    }
}

thread_local! {
    /// The revision after the last uniform amount change (or stop or
    /// foreground/background drag) and its field, so the next one of the
    /// same field can replace it (see [`App::patch_transparency`]).
    static LAST_AMOUNT_STEP: std::cell::Cell<Option<(u64, TransparencyField)>> =
        const { std::cell::Cell::new(None) };
}

/// The transparency of one object as the Transparency part shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeTransparency {
    /// 0 none, 1 uniform, 2 fountain, 3 pattern, 4 texture.
    pub kind: usize,
    /// Uniform amount in percent.
    pub amount: f64,
    pub mask: Option<Fill>,
    pub merge: MergeMode,
    pub target: u8,
}

/// Uniform transparency of `amount` % kept with a merge mode other than
/// Normal: the object is drawn through a mask of one grey (its lightness
/// is the opacity), so the merge mode applies as for the other kinds, as
/// the reference program offers it for uniform transparency too.
pub fn uniform_mask(amount: f64) -> Fill {
    Fill::Solid(tracedraw_core::Color::Gray {
        v: (1.0 - (amount / 100.0).clamp(0.0, 1.0)) as f32,
    })
}

/// The amount (%) of a [`uniform_mask`] colour.
fn uniform_amount(c: tracedraw_core::Color) -> f64 {
    let [r, g, b] = c.to_rgb_f32();
    let v = 0.299 * r as f64 + 0.587 * g as f64 + 0.114 * b as f64;
    // The grey is kept in single precision: rounded back to what was set.
    (((1.0 - v) * 100.0).clamp(0.0, 100.0) * 1e4).round() / 1e4
}

/// Give the gradient mask `f` the kind `kind`. A mask that is still the
/// plain one, opaque at one end and clear at the other, is made clear at
/// the centre and opaque at the edge for a kind with a centre (radial,
/// conical, square: their first stop is the centre) and opaque at the
/// start for the others, so a radial transparency fades in towards its
/// centre and its centre node is black (#2377). A mask with other stops
/// keeps them as they are.
pub fn set_mask_kind(f: &mut tracedraw_core::Fountain, kind: tracedraw_core::style::FountainKind) {
    use tracedraw_core::style::FountainKind as K;
    use tracedraw_core::Color;
    let centred = |k: K| matches!(k, K::Radial | K::Conical | K::Square);
    let plain = f.stops.len() == 2
        && f.stops[0].pos == 0.0
        && f.stops[1].pos == 1.0
        && f.stops.iter().all(|s| s.opacity == 1.0)
        && {
            let (a, b) = (f.stops[0].color, f.stops[1].color);
            (a == Color::WHITE && b == Color::BLACK) || (a == Color::BLACK && b == Color::WHITE)
        };
    if plain {
        let (first, last) = if centred(kind) {
            (Color::BLACK, Color::WHITE)
        } else {
            (Color::WHITE, Color::BLACK)
        };
        f.stops[0].color = first;
        f.stops[1].color = last;
    }
    f.kind = kind;
}

/// The transparency effect and the opacity that stand for uniform
/// transparency of `amount` % with `merge`.
pub fn uniform_transparency(amount: f64, merge: MergeMode, target: u8) -> (Option<Effect>, f64) {
    // Normal on the whole object is the object's opacity; on the fill or
    // the outline alone it is a mask of one grey with that target, which
    // the opacity cannot say.
    if merge == MergeMode::Normal && target >= 2 {
        (None, 1.0 - (amount / 100.0).clamp(0.0, 1.0))
    } else {
        (
            Some(Effect::Transparency {
                mask: uniform_mask(amount),
                merge,
                target,
            }),
            1.0,
        )
    }
}

impl ShapeTransparency {
    pub fn of(s: &Shape) -> Self {
        let mask = s.effects.iter().find_map(|e| match e {
            Effect::Transparency {
                mask,
                merge,
                target,
            } => Some((mask.clone(), *merge, *target)),
            _ => None,
        });
        match mask {
            // Uniform transparency with a merge mode: a mask of one grey.
            Some((Fill::Solid(c), merge, target)) => ShapeTransparency {
                kind: 1,
                amount: uniform_amount(c),
                mask: None,
                merge,
                target,
            },
            Some((mask, merge, target)) => ShapeTransparency {
                kind: mask_kind(&mask),
                amount: 0.0,
                mask: Some(mask),
                merge,
                target,
            },
            None => ShapeTransparency {
                kind: if s.opacity < 1.0 { 1 } else { 0 },
                amount: ((1.0 - s.opacity) * 100.0).clamp(0.0, 100.0),
                mask: None,
                merge: MergeMode::Normal,
                target: 2,
            },
        }
    }
}

/// One setting of the Transparency part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransparencyField {
    /// The type (uniform, fountain, pattern, texture).
    Kind,
    /// The uniform amount.
    Amount,
    /// A fountain mask's angle.
    MaskAngle,
    /// A fountain mask's type (linear, radial...).
    MaskKind,
    /// The whole mask: a preset, or a type with a mask of its own kind
    /// (vector, bitmap or two-colour pattern, texture).
    Mask,
    /// A fountain mask's stops (each stop's grey and position).
    MaskStops,
    /// A two-colour pattern's or a texture's foreground and background
    /// greys.
    MaskColors,
    Merge,
    Target,
}

/// The kind number of [`ShapeTransparency::kind`] a mask stands for.
pub fn mask_kind(mask: &Fill) -> usize {
    match mask {
        Fill::Pattern(_) => 3,
        Fill::Texture(_) => 4,
        _ => 2,
    }
}

/// The foreground and background greys of a two-colour pattern or a
/// texture mask.
pub fn mask_colors(mask: &Fill) -> Option<(tracedraw_core::Color, tracedraw_core::Color)> {
    match mask {
        Fill::Pattern(tracedraw_core::Pattern::TwoColor { front, back, .. }) => {
            Some((*front, *back))
        }
        Fill::Texture(t) => Some((t.color_a, t.color_b)),
        _ => None,
    }
}

/// Which transparency settings differ across `ts`.
pub fn transparency_mixed(ts: &[ShapeTransparency]) -> Vec<TransparencyField> {
    let mut out = Vec::new();
    let Some(first) = ts.first() else {
        return out;
    };
    let fountain = |t: &ShapeTransparency| match &t.mask {
        Some(Fill::Fountain(f)) => Some((f.angle, f.kind)),
        _ => None,
    };
    for t in &ts[1..] {
        let mut push = |f| {
            if !out.contains(&f) {
                out.push(f);
            }
        };
        if t.kind != first.kind {
            push(TransparencyField::Kind);
        }
        if t.kind == 1 && first.kind == 1 && t.amount != first.amount {
            push(TransparencyField::Amount);
        }
        if let (Some(a), Some(b)) = (fountain(first), fountain(t)) {
            if a.0 != b.0 {
                push(TransparencyField::MaskAngle);
            }
            if a.1 != b.1 {
                push(TransparencyField::MaskKind);
            }
        }
        if t.mask.is_some() && first.mask.is_some() {
            if t.merge != first.merge {
                push(TransparencyField::Merge);
            }
            if t.target != first.target {
                push(TransparencyField::Target);
            }
        }
    }
    out
}

/// The fill and outline a shape is seen with: a text's characters' own
/// when every character with text carries the same one (#5317), else the
/// object's.
fn shown_text_paint(s: &Shape) -> (Fill, Option<Stroke>) {
    let mut fill = s.fill.clone();
    let mut stroke = s.stroke.clone();
    if let ShapeKind::Text { spans, .. } = &s.kind {
        let mut inked = spans.iter().filter(|sp| !sp.text.is_empty());
        if let Some(first) = inked.clone().next() {
            if let Some(f) = &first.fill {
                if inked.clone().all(|sp| sp.fill.as_ref() == Some(f)) {
                    fill = f.clone();
                }
            }
            if let Some(o) = &first.outline {
                if inked.all(|sp| sp.outline.as_ref() == Some(o)) {
                    stroke = (o.width > 0.0).then(|| o.clone());
                }
            }
        }
    }
    (fill, stroke)
}

impl App {
    /// The objects the selection's fill and outline editors show and
    /// change: the selected objects, a group standing for what is in it.
    /// The first of [`Self::paint_targets`], without copying the others
    /// (the bars ask for it every frame, #345).
    pub fn first_paint_target(&self) -> Option<Shape> {
        let selected = self.selected_rc();
        let mut first = Vec::new();
        for s in selected.iter() {
            leaf_refs(s, &mut first);
            if let Some(f) = first.first() {
                return Some((*f).clone());
            }
        }
        None
    }

    /// The fill and outline the status bar shows (#5317): the selected
    /// characters' own while text is being edited, else the first painted
    /// object's, where a text whose every character has the same colour
    /// (or outline) of its own shows that one, as it is drawn. `None`
    /// with nothing selected.
    pub fn status_paint(&self) -> Option<(Fill, Option<Stroke>)> {
        if let Some(fill) = self.text_selection_fill() {
            let stroke = self.text_selection_stroke().flatten();
            return Some((fill, stroke));
        }
        let s = self.first_paint_target()?;
        Some(shown_text_paint(&s))
    }

    /// Whether the painted objects of the selection overprint their fill
    /// (`fill`) or their outline: `Some(true)` all of them, `Some(false)`
    /// none, `None` mixed or nothing selected. Read by reference, as the
    /// status bar asks it every frame.
    pub fn selection_overprint(&self, fill: bool) -> Option<bool> {
        let name = if fill {
            "overprint_fill"
        } else {
            "overprint_outline"
        };
        *self.from_selection(name, |selected| overprint_of(selected, fill))
    }

    pub fn paint_targets(&self) -> Vec<Shape> {
        let mut out = Vec::new();
        for s in self.selected_rc().iter() {
            leaves(s, &mut out);
        }
        out
    }

    /// How the outlines of the selection differ.
    pub fn selection_stroke_mix(&self) -> StrokeMix {
        // Asked by the bars and the status bar every frame.
        (*self.from_selection("stroke_mix", |selected| {
            let mut shapes = Vec::new();
            for s in selected {
                leaf_refs(s, &mut shapes);
            }
            stroke_mixed(shapes.iter().map(|s| s.stroke.as_ref()))
        }))
        .clone()
    }

    /// How the fills of the selection differ.
    pub fn selection_fill_mix(&self) -> FillMix {
        // Asked by the bars and the status bar every frame.
        (*self.from_selection("fill_mix", |selected| {
            let mut shapes = Vec::new();
            for s in selected {
                leaf_refs(s, &mut shapes);
            }
            fill_mixed(shapes.iter().map(|s| &s.fill))
        }))
        .clone()
    }

    /// An outline editor showed `old` and the user made it `new`: send the
    /// fields that changed, plus `touched` (fields set to the value they
    /// already showed, such as a width typed into a mixed field), to every
    /// selected object, which keeps its own values for the rest. One undo
    /// step.
    pub fn patch_selection_stroke(
        &mut self,
        old: &Option<Stroke>,
        new: &Option<Stroke>,
        touched: &[StrokeField],
    ) {
        if let Some(c) = self.patch_selection_stroke_as(old, new, touched) {
            self.add_ink_for(c);
            self.remember_color(c);
        }
    }

    /// An outline changed by dragging in the Properties outline editor
    /// (its colour picker, a slider): while the button is held every
    /// change replaces the step the drag made before (one undo step for
    /// the whole drag), and a new colour joins the document palette only
    /// when the button is let go (`end_live_stroke`).
    pub fn patch_selection_stroke_live(
        &mut self,
        old: &Option<Stroke>,
        new: &Option<Stroke>,
        touched: &[StrokeField],
    ) {
        let mut kept = None;
        if let Some((rev, c)) = self.live_stroke {
            if rev == self.engine.revision() {
                let _ = self.engine.undo();
                kept = c;
            }
        }
        let before = self.engine.revision();
        self.palette_hold = true;
        let color = self.patch_selection_stroke_as(old, new, touched).or(kept);
        self.palette_hold = false;
        let after = self.engine.revision();
        self.live_stroke = (after != before).then_some((after, color));
    }

    /// The button is up: an outline dragged in the outline editor is
    /// done, and its new colour joins the document palette.
    pub fn end_live_stroke(&mut self) {
        let Some((rev, color)) = self.live_stroke.take() else {
            return;
        };
        if rev != self.engine.revision() {
            return;
        }
        if let Some(c) = color {
            self.add_ink_for(c);
            self.remember_color(c);
        }
    }

    /// Apply the outline change; the colour it painted, if any, for the
    /// caller to add to the document palette.
    fn patch_selection_stroke_as(
        &mut self,
        old: &Option<Stroke>,
        new: &Option<Stroke>,
        touched: &[StrokeField],
    ) -> Option<tracedraw_core::Color> {
        let shapes = self.selection.clone();
        if shapes.is_empty() {
            return None;
        }
        let Some(n) = new else {
            if old.is_some() || self.selection_stroke_mix().presence {
                self.run(Command::SetStroke {
                    shapes,
                    stroke: None,
                });
            }
            return None;
        };
        let mut fields = match old {
            Some(o) => stroke_changes(o, n),
            // The outline was just turned on: the objects without one get
            // the default outline, the others keep theirs.
            None => stroke_changes(&Stroke::default(), n),
        };
        for t in touched {
            if !fields.contains(t) {
                fields.push(*t);
            }
        }
        if fields.is_empty() && old.is_some() && !self.selection_stroke_mix().presence {
            return None;
        }
        let paint = fields.contains(&StrokeField::Paint) && n.fill.is_none();
        let before = self.engine.revision();
        self.run(Command::PatchStroke {
            shapes,
            stroke: n.clone(),
            fields,
        });
        if paint && self.engine.revision() != before {
            self.current_colors.1 = n.color;
            return Some(n.color);
        }
        None
    }

    /// A fill editor showed `old` and the user made it `new`: a new type
    /// or a uniform colour goes to every selected object as it is (as
    /// [`App::apply_fill`]), a gradient setting goes into each object's
    /// own gradient and a pattern placement setting into each object's
    /// own pattern. `touched` adds fields set to the value they showed.
    pub fn patch_selection_fill(&mut self, old: &Fill, new: &Fill, touched: &[FillField]) {
        if self.selection.is_empty() {
            return;
        }
        let mut fields = fill_changes(old, new);
        for t in touched {
            if !fields.contains(t) {
                fields.push(*t);
            }
        }
        if fields.is_empty() {
            return;
        }
        let own_fields = match new {
            Fill::Fountain(_) => !fields.contains(&FillField::All),
            Fill::Pattern(_) => fields.iter().all(|f| f.is_placement()),
            Fill::Procedural(_) => !fields.contains(&FillField::All),
            _ => false,
        };
        if !own_fields {
            self.apply_fill(new.clone());
            return;
        }
        let shapes = self.selection.clone();
        self.run(Command::PatchFill {
            shapes,
            fill: new.clone(),
            fields,
        });
    }

    /// The Interactive Fill bar's Reverse (#4274): every selected object
    /// with a gradient gets its colours the other way round (each its own
    /// gradient, nodes and midpoints mirrored), one undo step. The number
    /// of objects changed.
    pub fn reverse_selection_gradients(&mut self) -> usize {
        let changes: Vec<(tracedraw_core::ShapeId, Fill)> = self
            .selected_shapes()
            .iter()
            .filter_map(|s| match &s.fill {
                Fill::Fountain(f) if f.stops.len() > 1 => {
                    let mut f = f.clone();
                    crate::ui::edit_fill::reverse(&mut f);
                    Some((s.id, Fill::Fountain(f)))
                }
                _ => None,
            })
            .collect();
        if changes.is_empty() {
            return 0;
        }
        let mark = self.engine.begin_group();
        for (id, fill) in &changes {
            self.run(Command::SetFill {
                shapes: vec![*id],
                fill: fill.clone(),
            });
        }
        self.engine.end_group(mark, "Reverse Gradient");
        changes.len()
    }

    /// The transparency of each object the Transparency part changes.
    pub fn selection_transparency(&self) -> Vec<ShapeTransparency> {
        self.selected_shapes()
            .iter()
            .map(ShapeTransparency::of)
            .collect()
    }

    /// Show the selection's transparency in merge mode `want` while a
    /// list points at it, as a preview the history does not keep
    /// (#4469); `None` shows it as it is.
    pub fn preview_merge(&mut self, owner: egui::Id, want: Option<tracedraw_core::live::MergeMode>) {
        if self.live_merge.map(|(shown, _, by)| (shown, by)) == want.map(|m| (m, owner)) {
            return;
        }
        if want.is_none() && self.live_merge.is_some_and(|(_, _, by)| by != owner) {
            return;
        }
        self.end_merge_preview();
        let Some(m) = want else {
            return;
        };
        let was = crate::ui::toolbar::transparency_state(self);
        let (mut set, _, mixed, has) = was.clone();
        if !has || (set.merge == m && !mixed.contains(&TransparencyField::Merge)) {
            return;
        }
        let saved = set.merge;
        self.engine.begin_preview();
        set.merge = m;
        self.patch_transparency(&set, &[TransparencyField::Merge]);
        self.live_merge = Some((m, saved, owner));
        self.live_merge_was = Some(was);
    }

    /// Show the arrowhead `want` (end, head) on the selected outlines while
    /// the Properties list of arrowheads points at it, as a preview the
    /// history does not keep (#5097); `None` shows them as they are.
    /// `frame` is the frame asking, so a preview nobody asks for any more
    /// (the docker closed) ends (`end_stale_arrow_preview`).
    pub fn preview_arrowhead(&mut self, want: Option<(bool, tracedraw_core::Arrowhead)>, frame: u64) {
        let shown = self.live_arrow.as_ref().map(|(e, a, _)| (*e, a.clone()));
        if shown == want {
            if let Some(l) = self.live_arrow.as_mut() {
                l.2 = frame;
            }
            return;
        }
        self.end_arrow_preview();
        let Some((end, head)) = want else {
            return;
        };
        let base = self.first_paint_target().and_then(|s| s.stroke);
        let Some(mut stroke) = base.clone() else {
            return;
        };
        let field = if end {
            stroke.end_arrow = head.clone();
            tracedraw_core::patch::StrokeField::EndArrow
        } else {
            stroke.start_arrow = head.clone();
            tracedraw_core::patch::StrokeField::StartArrow
        };
        self.engine.begin_preview();
        self.palette_hold = true;
        let _ = self.patch_selection_stroke_as(&base, &Some(stroke), &[field]);
        self.palette_hold = false;
        self.live_arrow = Some((end, head, frame));
    }

    /// End an arrowhead preview: the selection as it was, the history
    /// untouched.
    pub fn end_arrow_preview(&mut self) {
        if self.live_arrow.take().is_some() {
            self.engine.withdraw_preview();
        }
    }

    /// End an arrowhead preview no list asked for in the last frames.
    pub fn end_stale_arrow_preview(&mut self, frame: u64) {
        if self
            .live_arrow
            .as_ref()
            .is_some_and(|(_, _, at)| frame > at + 1)
        {
            self.end_arrow_preview();
        }
    }

    /// End a merge mode preview: the selection as it was, the history
    /// untouched.
    pub fn end_merge_preview(&mut self) {
        self.live_merge_was = None;
        if self.live_merge.take().is_some() {
            self.engine.withdraw_preview();
        }
    }

    /// Keep `set`, changed on the bar or in the docker, as the settings
    /// the next transparency starts from. The merge mode and target of a
    /// selected object belong to it: a new transparency on another object
    /// starts in the Normal mode again (#5537), not in the
    /// Multiply of the object picked before. Chosen with nothing selected,
    /// they are kept for the next object, as before (#3581).
    pub fn remember_transparency(&mut self, set: &TransparencySettings, has_selection: bool) {
        let (merge, target) = (self.transparency_default.merge, self.transparency_default.target);
        self.transparency_default = set.clone();
        if has_selection {
            self.transparency_default.merge = merge;
            self.transparency_default.target = target;
        }
    }

    /// Set the transparency `fields` from `settings` on every selected
    /// object, each keeping its other transparency settings (one undo
    /// step; a run of slider changes stays one step).
    pub fn patch_transparency(
        &mut self,
        settings: &TransparencySettings,
        fields: &[TransparencyField],
    ) {
        let shapes = self.selected_shapes();
        if shapes.is_empty() || fields.is_empty() {
            return;
        }
        let mut changes = Vec::with_capacity(shapes.len());
        for s in &shapes {
            let mut t = ShapeTransparency::of(s);
            for f in fields {
                match f {
                    TransparencyField::Kind => {
                        let kind = settings.kind as usize + 1;
                        // An object with no transparency takes the merge
                        // mode and target the bar shows (#3581).
                        if t.kind == 0 {
                            t.merge = settings.merge;
                            t.target = settings.target;
                        }
                        if kind != t.kind {
                            t.kind = kind;
                            t.mask = (kind > 1).then(|| settings.mask.clone());
                            if kind == 1 {
                                t.amount = settings.amount;
                            }
                        }
                    }
                    TransparencyField::Amount => {
                        t.kind = 1;
                        t.mask = None;
                        t.amount = settings.amount;
                    }
                    TransparencyField::MaskAngle | TransparencyField::MaskKind => {
                        let Fill::Fountain(from) = &settings.mask else {
                            continue;
                        };
                        match &mut t.mask {
                            Some(Fill::Fountain(m)) => {
                                if *f == TransparencyField::MaskAngle {
                                    m.angle = from.angle;
                                } else {
                                    set_mask_kind(m, from.kind);
                                }
                            }
                            _ => {
                                t.kind = 2;
                                t.mask = Some(settings.mask.clone());
                            }
                        }
                    }
                    TransparencyField::Mask => {
                        t.kind = mask_kind(&settings.mask);
                        t.mask = Some(settings.mask.clone());
                    }
                    TransparencyField::MaskStops => {
                        let Fill::Fountain(from) = &settings.mask else {
                            continue;
                        };
                        match &mut t.mask {
                            Some(Fill::Fountain(m)) => m.stops = from.stops.clone(),
                            _ => {
                                t.kind = 2;
                                t.mask = Some(settings.mask.clone());
                            }
                        }
                    }
                    TransparencyField::MaskColors => {
                        let Some((fg, bg)) = mask_colors(&settings.mask) else {
                            continue;
                        };
                        match &mut t.mask {
                            Some(Fill::Pattern(tracedraw_core::Pattern::TwoColor {
                                front,
                                back,
                                ..
                            })) => {
                                *front = fg;
                                *back = bg;
                            }
                            Some(Fill::Texture(x)) => {
                                x.color_a = fg;
                                x.color_b = bg;
                            }
                            // Other masks have no two greys to set.
                            _ => {}
                        }
                    }
                    TransparencyField::Merge => {
                        // On an object with no transparency the merge mode
                        // still mixes it with what is beneath: uniform
                        // transparency of nothing with that mode (#3581).
                        if t.kind == 0 && settings.merge != MergeMode::Normal {
                            t.kind = 1;
                            t.mask = None;
                            t.amount = 0.0;
                            t.target = settings.target;
                        }
                        t.merge = settings.merge;
                    }
                    TransparencyField::Target => t.target = settings.target,
                }
            }
            let mut effects: Vec<Effect> = s
                .effects
                .iter()
                .filter(|e| !matches!(e, Effect::Transparency { .. }))
                .cloned()
                .collect();
            let mut opacity = 1.0;
            if let (true, Some(mask)) = (t.kind > 1, t.mask.clone()) {
                effects.push(Effect::Transparency {
                    mask,
                    merge: t.merge,
                    target: t.target,
                });
            } else if t.kind == 1 {
                let (effect, o) = uniform_transparency(t.amount, t.merge, t.target);
                effects.extend(effect);
                opacity = o;
            }
            changes.push(tracedraw_core::command::EffectsAndOpacity {
                shape: s.id,
                effects,
                opacity,
            });
        }
        // One command for every object: the drawing is walked once, not
        // twice for each object (#1335).
        let cmds = [Command::SetEffectsAndOpacity { changes }];
        // A run of amount changes (a slider being dragged) is one step:
        // the step this made last is replaced while nothing else happened.
        // So is a run of stop or foreground/background changes (a field
        // being dragged in the Properties docker).
        let run = match fields {
            [f @ (TransparencyField::Amount
            | TransparencyField::MaskStops
            | TransparencyField::MaskColors)] => Some(*f),
            _ => None,
        };
        if run.is_some()
            && self.engine.undo_label() == Some("Transparency")
            && LAST_AMOUNT_STEP.with(|c| c.get()) == run.map(|f| (self.engine.revision(), f))
        {
            let _ = self.engine.undo();
        }
        if let Err(e) = self.engine.run_batch("Transparency", &cmds) {
            self.status = e.to_string();
        }
        let rev = run.map(|f| (self.engine.revision(), f));
        LAST_AMOUNT_STEP.with(|c| c.set(rev));
    }

    /// The transform a rectangle is seen through: its own under its
    /// parents'.
    pub fn seen_transform(&self, s: &Shape) -> Affine {
        self.doc()
            .parent_transform(s.id)
            .map_or(s.transform, |pt| pt * s.transform)
    }

    /// A rectangle's corners as the bar shows them: measured on the page
    /// and in the order they lie there (the top left field is the corner
    /// seen at the top left, also on a rectangle turned by 180 degrees,
    /// flipped or stretched across its own side, #1670), at the size they
    /// are drawn: a size given larger than the rectangle holds shows as
    /// the size it is shrunk to (#1757). `None` for other kinds.
    pub fn corners_as_seen(&self, s: &Shape) -> Option<Corners> {
        Some(s.drawn_page_corners()?.as_seen(self.seen_transform(s)))
    }

    /// The corners of the selected rectangles as the bar shows them
    /// (`corners_as_seen`), and which of their values differ: `[kind, top
    /// left, top right, bottom left, bottom right (the radii in `Corners`
    /// order), scaling]`.
    pub fn selection_corner_mix(&self) -> Option<(Corners, [bool; 6])> {
        *self.from_selection("corner_mix", |shapes| self.corner_mix_of(shapes))
    }

    fn corner_mix_of(&self, shapes: &[Shape]) -> Option<(Corners, [bool; 6])> {
        let all: Vec<Corners> = shapes
            .iter()
            .filter_map(|s| self.corners_as_seen(s))
            .collect();
        let first = *all.first()?;
        let mut mix = [false; 6];
        for c in &all[1..] {
            mix[0] |= c.kind != first.kind;
            for i in 0..4 {
                mix[i + 1] |= (c.radii[i] - first.radii[i]).abs() > 1e-9;
            }
            mix[5] |= c.fixed != first.fixed;
        }
        Some((first, mix))
    }
}

/// [`App::selection_overprint`] of the objects `selected`.
fn overprint_of(selected: &[Shape], fill: bool) -> Option<bool> {
    let mut leaves = Vec::new();
    for s in selected {
        leaf_refs(s, &mut leaves);
    }
    let count = leaves
        .iter()
        .filter(|s| {
            if fill {
                s.overprint_fill
            } else {
                s.overprint_outline
            }
        })
        .count();
    if leaves.is_empty() {
        None
    } else if count == leaves.len() {
        Some(true)
    } else if count == 0 {
        Some(false)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::Color;

    const BLUE: Color = Color::Rgb {
        r: 0.0,
        g: 0.0,
        b: 1.0,
    };

    fn two_rects(app: &mut App) -> (tracedraw_core::ShapeId, tracedraw_core::ShapeId) {
        let a = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                radius: 0.0,
                corners: None,
            })
            .unwrap();
        let b = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(30.0, 0.0, 50.0, 20.0),
                radius: 0.0,
                corners: None,
            })
            .unwrap();
        let yellow = Color::rgb8(255, 255, 0);
        for (id, c, w) in [(a, BLUE, 1.0), (b, yellow, 3.0)] {
            app.run(Command::SetStroke {
                shapes: vec![id],
                stroke: Some(Stroke {
                    color: c,
                    width: w,
                    ..Stroke::default()
                }),
            });
        }
        app.select(vec![a, b]);
        (a, b)
    }

    fn stroke_of(app: &App, id: tracedraw_core::ShapeId) -> Stroke {
        app.doc().find_shape(id).unwrap().stroke.clone().unwrap()
    }

    /// Reverse on the Interactive Fill bar turns each selected gradient
    /// round on its own (#4274): blue to white becomes white to blue,
    /// red to black black to red; an object without a gradient stays as
    /// it is; one undo step puts all back.
    #[test]
    fn reverse_turns_each_selected_gradient_round() {
        let mut app = App::headless();
        let (a, b) = two_rects(&mut app);
        let red = Color::rgb8(255, 0, 0);
        app.run(Command::SetFill {
            shapes: vec![a],
            fill: Fill::linear(BLUE, Color::WHITE, 0.0),
        });
        app.run(Command::SetFill {
            shapes: vec![b],
            fill: Fill::linear(red, Color::BLACK, 0.0),
        });
        let c = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(60.0, 0.0, 80.0, 20.0),
                radius: 0.0,
                corners: None,
            })
            .unwrap();
        let plain = app.doc().find_shape(c).unwrap().fill.clone();
        app.select(vec![a, b, c]);
        assert_eq!(app.reverse_selection_gradients(), 2);
        let ends = |app: &App, id| match &app.doc().find_shape(id).unwrap().fill {
            Fill::Fountain(f) => (f.stops[0].color, f.stops[f.stops.len() - 1].color),
            other => panic!("{other:?}"),
        };
        assert_eq!(ends(&app, a), (Color::WHITE, BLUE));
        assert_eq!(ends(&app, b), (Color::BLACK, red));
        assert_eq!(app.doc().find_shape(c).unwrap().fill, plain);
        assert_eq!(app.engine.undo_label(), Some("Reverse Gradient"));
        app.undo();
        assert_eq!(ends(&app, a), (BLUE, Color::WHITE));
        assert_eq!(ends(&app, b), (red, Color::BLACK));
    }

    #[test]
    fn a_width_change_keeps_each_outline_colour() {
        let mut app = App::headless();
        let (a, b) = two_rects(&mut app);
        let mix = app.selection_stroke_mix();
        assert!(mix.has(StrokeField::Paint) && mix.has(StrokeField::Width));
        let old = Some(stroke_of(&app, a));
        let mut new = old.clone();
        new.as_mut().unwrap().width = 2.0;
        app.patch_selection_stroke(&old, &new, &[]);
        assert_eq!(app.engine.undo_label(), Some("Outline"));
        assert_eq!(stroke_of(&app, a).color, BLUE);
        assert_eq!(stroke_of(&app, b).color, Color::rgb8(255, 255, 0));
        assert_eq!(stroke_of(&app, a).width, 2.0);
        assert_eq!(stroke_of(&app, b).width, 2.0);
        assert!(!app.selection_stroke_mix().has(StrokeField::Width));
        // One undo step takes both back.
        let _ = app.engine.undo();
        assert_eq!(stroke_of(&app, a).width, 1.0);
        assert_eq!(stroke_of(&app, b).width, 3.0);
    }

    /// What the bars show of the selection is worked out once and kept
    /// with it (50,000 selected objects took a fifth of a second a
    /// frame), and worked out anew when the selection, the drawing or an
    /// undo changes it.
    #[test]
    fn kept_selection_answers_follow_changes() {
        let mut app = App::headless();
        let (a, b) = two_rects(&mut app);
        let more: Vec<_> = (0..10).map(|_| two_rects(&mut app).0).collect();
        app.select(vec![a]);
        assert!(!app.selection_stroke_mix().has(StrokeField::Width));
        app.select(vec![a, b]);
        assert!(app.selection_stroke_mix().has(StrokeField::Width));
        app.select(more.clone());
        assert!(!app.selection_stroke_mix().has(StrokeField::Width));
        let mut all = more.clone();
        all.push(b);
        app.select(all);
        assert!(app.selection_stroke_mix().has(StrokeField::Width));
        assert!(app.selection_stroke_mix().has(StrokeField::Width));
        let old = Some(stroke_of(&app, b));
        let mut new = old.clone();
        new.as_mut().unwrap().width = 1.0;
        app.patch_selection_stroke(&old, &new, &[StrokeField::Width]);
        assert!(!app.selection_stroke_mix().has(StrokeField::Width));
        let _ = app.engine.undo();
        assert!(app.selection_stroke_mix().has(StrokeField::Width));
        assert_eq!(app.selection_overprint(true), Some(false));
    }

    /// Every outline attribute the panel edits changes only itself: the
    /// other object keeps its own colour and width, and the step undoes
    /// in one go.
    #[test]
    fn each_outline_attribute_changes_alone() {
        use tracedraw_core::{Arrowhead, LineCap, LineJoin};
        type Edit = fn(&mut Stroke);
        let edits: [(StrokeField, Edit); 9] = [
            (StrokeField::Cap, |s| s.cap = LineCap::Round),
            (StrokeField::Join, |s| s.join = LineJoin::Bevel),
            (StrokeField::Dash, |s| s.dash = vec![4.0, 2.0]),
            (StrokeField::StartArrow, |s| {
                s.start_arrow = Arrowhead::ALL[1].clone()
            }),
            (StrokeField::EndArrow, |s| {
                s.end_arrow = Arrowhead::ALL[1].clone()
            }),
            (StrokeField::BehindFill, |s| s.behind_fill = !s.behind_fill),
            (StrokeField::ScaleWithObject, |s| {
                s.scale_with_object = !s.scale_with_object
            }),
            (StrokeField::Stretch, |s| s.stretch = 0.4),
            (StrokeField::NibAngle, |s| s.nib_angle = 30.0),
        ];
        for (field, edit) in edits {
            let mut app = App::headless();
            let (a, b) = two_rects(&mut app);
            let old = Some(stroke_of(&app, a));
            let mut new = old.clone();
            edit(new.as_mut().unwrap());
            app.patch_selection_stroke(&old, &new, &[]);
            let (sa, sb) = (stroke_of(&app, a), stroke_of(&app, b));
            assert!(field.same(&sa, new.as_ref().unwrap()), "{field:?}");
            assert!(field.same(&sb, new.as_ref().unwrap()), "{field:?}");
            assert_eq!((sa.color, sa.width), (BLUE, 1.0), "{field:?}");
            assert_eq!(
                (sb.color, sb.width),
                (Color::rgb8(255, 255, 0), 3.0),
                "{field:?}"
            );
            let _ = app.engine.undo();
            assert!(!field.same(&stroke_of(&app, b), new.as_ref().unwrap()));
        }
    }

    /// The property bar's width box and the palette's outline colour
    /// change only their own value, also inside a group.
    #[test]
    fn the_property_bar_width_and_colour_keep_the_rest() {
        let mut app = App::headless();
        let (a, b) = two_rects(&mut app);
        app.apply_outline_width(2.5);
        assert_eq!(stroke_of(&app, a).color, BLUE);
        assert_eq!(stroke_of(&app, b).color, Color::rgb8(255, 255, 0));
        assert_eq!(stroke_of(&app, b).width, 2.5);
        let _ = app.engine.undo();
        app.apply_outline_color(Some(Color::rgb8(255, 0, 0)));
        assert_eq!(stroke_of(&app, a).width, 1.0);
        assert_eq!(stroke_of(&app, b).width, 3.0);
        assert_eq!(stroke_of(&app, a).color, Color::rgb8(255, 0, 0));
        let _ = app.engine.undo();
        // A group: the objects in it keep their own colours.
        app.group_selection();
        assert_eq!(app.selection.len(), 1);
        app.apply_outline_width(0.75);
        assert_eq!(stroke_of(&app, a).color, BLUE);
        assert_eq!(stroke_of(&app, b).color, Color::rgb8(255, 255, 0));
        assert_eq!(stroke_of(&app, a).width, 0.75);
        assert_eq!(stroke_of(&app, b).width, 0.75);
        let mix = app.selection_stroke_mix();
        assert!(mix.has(StrokeField::Paint) && !mix.has(StrokeField::Width));
    }

    #[test]
    fn a_colour_change_keeps_each_outline_width() {
        let mut app = App::headless();
        let (a, b) = two_rects(&mut app);
        let old = Some(stroke_of(&app, a));
        let mut new = old.clone();
        new.as_mut().unwrap().color = Color::rgb8(255, 0, 0);
        app.patch_selection_stroke(&old, &new, &[]);
        assert_eq!(stroke_of(&app, a).width, 1.0);
        assert_eq!(stroke_of(&app, b).width, 3.0);
        assert_eq!(stroke_of(&app, b).color, Color::rgb8(255, 0, 0));
    }

    #[test]
    fn a_value_typed_into_a_mixed_field_applies_to_all() {
        let mut app = App::headless();
        let (a, b) = two_rects(&mut app);
        // The first object's width typed again: nothing differs from what
        // was shown, but the field was mixed, so every object takes it.
        let old = Some(stroke_of(&app, a));
        app.patch_selection_stroke(&old, &old.clone(), &[StrokeField::Width]);
        assert_eq!(stroke_of(&app, b).width, 1.0);
        assert_eq!(stroke_of(&app, b).color, Color::rgb8(255, 255, 0));
    }

    #[test]
    fn fills_change_one_setting_at_a_time() {
        let mut app = App::headless();
        let (a, b) = two_rects(&mut app);
        let ga = Fill::linear(Color::BLACK, Color::WHITE, 0.0);
        let gb = Fill::linear(Color::rgb8(255, 0, 0), BLUE, 45.0);
        app.run(Command::SetFill {
            shapes: vec![a],
            fill: ga.clone(),
        });
        app.run(Command::SetFill {
            shapes: vec![b],
            fill: gb,
        });
        let mix = app.selection_fill_mix();
        assert!(!mix.kind && mix.has(FillField::Angle) && mix.has(FillField::StartColor));
        let mut new = ga.clone();
        if let Fill::Fountain(f) = &mut new {
            f.edge_pad = 0.25;
        }
        app.patch_selection_fill(&ga, &new, &[]);
        let Fill::Fountain(fb) = app.doc().find_shape(b).unwrap().fill.clone() else {
            panic!("b keeps a gradient");
        };
        assert_eq!(fb.edge_pad, 0.25);
        assert_eq!(fb.angle, 45.0);
        assert_eq!(fb.stops[0].color, Color::rgb8(255, 0, 0));
        // A uniform colour goes to both and keeps their outlines.
        let red = Fill::Solid(Color::rgb8(255, 0, 0));
        app.patch_selection_fill(&ga, &red, &[]);
        for id in [a, b] {
            assert_eq!(app.doc().find_shape(id).unwrap().fill, red);
        }
        assert_eq!(stroke_of(&app, b).width, 3.0);
        // Uniform colours that differ show as mixed.
        app.run(Command::SetFill {
            shapes: vec![b],
            fill: Fill::Solid(BLUE),
        });
        let mix = app.selection_fill_mix();
        assert!(!mix.kind && mix.has(FillField::All));
    }

    /// Pointing at a merge mode in the list shows it on the selection
    /// without a step in the history; pointing away, or the list closing,
    /// puts the mode back (#4469).
    #[test]
    fn a_merge_mode_previews_without_a_history_step() {
        let mut app = App::headless();
        let (a, _b) = two_rects(&mut app);
        app.select(vec![a]);
        app.run(Command::SetEffects {
            shape: a,
            effects: vec![Effect::Transparency {
                mask: Fill::Solid(Color::BLACK),
                merge: MergeMode::Normal,
                target: 0,
            }],
        });
        let steps = app.engine.undo_label();
        let list = egui::Id::new("list");
        app.preview_merge(list, Some(MergeMode::Multiply));
        assert_eq!(app.selection_transparency()[0].merge, MergeMode::Multiply);
        app.preview_merge(list, Some(MergeMode::Add));
        assert_eq!(app.selection_transparency()[0].merge, MergeMode::Add);
        // Another list closing leaves this preview alone.
        app.preview_merge(egui::Id::new("other"), None);
        assert_eq!(app.selection_transparency()[0].merge, MergeMode::Add);
        app.preview_merge(list, None);
        assert_eq!(app.selection_transparency()[0].merge, MergeMode::Normal);
        assert_eq!(app.engine.undo_label(), steps, "no step");
        assert!(!app.engine.in_preview());
    }

    /// #5181: previewing a merge mode on an object with no transparency
    /// gave it Uniform for the preview, the bar showed Uniform, grew and
    /// moved the list out from under the pointer, and the preview went on
    /// and off. The bar keeps showing what the object had until the
    /// preview ends.
    #[test]
    fn a_merge_mode_preview_leaves_the_bar_as_it_was() {
        let mut app = App::headless();
        let (a, _b) = two_rects(&mut app);
        app.select(vec![a]);
        let (_, kind, _, _) = crate::ui::toolbar::transparency_state(&app);
        assert_eq!(kind, Some(0), "no transparency");
        let list = egui::Id::new("list");
        app.preview_merge(list, Some(MergeMode::Add));
        assert!(app.live_merge.is_some(), "previewed");
        assert_eq!(app.selection_transparency()[0].merge, MergeMode::Add);
        let (set, kind, _, _) = crate::ui::toolbar::transparency_state(&app);
        assert_eq!(kind, Some(0), "the bar still shows no transparency");
        assert_eq!(set.merge, MergeMode::Normal);
        app.preview_merge(list, None);
        assert!(app.live_merge_was.is_none());
        let (_, kind, _, _) = crate::ui::toolbar::transparency_state(&app);
        assert_eq!(kind, Some(0));
    }

    #[test]
    fn transparency_changes_one_setting_at_a_time() {
        let mut app = App::headless();
        let (a, b) = two_rects(&mut app);
        // a: uniform 30 %; b: a fountain mask with Multiply.
        app.run(Command::SetOpacity {
            shapes: vec![a],
            opacity: 0.7,
        });
        let mask = Fill::linear(Color::WHITE, Color::BLACK, 30.0);
        app.run(Command::SetEffects {
            shape: b,
            effects: vec![Effect::Transparency {
                mask: mask.clone(),
                merge: MergeMode::Multiply,
                target: 0,
            }],
        });
        let ts = app.selection_transparency();
        assert_eq!((ts[0].kind, ts[1].kind), (1, 2));
        assert!(transparency_mixed(&ts).contains(&TransparencyField::Kind));
        // Changing the merge mode leaves a's uniform amount and b's mask.
        let settings = TransparencySettings {
            merge: MergeMode::Add,
            ..Default::default()
        };
        app.patch_transparency(&settings, &[TransparencyField::Merge]);
        let ts = app.selection_transparency();
        assert_eq!(ts[0].kind, 1);
        assert!((ts[0].amount - 30.0).abs() < 1e-9);
        assert_eq!(ts[1].mask, Some(mask));
        assert_eq!(ts[1].merge, MergeMode::Add);
        assert_eq!(ts[1].target, 0);
        // An amount makes both uniform at that amount.
        let settings = TransparencySettings {
            amount: 60.0,
            ..Default::default()
        };
        app.patch_transparency(&settings, &[TransparencyField::Amount]);
        let ts = app.selection_transparency();
        assert!(ts
            .iter()
            .all(|t| t.kind == 1 && (t.amount - 60.0).abs() < 1e-9));
        assert!(transparency_mixed(&ts).is_empty());
    }

    /// A whole mask, the stops of a gradient mask and the two greys of a
    /// two-colour pattern or texture mask each patch only that part; a
    /// run of stop changes is one undo step (#1439, #1203).
    #[test]
    fn masks_stops_and_greys_patch_their_part() {
        use tracedraw_core::style::{Pattern, Stop};
        let mut app = App::headless();
        let (a, b) = two_rects(&mut app);
        app.select(vec![a, b]);
        // A whole mask: a two-colour pattern on both.
        let pattern = TransparencySettings::default_mask(2, 0.0);
        let settings = TransparencySettings {
            kind: 2,
            mask: pattern.clone(),
            ..Default::default()
        };
        app.patch_transparency(&settings, &[TransparencyField::Mask]);
        let ts = app.selection_transparency();
        assert!(ts
            .iter()
            .all(|t| t.kind == 3 && t.mask == Some(pattern.clone())));
        // The greys: only front and back change, the tile stays.
        let mut grey = settings.clone();
        if let Fill::Pattern(Pattern::TwoColor { front, back, .. }) = &mut grey.mask {
            *front = Color::Gray { v: 0.25 };
            *back = Color::Gray { v: 0.75 };
        }
        app.patch_transparency(&grey, &[TransparencyField::MaskColors]);
        let ts = app.selection_transparency();
        assert_eq!(
            ts[0].mask.as_ref().and_then(mask_colors),
            Some((Color::Gray { v: 0.25 }, Color::Gray { v: 0.75 }))
        );
        // Stops: a gradient mask takes the new stops and keeps its angle.
        app.select(vec![a]);
        let mut fountain = Fill::linear(Color::WHITE, Color::BLACK, 30.0);
        let settings = TransparencySettings {
            kind: 1,
            mask: fountain.clone(),
            ..Default::default()
        };
        app.patch_transparency(&settings, &[TransparencyField::Mask]);
        let steps = app.engine.history_labels().0.len();
        for v in [0.9, 0.8, 0.7] {
            if let Fill::Fountain(f) = &mut fountain {
                f.angle = 0.0;
                f.stops = vec![
                    Stop::new(0.0, Color::Gray { v }),
                    Stop::new(0.4, Color::Gray { v: 0.5 }),
                    Stop::new(1.0, Color::BLACK),
                ];
            }
            let s = TransparencySettings {
                kind: 1,
                mask: fountain.clone(),
                ..Default::default()
            };
            app.patch_transparency(&s, &[TransparencyField::MaskStops]);
        }
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        let ts = app.selection_transparency();
        let Some(Fill::Fountain(f)) = &ts[0].mask else {
            panic!("a gradient mask");
        };
        assert_eq!(f.stops.len(), 3);
        assert_eq!(f.stops[0].color, Color::Gray { v: 0.7 });
        assert!((f.angle - 30.0).abs() < 1e-9);
        // The greys leave a gradient mask alone.
        app.patch_transparency(&grey, &[TransparencyField::MaskColors]);
        assert_eq!(app.selection_transparency()[0].mask, ts[0].mask);
    }

    #[test]
    fn corner_values_that_differ_are_found() {
        let mut app = App::headless();
        let (a, b) = two_rects(&mut app);
        assert_eq!(app.selection_corner_mix().unwrap().1, [false; 6]);
        app.select(vec![a]);
        crate::ui::propbar::edit_corners(&mut app, crate::ui::propbar::CornerEdit::Size(0, 2.0));
        app.select(vec![a, b]);
        let (_, mix) = app.selection_corner_mix().unwrap();
        assert!(mix[1] && !mix[0] && !mix[5]);
    }
}

#[cfg(test)]
mod picture_tests {
    use crate::app::App;
    use crate::effects_ui::TransparencySettings;
    use crate::mixed::TransparencyField as F;
    use tracedraw_core::document::ShapeKind;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::live::MergeMode;
    use tracedraw_core::{Color, Command, Fill};

    /// #3565: a picture (PNG or JPEG) over a red square takes the
    /// Properties docker's uniform transparency and its merge mode.
    #[test]
    fn a_picture_takes_transparency_and_merge_mode() {
        let mut app = App::headless();
        let r = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 200.0, 200.0),
                radius: 0.0,
                corners: None,
            })
            .unwrap();
        let red = Fill::Solid(Color::rgb8(255, 0, 0));
        app.run(Command::SetFill {
            shapes: vec![r],
            fill: red,
        });
        let dir = std::env::temp_dir().join(format!("td-3565-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for ext in ["png", "jpg"] {
            let path = dir.join(format!("blue.{ext}"));
            image::RgbImage::from_pixel(100, 100, image::Rgb([0, 0, 255]))
                .save(&path)
                .unwrap();
            app.import_bitmap(&path);
            let id = app.selection[0];
            let b = app.doc().find_shape(id).unwrap().bounds();
            let middle = |app: &App| {
                let page = app.doc().pages[0].id;
                let img = tracedraw_render::render_page_image(app.doc(), page, 25.4).unwrap();
                let y = img.height() as f64 - b.center().y;
                let c = img
                    .pixel(b.center().x as u32, y as u32)
                    .unwrap()
                    .demultiply();
                (c.red(), c.blue())
            };
            assert!(middle(&app).0 < 5, "{ext}: the picture hides the red");
            let mut set = TransparencySettings::default();
            set.set_kind(0);
            app.patch_transparency(&set, &[F::Kind]);
            let (r, b2) = middle(&app);
            assert!(
                (120..=135).contains(&r) && (120..=135).contains(&b2),
                "{ext}: half"
            );
            set.merge = MergeMode::Multiply;
            app.patch_transparency(&set, &[F::Merge]);
            let (r, b2) = middle(&app);
            assert!(
                (120..=135).contains(&r) && b2 < 5,
                "{ext}: blue times red is black"
            );
            app.run(Command::DeleteShapes { shapes: vec![id] });
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod merge_tests {
    use super::*;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::Color;

    /// A merge mode picked on the bar mixes the object with what is
    /// beneath (#3581): picked on an object with no transparency it
    /// applies at once, and picked before the kind it is kept when the
    /// kind is chosen.
    #[test]
    fn a_merge_mode_picked_first_or_alone_mixes_the_object() {
        let mut app = App::headless();
        let rect = |app: &mut App, r: Rect, c: Color| {
            let id = app
                .new_shape(ShapeKind::Rect {
                    rect: r,
                    radius: 0.0,
                    corners: None,
                })
                .unwrap();
            app.run(Command::SetFill {
                shapes: vec![id],
                fill: Fill::Solid(c),
            });
            app.run(Command::SetStroke {
                shapes: vec![id],
                stroke: None,
            });
            id
        };
        rect(
            &mut app,
            Rect::new(10.0, 10.0, 60.0, 60.0),
            Color::rgb8(40, 120, 220),
        );
        let top = rect(
            &mut app,
            Rect::new(20.0, 20.0, 50.0, 50.0),
            Color::rgb8(240, 200, 40),
        );
        let page = app.page;
        let middle = |app: &App| {
            let pm = tracedraw_render::render_page_image(app.doc(), page, 25.4).unwrap();
            let at = |y| pm.pixel(35, y).unwrap().demultiply();
            let p = if at(35).red() == 255 && at(35).blue() == 255 {
                at(pm.height() - 35)
            } else {
                at(35)
            };
            (p.red(), p.green(), p.blue())
        };
        assert_eq!(middle(&app), (240, 200, 40));
        app.select(vec![top]);
        // Multiply alone: the object multiplies with the blue beneath.
        let mut set = app.transparency_default.clone();
        set.merge = MergeMode::Multiply;
        app.patch_transparency(&set, &[TransparencyField::Merge]);
        let (r, g, b) = middle(&app);
        assert!(
            r < 60 && (88..=100).contains(&g) && b < 50,
            "{:?}",
            (r, g, b)
        );
        let t = ShapeTransparency::of(app.doc().find_shape(top).unwrap());
        assert_eq!((t.kind, t.amount, t.merge), (1, 0.0, MergeMode::Multiply));
        // Normal again: the object as it was.
        set.merge = MergeMode::Normal;
        app.patch_transparency(&set, &[TransparencyField::Merge]);
        assert_eq!(middle(&app), (240, 200, 40));
        // Picked before the kind: an object with none takes it with the
        // kind.
        let other = rect(&mut app, Rect::new(70.0, 10.0, 90.0, 30.0), Color::WHITE);
        app.select(vec![other]);
        set.merge = MergeMode::Difference;
        set.kind = 1;
        app.patch_transparency(&set, &[TransparencyField::Kind]);
        let t = ShapeTransparency::of(app.doc().find_shape(other).unwrap());
        assert_eq!((t.kind, t.merge), (2, MergeMode::Difference));
    }

    /// #5537: Multiply picked on one object's uniform transparency no
    /// longer comes with the next object's new transparency; that starts
    /// Normal. Picked with nothing selected, it is kept for the next one.
    #[test]
    fn a_new_transparency_starts_normal_after_another_objects_merge() {
        let mut app = App::headless();
        let square = |app: &mut App, x: f64| {
            app.new_shape(ShapeKind::Rect {
                rect: Rect::new(x, 10.0, x + 20.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .unwrap()
        };
        let (a, b, c) = (square(&mut app, 10.0), square(&mut app, 40.0), square(&mut app, 70.0));
        // Through the bar, as a click there does it: uniform, then Multiply.
        let bar = |app: &mut App, f: TransparencyField, edit: &dyn Fn(&mut TransparencySettings)| {
            let (mut set, _, _, has) = crate::ui::toolbar::transparency_state(app);
            edit(&mut set);
            app.remember_transparency(&set, has);
            if has {
                app.patch_transparency(&set, &[f]);
            }
        };
        app.select(vec![a]);
        bar(&mut app, TransparencyField::Kind, &|s| s.set_kind(0));
        bar(&mut app, TransparencyField::Merge, &|s| s.merge = MergeMode::Multiply);
        let t = ShapeTransparency::of(app.doc().find_shape(a).unwrap());
        assert_eq!((t.kind, t.merge), (1, MergeMode::Multiply));
        // Another object: the bar shows Normal, and its transparency is so.
        app.select(vec![b]);
        assert_eq!(crate::ui::toolbar::transparency_state(&app).0.merge, MergeMode::Normal);
        bar(&mut app, TransparencyField::Kind, &|s| s.set_kind(0));
        let t = ShapeTransparency::of(app.doc().find_shape(b).unwrap());
        assert_eq!((t.kind, t.merge), (1, MergeMode::Normal));
        // The Transparency tool's uniform way does the same.
        app.select(vec![c]);
        app.tool_uniform_transparency();
        let t = ShapeTransparency::of(app.doc().find_shape(c).unwrap());
        assert_eq!((t.kind, t.merge), (1, MergeMode::Normal));
        // Chosen with nothing selected, it waits for the next object.
        app.select(vec![]);
        bar(&mut app, TransparencyField::Merge, &|s| s.merge = MergeMode::Screen);
        let d = square(&mut app, 100.0);
        app.select(vec![d]);
        bar(&mut app, TransparencyField::Kind, &|s| s.set_kind(0));
        let t = ShapeTransparency::of(app.doc().find_shape(d).unwrap());
        assert_eq!((t.kind, t.merge), (1, MergeMode::Screen));
    }
}
