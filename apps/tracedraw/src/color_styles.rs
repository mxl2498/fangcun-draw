//! The Color Styles docker's work (#778): styles and harmonies (styles
//! grouped to change together) made, swapped, merged, sorted, recoloured
//! and shaded. Each change is worked out here as the new list of styles
//! and the colour pairs the drawing follows (objects using a style's old
//! colour take its new one), then run as one undo step
//! (`App::change_color_styles`). See `docs/behavior/color-styles.md`.

use crate::app::App;
use tracedraw_core::{Color, Fill};
use tracedraw_core::{ColorStyle, Command};

/// A change: the styles after it and the colours the objects follow.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Change {
    pub styles: Vec<ColorStyle>,
    pub pairs: Vec<(Color, Color)>,
}

/// The harmonies, in the order their first style comes.
pub fn harmonies(styles: &[ColorStyle]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in styles {
        if let Some(h) = &s.harmony {
            if !out.contains(h) {
                out.push(h.clone());
            }
        }
    }
    out
}

/// The places of a harmony's styles.
pub fn members(styles: &[ColorStyle], harmony: &str) -> Vec<usize> {
    styles
        .iter()
        .enumerate()
        .filter(|(_, s)| s.harmony.as_deref() == Some(harmony))
        .map(|(i, _)| i)
        .collect()
}

/// A name `prefix N` none of `taken` has, N from 1.
pub fn fresh_name(prefix: &str, taken: &[String]) -> String {
    (1..)
        .map(|n| format!("{prefix} {n}"))
        .find(|n| !taken.contains(n))
        .unwrap_or_default()
}

/// The style names in use.
fn names(styles: &[ColorStyle]) -> Vec<String> {
    styles.iter().map(|s| s.name.clone()).collect()
}

/// Swap two styles' colours: the objects of each take the other's.
pub fn swap(styles: &[ColorStyle], a: usize, b: usize) -> Option<Change> {
    if a == b || a >= styles.len() || b >= styles.len() {
        return None;
    }
    let mut st = styles.to_vec();
    let (ca, cb) = (st[a].color, st[b].color);
    st[a].color = cb;
    st[b].color = ca;
    Some(Change {
        styles: st,
        pairs: vec![(ca, cb), (cb, ca)],
    })
}

/// Merge styles into the first of `picked`: the others go, and their
/// objects take its colour.
pub fn merge(styles: &[ColorStyle], picked: &[usize]) -> Option<Change> {
    let mut picked: Vec<usize> = picked
        .iter()
        .copied()
        .filter(|&i| i < styles.len())
        .collect();
    picked.dedup();
    let (&keep, rest) = picked.split_first()?;
    if rest.is_empty() {
        return None;
    }
    let to = styles[keep].color;
    let pairs = rest.iter().map(|&i| (styles[i].color, to)).collect();
    let st = styles
        .iter()
        .enumerate()
        .filter(|(i, _)| !rest.contains(i))
        .map(|(_, s)| s.clone())
        .collect();
    Some(Change { styles: st, pairs })
}

/// Delete styles; the objects keep their colour.
pub fn delete(styles: &[ColorStyle], picked: &[usize]) -> Change {
    Change {
        styles: styles
            .iter()
            .enumerate()
            .filter(|(i, _)| !picked.contains(i))
            .map(|(_, s)| s.clone())
            .collect(),
        pairs: Vec::new(),
    }
}

/// Put styles into a new harmony named `name`.
pub fn group(styles: &[ColorStyle], picked: &[usize], name: &str) -> Change {
    let mut st = styles.to_vec();
    for &i in picked {
        if let Some(s) = st.get_mut(i) {
            s.harmony = Some(name.to_string());
        }
    }
    // The harmony's styles side by side, where its first one was.
    if let Some(&first) = picked.iter().min() {
        let (mut inside, mut outside): (Vec<_>, Vec<_>) = (Vec::new(), Vec::new());
        for (i, s) in st.into_iter().enumerate() {
            if picked.contains(&i) {
                inside.push(s);
            } else {
                outside.push((i, s));
            }
        }
        let at = outside.iter().take_while(|(i, _)| *i < first).count();
        let mut out: Vec<ColorStyle> = outside.into_iter().map(|(_, s)| s).collect();
        for (k, s) in inside.into_iter().enumerate() {
            out.insert(at + k, s);
        }
        st = out;
    }
    Change {
        styles: st,
        pairs: Vec::new(),
    }
}

/// Take styles out of their harmony.
pub fn ungroup(styles: &[ColorStyle], picked: &[usize]) -> Change {
    let mut st = styles.to_vec();
    for &i in picked {
        if let Some(s) = st.get_mut(i) {
            s.harmony = None;
        }
    }
    Change {
        styles: st,
        pairs: Vec::new(),
    }
}

/// Change the colours of `picked` together: hue turned by `hue` degrees,
/// saturation and brightness moved by `sat` and `bright` (-1 to 1, each
/// colour keeping its place next to the others). The objects follow.
pub fn adjust(styles: &[ColorStyle], picked: &[usize], hue: f64, sat: f64, bright: f64) -> Change {
    let origin: Vec<Color> = picked.iter().filter_map(|&i| styles.get(i).map(|s| s.color)).collect();
    adjust_from(styles, picked, &origin, hue, sat, bright)
}

/// The picked styles turned and shifted from the colours they had when
/// the sliders started (`origin`, one per pick) by the whole amounts so
/// far: worked out from the start each time, never step on step, so a
/// slider dragged back gives the colours back exactly (#6023), and
/// colours pushed to the edge of saturation or brightness come back
/// apart when it is let off. A new colour that would be the same as
/// another style's is moved by a hair, so the objects of two styles
/// never fall together into one (#6024).
pub fn adjust_from(
    styles: &[ColorStyle],
    picked: &[usize],
    origin: &[Color],
    hue: f64,
    sat: f64,
    bright: f64,
) -> Change {
    let mut st = styles.to_vec();
    let mut pairs = Vec::new();
    let still = hue.rem_euclid(360.0) == 0.0 && sat == 0.0 && bright == 0.0;
    for (n, &i) in picked.iter().enumerate() {
        let Some(&first) = origin.get(n) else { continue };
        if i >= st.len() {
            continue;
        }
        let mut new = if still {
            first
        } else {
            let (h, sa, b) = first.to_hsb();
            in_model_of(first, Color::from_hsb((h + hue).rem_euclid(360.0), sa + sat, b + bright))
        };
        let mut k = 1;
        while st.iter().enumerate().any(|(j, s)| j != i && s.color == new) && k < 64 {
            new = apart(new, k);
            k += 1;
        }
        let old = st[i].color;
        if new != old {
            st[i].color = new;
            pairs.push((old, new));
        }
    }
    Change { styles: st, pairs }
}

/// A new harmony named after `name` (a free name) of `colors`, a style
/// each, every colour its own so no object takes two styles' looks.
pub fn new_harmony(styles: &[ColorStyle], name: &str, colors: Vec<Color>) -> Change {
    let taken = harmonies(styles);
    let name = if taken.iter().any(|t| t == name) {
        fresh_name(name, &taken)
    } else {
        name.to_string()
    };
    let mut st = styles.to_vec();
    for (k, c) in colors.into_iter().enumerate() {
        let mut c = c;
        let mut step = 1;
        while st.iter().any(|s| s.color == c) && step < 64 {
            c = apart(c, step);
            step += 1;
        }
        st.push(ColorStyle {
            name: format!("{name} {}", k + 1),
            color: c,
            harmony: Some(name.clone()),
        });
    }
    Change { styles: st, pairs: Vec::new() }
}

/// `c` a shade lighter (`round` odd) or darker (even), more each round.
fn shade_of(c: Color, round: usize) -> Color {
    let (h, s, b) = c.to_hsb();
    let d = 0.18 * round.div_ceil(2) as f64;
    let b = if round % 2 == 1 { b + (1.0 - b) * d } else { b * (1.0 - d).max(0.1) };
    in_model_of(c, Color::from_hsb(h, s, b))
}

/// `c` moved by a hair (`k` steps of 1/4096 on one component, toward
/// the middle), too little to see.
fn apart(c: Color, k: u32) -> Color {
    let d = k as f32 / 4096.0;
    let step = |v: f32| if v > 0.5 { v - d } else { v + d };
    match c {
        Color::Rgb { r, g, b } => Color::Rgb { r, g, b: step(b) },
        Color::Cmyk { c, m, y, k } => Color::Cmyk { c, m, y: step(y), k },
        Color::Gray { v } => Color::Gray { v: step(v) },
        other => {
            let [r, g, b] = other.to_rgb_f32();
            Color::Rgb { r, g, b: step(b) }
        }
    }
}

/// `c` in the colour model of `like` (CMYK styles stay CMYK).
fn in_model_of(like: Color, c: Color) -> Color {
    match like {
        Color::Cmyk { .. } => c.convert_to("CMYK"),
        Color::Gray { .. } => c.convert_to("Grayscale"),
        _ => c,
    }
}

/// A harmony rule given to several picked styles that are not one
/// harmony (#6117: with every style of New from document ticked, a rule
/// button left them as they were and added a harmony of near-black
/// colours made from the black base colour): they become a new harmony
/// named `name` with the rule, its base the most colourful of them (the
/// strongest and brightest), so their objects follow the rule's colours.
pub fn rule_on(styles: &[ColorStyle], picked: &[usize], name: &str, rule: crate::palette::Harmony) -> Change {
    let mut picked: Vec<usize> = picked.iter().copied().filter(|&i| i < styles.len()).collect();
    picked.sort_unstable();
    picked.dedup();
    let taken = harmonies(styles);
    let name = if taken.iter().any(|t| t == name) {
        fresh_name(name, &taken)
    } else {
        name.to_string()
    };
    let colourful = |i: usize| {
        let (_, s, b) = styles[i].color.to_hsb();
        s * b
    };
    let base = picked
        .iter()
        .copied()
        .fold(None::<usize>, |best, i| match best {
            Some(b) if colourful(b) >= colourful(i) => Some(b),
            _ => Some(i),
        });
    let mut st = group(styles, &picked, &name).styles;
    if let Some(base) = base {
        let at = members(&st, &name);
        let from = at.iter().copied().find(|&j| st[j].name == styles[base].name && st[j].color == styles[base].color);
        if let (Some(&first), Some(from)) = (at.first(), from) {
            let s = st.remove(from);
            st.insert(first, s);
        }
    }
    set_rule(&st, &name, rule)
}

/// Give a harmony another rule: its colours worked out again from its
/// first one (the base), a style for each colour of the rule, the
/// styles it had first keeping their names. The objects of a style kept
/// follow its new colour.
pub fn set_rule(styles: &[ColorStyle], harmony: &str, rule: crate::palette::Harmony) -> Change {
    let at = members(styles, harmony);
    let Some(&first) = at.first() else {
        return Change {
            styles: styles.to_vec(),
            pairs: Vec::new(),
        };
    };
    let base = styles[first].color;
    let colors: Vec<Color> = rule
        .colors(base)
        .into_iter()
        .map(|c| in_model_of(base, c))
        .collect();
    // The base first, then the rule's others in order.
    let mut ordered = vec![base];
    ordered.extend(colors.into_iter().filter(|c| *c != base));
    // Styles past the rule's count stay in the harmony (#6024): each
    // takes a slot of the rule in turn, a shade lighter or darker than
    // the slot's colour, so no two fall together into one.
    let slots = ordered.len();
    for k in slots..at.len() {
        ordered.push(shade_of(ordered[k % slots], k / slots));
    }
    let mut pairs = Vec::new();
    let mut taken = names(styles);
    let mut made: Vec<ColorStyle> = Vec::new();
    let others: Vec<Color> = styles
        .iter()
        .enumerate()
        .filter(|(i, _)| !at.contains(i))
        .map(|(_, s)| s.color)
        .collect();
    for (k, c) in ordered.into_iter().enumerate() {
        let mut c = c;
        let mut step = 1;
        while k > 0 && (others.contains(&c) || made.iter().any(|m| m.color == c)) && step < 64 {
            c = apart(c, step);
            step += 1;
        }
        match at.get(k) {
            Some(&i) => {
                let mut s = styles[i].clone();
                if s.color != c {
                    pairs.push((s.color, c));
                }
                s.color = c;
                made.push(s);
            }
            None => {
                let name = fresh_name(harmony, &taken);
                taken.push(name.clone());
                made.push(ColorStyle {
                    name,
                    color: c,
                    harmony: Some(harmony.to_string()),
                });
            }
        }
    }
    let mut st: Vec<ColorStyle> = Vec::new();
    for (i, s) in styles.iter().enumerate() {
        if i == first {
            st.append(&mut made);
        }
        if !at.contains(&i) {
            st.push(s.clone());
        }
    }
    Change { styles: st, pairs }
}

/// A gradient harmony from `base`: `steps` colours (2 to 20) from a
/// lighter to a darker shade of it, `spread` (0 to 1) how far apart the
/// ends are. Named `name 1`, `name 2`, ...
pub fn gradient(base: Color, steps: usize, spread: f64) -> Vec<Color> {
    let steps = steps.clamp(2, 20);
    let spread = spread.clamp(0.0, 1.0);
    let (h, s, b) = base.to_hsb();
    (0..steps)
        .map(|k| {
            // -1 (lightest) to 1 (darkest), the base in the middle.
            let t = 2.0 * k as f64 / (steps - 1) as f64 - 1.0;
            let c = if t < 0.0 {
                // Lighter: less saturation, more brightness.
                let u = -t * spread;
                Color::from_hsb(h, s * (1.0 - u), b + (1.0 - b) * u)
            } else {
                let u = t * spread;
                Color::from_hsb(h, s + (1.0 - s) * u * 0.3, b * (1.0 - u * 0.8))
            };
            in_model_of(base, c)
        })
        .collect()
}

/// Sort the styles: by name, or by hue (greys first, by brightness).
/// Harmonies stay together, in the place of their first style.
pub fn sort(styles: &[ColorStyle], by_hue: bool) -> Vec<ColorStyle> {
    let key = |s: &ColorStyle| -> (u8, i64, String) {
        let (h, sa, b) = s.color.to_hsb();
        if by_hue {
            if sa < 0.05 {
                (0, (b * 1000.0) as i64, s.name.to_lowercase())
            } else {
                (1, (h * 10.0) as i64, s.name.to_lowercase())
            }
        } else {
            (0, 0, s.name.to_lowercase())
        }
    };
    let mut loose: Vec<ColorStyle> = styles
        .iter()
        .filter(|s| s.harmony.is_none())
        .cloned()
        .collect();
    loose.sort_by_key(key);
    let mut out = loose;
    for h in harmonies(styles) {
        let mut inside: Vec<ColorStyle> = styles
            .iter()
            .filter(|s| s.harmony.as_deref() == Some(h.as_str()))
            .cloned()
            .collect();
        inside.sort_by_key(key);
        out.extend(inside);
    }
    out
}

/// Styles in another colour model (`"CMYK"` or `"RGB"`); the objects
/// follow. Spot colours stay.
pub fn convert(styles: &[ColorStyle], picked: &[usize], model: &str) -> Change {
    let mut st = styles.to_vec();
    let mut pairs = Vec::new();
    for &i in picked {
        let Some(s) = st.get_mut(i) else { continue };
        if matches!(s.color, Color::Spot { .. } | Color::Registration) {
            continue;
        }
        let new = s.color.convert_to(model);
        if new != s.color {
            pairs.push((s.color, new));
            s.color = new;
        }
    }
    Change { styles: st, pairs }
}

/// Every colour the drawing's objects use (fills of one colour, the
/// stops of gradients, outlines), each once, in the order met.
pub fn document_colors(doc: &tracedraw_core::Document) -> Vec<Color> {
    shapes_colors(doc.all_layers().flat_map(|l| l.shapes.iter()))
}

/// Every colour `shapes` use, the objects inside groups and other
/// objects included (fills of one colour, the stops of gradients,
/// outlines), each once, in the order met.
pub fn shapes_colors<'a>(shapes: impl IntoIterator<Item = &'a tracedraw_core::Shape>) -> Vec<Color> {
    let mut out: Vec<Color> = Vec::new();
    for s in shapes {
        let mut s = s.clone();
        let seen = std::cell::RefCell::new(Vec::new());
        tracedraw_core::color_convert::map_shape_colors(&mut s, &|c| {
            seen.borrow_mut().push(c);
            c
        });
        for c in seen.into_inner() {
            if !matches!(c, Color::Registration) && !out.contains(&c) {
                out.push(c);
            }
        }
    }
    out
}

/// The styles no object of the drawing uses.
pub fn unused(styles: &[ColorStyle], doc: &tracedraw_core::Document) -> Vec<usize> {
    let used = document_colors(doc);
    styles
        .iter()
        .enumerate()
        .filter(|(_, s)| !used.contains(&s.color))
        .map(|(i, _)| i)
        .collect()
}

/// Whether `s` (or what it holds) uses colour `c` as its fill or outline.
fn uses(s: &tracedraw_core::Shape, c: Color) -> bool {
    let mut s = s.clone();
    let hit = std::cell::Cell::new(false);
    tracedraw_core::color_convert::map_shape_colors(&mut s, &|x| {
        if x == c {
            hit.set(true);
        }
        x
    });
    hit.get()
}

impl App {
    /// Run a change of the styles as one undo step, the drawing's
    /// objects following its colour pairs.
    pub fn change_color_styles(&mut self, change: Change) {
        if change.styles == self.doc().color_styles && change.pairs.is_empty() {
            return;
        }
        let mut cmds = vec![Command::SetColorStyles {
            styles: change.styles,
        }];
        if !change.pairs.is_empty() {
            cmds.push(Command::ReplaceColors {
                pairs: change.pairs,
                shapes: Vec::new(),
                parts: Default::default(),
            });
        }
        let _ = self.engine.run_batch("Color Styles", &cmds);
        let n = self.doc().color_styles.len();
        self.color_styles_sel.retain(|&i| i < n);
    }

    /// The objects of the active page using any of the picked styles'
    /// colours, selected. Returns how many.
    pub fn select_color_style_objects(&mut self, picked: &[usize]) -> usize {
        let colors: Vec<Color> = picked
            .iter()
            .filter_map(|&i| self.doc().color_styles.get(i).map(|s| s.color))
            .collect();
        let page = self.page_index();
        let ids: Vec<tracedraw_core::ShapeId> = self
            .doc()
            .pages
            .get(page)
            .into_iter()
            .flat_map(|p| p.layers.iter())
            .filter(|l| l.visible && !l.locked)
            .flat_map(|l| l.shapes.iter())
            .filter(|s| colors.iter().any(|&c| uses(s, c)))
            .map(|s| s.id)
            .collect();
        let n = ids.len();
        self.select(ids);
        n
    }

    /// New styles of every colour the drawing uses that has none yet.
    /// Returns how many.
    pub fn color_styles_from_document(&mut self) -> usize {
        let colors = document_colors(self.doc());
        self.add_color_styles(&colors, false)
    }

    /// New styles of every colour the selected objects use (fills and
    /// outlines, the objects in selected groups too) that has none yet.
    /// Returns how many (#6020: only the fill of each selected object
    /// was looked at, so a selected group gave none).
    pub fn color_styles_from_selection(&mut self) -> usize {
        let shapes = self.selected_shapes();
        let colors = shapes_colors(shapes.iter());
        self.add_color_styles(&colors, false)
    }

    /// A gradient harmony from a style's colour; returns its name.
    pub fn add_color_gradient(&mut self, base: Color, steps: usize, spread: f64) -> String {
        let mut st = self.doc().color_styles.clone();
        let harmony = fresh_name(&crate::i18n::tr("docker.cs_gradient"), &harmonies(&st));
        let mut taken = names(&st);
        for c in gradient(base, steps, spread) {
            let name = fresh_name(&harmony, &taken);
            taken.push(name.clone());
            st.push(ColorStyle {
                name,
                color: c,
                harmony: Some(harmony.clone()),
            });
        }
        self.change_color_styles(Change {
            styles: st,
            pairs: Vec::new(),
        });
        harmony
    }

    /// Fill or outline the selection with a style.
    pub fn apply_color_style(&mut self, i: usize, outline: bool) {
        let Some(c) = self.doc().color_styles.get(i).map(|s| s.color) else {
            return;
        };
        if outline {
            self.apply_outline_color(Some(c));
        } else {
            self.apply_fill(Fill::Solid(c));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::Harmony;

    fn style(name: &str, c: Color, h: Option<&str>) -> ColorStyle {
        ColorStyle {
            name: name.into(),
            color: c,
            harmony: h.map(|s| s.to_string()),
        }
    }

    fn red() -> Color {
        Color::rgb8(255, 0, 0)
    }
    fn blue() -> Color {
        Color::rgb8(0, 0, 255)
    }
    fn green() -> Color {
        Color::rgb8(0, 160, 0)
    }

    #[test]
    fn swap_and_merge_say_what_the_objects_follow() {
        let st = vec![
            style("A", red(), None),
            style("B", blue(), None),
            style("C", green(), None),
        ];
        let c = swap(&st, 0, 1).expect("swap");
        assert_eq!(c.styles[0].color, blue());
        assert_eq!(c.styles[1].color, red());
        assert_eq!(c.pairs, vec![(red(), blue()), (blue(), red())]);
        assert!(swap(&st, 1, 1).is_none());

        let m = merge(&st, &[1, 0, 2]).expect("merge");
        assert_eq!(m.styles.len(), 1);
        assert_eq!(m.styles[0].name, "B");
        assert_eq!(m.pairs, vec![(red(), blue()), (green(), blue())]);
        assert!(merge(&st, &[2]).is_none());
    }

    #[test]
    fn grouping_keeps_a_harmony_together_and_adjusting_turns_it() {
        let st = vec![
            style("A", red(), None),
            style("B", blue(), None),
            style("C", green(), None),
        ];
        let g = group(&st, &[0, 2], "Harmony 1");
        let order: Vec<&str> = g.styles.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(order, ["A", "C", "B"]);
        assert_eq!(members(&g.styles, "Harmony 1"), vec![0, 1]);
        assert_eq!(harmonies(&g.styles), vec!["Harmony 1".to_string()]);

        let a = adjust(&g.styles, &[0, 1], 120.0, 0.0, 0.0);
        let (h, _, _) = a.styles[0].color.to_hsb();
        assert!((h - 120.0).abs() < 1.0, "{h}");
        assert_eq!(a.pairs.len(), 2);
        assert_eq!(a.styles[2].color, blue(), "B is not in it");

        let u = ungroup(&g.styles, &[0]);
        assert_eq!(u.styles[0].harmony, None);
        assert_eq!(u.styles[1].harmony.as_deref(), Some("Harmony 1"));
    }

    #[test]
    fn a_new_harmony_keeps_every_colour_its_own() {
        let st = vec![style("A", red(), Some("Triad"))];
        let c = new_harmony(&st, "Triad", Harmony::Triadic.colors(red()));
        let inside = members(&c.styles, "Triad 1");
        assert_eq!(inside.len(), 3, "a free name, a style per colour");
        assert!(inside.iter().all(|&i| c.styles[i].color != red()), "apart from A");
    }

    #[test]
    fn sliders_dragged_back_give_the_colours_back_and_never_join_two_styles() {
        let st = vec![
            style("A", Color::Rgb { r: 0.9, g: 0.2, b: 0.1 }, None),
            style("B", Color::Rgb { r: 0.2, g: 0.6, b: 0.9 }, None),
            style("C", Color::Rgb { r: 0.3, g: 0.8, b: 0.2 }, None),
        ];
        let origin: Vec<Color> = st.iter().map(|s| s.color).collect();
        let sel = [0, 1, 2];
        // Brightness up to full and saturation down to none, frame by
        // frame as a drag goes: all three come out white.
        let mut cur = st.clone();
        for step in 1..=20 {
            let v = step as f64 / 20.0;
            cur = adjust_from(&cur, &sel, &origin, 0.0, -v, v).styles;
        }
        // Still three styles of their own colour: no two the same.
        for i in 0..3 {
            for j in i + 1..3 {
                assert_ne!(cur[i].color, cur[j].color, "styles {i} and {j} fell together");
            }
        }
        // Dragged back to nothing: the very colours they had.
        for step in (0..20).rev() {
            let v = step as f64 / 20.0;
            cur = adjust_from(&cur, &sel, &origin, 0.0, -v, v).styles;
        }
        for i in 0..3 {
            assert_eq!(cur[i].color, origin[i]);
        }
        // Turned a full round on the wheel in small steps: back exactly.
        let mut turn = 0.0;
        for _ in 0..36 {
            turn += 10.0;
            cur = adjust_from(&cur, &sel, &origin, turn, 0.0, 0.0).styles;
        }
        for i in 0..3 {
            assert_eq!(cur[i].color, origin[i]);
        }
    }

    #[test]
    fn a_new_rule_works_the_harmony_out_again_from_its_base() {
        let st = vec![
            style("X", green(), None),
            style("H1", red(), Some("H")),
            style("H2", blue(), Some("H")),
        ];
        let c = set_rule(&st, "H", Harmony::Triadic);
        let inside = members(&c.styles, "H");
        assert_eq!(inside.len(), 3);
        assert_eq!(c.styles[inside[0]].color, red(), "the base stays");
        assert_eq!(c.styles[inside[1]].name, "H2", "names kept");
        assert_eq!(c.styles[0].name, "X");
        // H2's objects follow its new colour.
        assert_eq!(c.pairs.len(), 1);
        assert_eq!(c.pairs[0].0, blue());

        // A rule of fewer colours keeps the extra styles in it, each a
        // shade of a slot of the rule, every colour its own (#6024).
        let c2 = set_rule(&c.styles, "H", Harmony::Complementary);
        let inside = members(&c2.styles, "H");
        assert_eq!(inside.len(), 3);
        assert_eq!(c2.styles.len(), 4);
        let cols: Vec<Color> = inside.iter().map(|&i| c2.styles[i].color).collect();
        assert_eq!(cols[0], red());
        let (h0, _, _) = cols[0].to_hsb();
        let (h1, _, _) = cols[1].to_hsb();
        assert!(((h1 - h0).rem_euclid(360.0) - 180.0).abs() < 1.0, "{h0} {h1}");
        assert!(cols[2] != cols[0] && cols[2] != cols[1]);

        // A grey base has no hue to turn: the rule's colours still come
        // out apart, so their objects never fall together.
        let grey = vec![
            style("G1", Color::Rgb { r: 0.5, g: 0.5, b: 0.5 }, Some("G")),
            style("G2", blue(), Some("G")),
            style("G3", green(), Some("G")),
        ];
        let g = set_rule(&grey, "G", Harmony::Triadic);
        let gi = members(&g.styles, "G");
        assert_eq!(gi.len(), 3);
        for a in 0..3 {
            for b in a + 1..3 {
                assert_ne!(g.styles[gi[a]].color, g.styles[gi[b]].color);
            }
        }
    }

    /// #6117: styles picked loose (New from document, then All), black
    /// among them, take a rule as a harmony of their own, its base the
    /// most colourful of them; no near-black harmony is added and their
    /// objects follow the new colours.
    #[test]
    fn a_rule_on_loose_picked_styles_makes_them_its_harmony() {
        let black = Color::rgb8(0, 0, 0);
        let st = vec![
            style("Black", black, None),
            style("Red", red(), None),
            style("Blue", blue(), None),
            style("Kept", green(), None),
        ];
        let c = rule_on(&st, &[0, 1, 2], "Analogous", Harmony::Analogous);
        assert_eq!(c.styles.len(), 4, "no style added");
        let inside = members(&c.styles, "Analogous");
        assert_eq!(inside.len(), 3);
        assert_eq!(c.styles[inside[0]].color, red(), "the most colourful is the base");
        let names: Vec<&str> = inside.iter().map(|&i| c.styles[i].name.as_str()).collect();
        assert!(names.contains(&"Black") && names.contains(&"Blue"), "{names:?}");
        let kept = c.styles.iter().find(|s| s.name == "Kept").expect("kept");
        assert_eq!((kept.color, kept.harmony.clone()), (green(), None));
        for &i in &inside[1..] {
            let (h, s, _) = c.styles[i].color.to_hsb();
            let (h0, _, _) = red().to_hsb();
            let turn = (h - h0).rem_euclid(360.0).min((h0 - h).rem_euclid(360.0));
            assert!(s > 0.2 && turn < 61.0, "{:?}", c.styles[i]);
        }
        assert!(c.pairs.iter().any(|(old, _)| *old == black));
        assert!(c.pairs.iter().any(|(old, _)| *old == blue()));
        // A name taken already gets a number.
        let again = rule_on(&c.styles, &[3], "Analogous", Harmony::Analogous);
        assert_eq!(members(&again.styles, "Analogous").len(), 3);
    }

    #[test]
    fn gradients_run_light_to_dark_and_sorting_keeps_harmonies() {
        let g = gradient(blue(), 5, 0.8);
        assert_eq!(g.len(), 5);
        let lum: Vec<f32> = g.iter().map(|c| c.luminance()).collect();
        assert!(lum.windows(2).all(|w| w[0] >= w[1]), "{lum:?}");
        assert_eq!(gradient(blue(), 1, 0.5).len(), 2);

        let st = vec![
            style("b", blue(), None),
            style("h2", green(), Some("H")),
            style("a", red(), None),
            style("h1", red(), Some("H")),
        ];
        let by_name: Vec<String> = sort(&st, false).into_iter().map(|s| s.name).collect();
        assert_eq!(by_name, ["a", "b", "h1", "h2"]);
        let by_hue: Vec<String> = sort(&st, true).into_iter().map(|s| s.name).collect();
        assert_eq!(by_hue, ["a", "b", "h1", "h2"]);
    }

    #[test]
    fn styles_follow_the_drawing_and_the_drawing_follows_them() {
        let mut app = App::headless();
        app.engine
            .run(&Command::SetColorStyles {
                styles: vec![style("A", red(), None), style("B", blue(), None)],
            })
            .unwrap();
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        app.apply_fill(Fill::Solid(red()));
        app.select(Vec::new());
        assert_eq!(unused(&app.doc().color_styles, app.doc()), vec![1]);
        assert_eq!(app.select_color_style_objects(&[0]), 1);
        assert_eq!(app.selection, vec![id]);
        // Swapping recolours the rectangle in one undo step.
        let c = swap(&app.doc().color_styles, 0, 1).unwrap();
        app.change_color_styles(c);
        let fill = app.doc().find_shape(id).unwrap().fill.clone();
        assert_eq!(fill, Fill::Solid(blue()));
        app.undo();
        assert_eq!(app.doc().find_shape(id).unwrap().fill, Fill::Solid(red()));
        assert_eq!(app.doc().color_styles[0].color, red());
        // New from document adds the colours without a style: the red
        // fill and the outline.
        app.engine
            .run(&Command::SetColorStyles {
                styles: vec![style("A", red(), None)],
            })
            .unwrap();
        let outline = app.doc().find_shape(id).unwrap().stroke.clone();
        assert_eq!(
            app.color_styles_from_document(),
            usize::from(outline.is_some())
        );
        // A gradient harmony.
        let h = app.add_color_gradient(blue(), 4, 0.5);
        assert_eq!(members(&app.doc().color_styles, &h).len(), 4);
    }

    /// #6020: New from selection makes a style of each fill and outline
    /// colour of the selected objects, those inside a selected group too,
    /// and of no object left out of the selection.
    #[test]
    fn new_from_selection_takes_fills_and_outlines_inside_groups() {
        let mut app = App::headless();
        let rect = |app: &mut App, x: f64| {
            app.new_shape(tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(x, 0.0, x + 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect")
        };
        let a = rect(&mut app, 0.0);
        let b = rect(&mut app, 20.0);
        let c = rect(&mut app, 40.0);
        app.select(vec![a]);
        app.apply_fill(Fill::Solid(red()));
        app.apply_outline_color(Some(green()));
        app.select(vec![b]);
        app.apply_fill(Fill::Solid(blue()));
        let grey = Color::rgb8(128, 128, 128);
        app.select(vec![c]);
        app.apply_fill(Fill::Solid(grey));
        app.select(vec![a, b]);
        app.group_selection();
        assert!(app.selection.len() == 1 && app.selection[0] != a, "the group");
        let n = app.color_styles_from_selection();
        let got: Vec<Color> = app.doc().color_styles.iter().map(|s| s.color).collect();
        assert!(got.contains(&red()) && got.contains(&green()) && got.contains(&blue()), "{got:?}");
        assert!(!got.contains(&grey), "not selected");
        assert_eq!(n, got.len());
        // Again: nothing new.
        assert_eq!(app.color_styles_from_selection(), 0);
    }
}
