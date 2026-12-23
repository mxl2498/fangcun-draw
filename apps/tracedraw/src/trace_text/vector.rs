//! Curves read back as text by their outlines (Text > Curves to Text,
//! #5167). Text converted to curves keeps the exact outlines of its
//! font's letters, in capitals and small letters alike, so the curve is
//! cut into its letters (a counter goes with the letter round it, the
//! dot of an i or j with its stem), and each font is tried at the one
//! size that makes most letters its own letters' size; each letter is
//! then the font's letter of that size whose outline covers it best.
//! The font that covers the whole row best, closely enough, is the
//! text's font. Curves that are not exact letters (traced from a
//! picture) are left to the picture reading of `read_row`.

use super::{
    bundled_faces, installed_faces, installed_twins, par_map, with_spaces, Cancel, CurvesRead, Face, Glyph,
    ReadProgress,
};
use kurbo::{Affine, BezPath, PathEl, Rect, Shape};

/// The small letters and marks read besides the capitals and figures.
/// The ligatures (ff, fi, fl, ffi, ffl) are read as their letters.
pub(super) const LOWER: &str = "abcdefghijklmnopqrstuvwxyz.,-!?&()/\u{FB00}\u{FB01}\u{FB02}\u{FB03}\u{FB04}";

/// `text` with its ligatures as their letters.
fn unligated(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 4);
    for c in text.chars() {
        match c {
            '\u{FB00}' => out.push_str("ff"),
            '\u{FB01}' => out.push_str("fi"),
            '\u{FB02}' => out.push_str("fl"),
            '\u{FB03}' => out.push_str("ffi"),
            '\u{FB04}' => out.push_str("ffl"),
            c => out.push(c),
        }
    }
    out
}

/// Pixels the row's middle letter height is drawn at for comparing.
const GRID: f64 = 40.0;

/// A font's letter is the size of a letter of the curve when its height
/// is within this share, and its width within [`WIDTH_TOLERANCE`].
const HEIGHT_TOLERANCE: f64 = 0.06;
const WIDTH_TOLERANCE: f64 = 0.09;

/// The row is read in a font when the letters' outlines differ from the
/// font's by at most this share of their area on average, and each by at
/// most [`MAX_LETTER`].
const MAX_MEAN: f64 = 0.12;
const MAX_LETTER: f64 = 0.35;

/// Letters whose outlines differ by less than this are told apart by
/// the letters round them (I and l, O and 0, o and O at small sizes).
const TIE: f64 = 0.02;

/// A letter of the curve: its box (y up) and its outline drawn on its
/// own grid.
struct Letter {
    bbox: Rect,
    w: usize,
    h: usize,
    mask: Vec<f32>,
}

/// What the outlines gave: the text in a face, or the closest face and
/// what it read when it is not close enough.
pub(super) enum Read {
    Text(CurvesRead),
    Near { face: String, text: String },
    Nothing,
}

/// The curve's pieces grouped into letters, left to right.
fn letter_boxes(path: &BezPath) -> Vec<(Rect, BezPath)> {
    let pieces = super::subpaths(path);
    let boxes: Vec<Rect> = pieces.iter().map(|p| p.bounding_box()).collect();
    let n = pieces.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    // A piece inside another (a counter) is part of that letter.
    let first_point = |p: &BezPath| match p.elements().first() {
        Some(PathEl::MoveTo(q)) => Some(*q),
        _ => None,
    };
    for i in 0..n {
        let tol = 1e-6 * boxes[i].width().max(boxes[i].height()).max(1.0);
        for j in 0..n {
            if i != j
                && super::inside(boxes[j], boxes[i].inflate(tol, tol))
                && first_point(&pieces[j]).is_some_and(|q| pieces[i].winding(q) != 0)
            {
                let (ri, rj) = (root(&mut parent, i), root(&mut parent, j));
                parent[rj] = ri;
            }
        }
    }
    let roots: Vec<usize> = (0..n).map(|i| root(&mut parent, i)).collect();
    let mut groups: Vec<(Rect, Vec<usize>)> = Vec::new();
    let mut group_of: Vec<Option<usize>> = vec![None; n];
    for i in 0..n {
        let r = roots[i];
        match group_of[r] {
            Some(g) => {
                groups[g].0 = groups[g].0.union(boxes[i]);
                groups[g].1.push(i);
            }
            None => {
                group_of[r] = Some(groups.len());
                groups.push((boxes[i], vec![i]));
            }
        }
    }
    // A small piece on a letter's box (the dot of a ligature fi), over
    // one (the dot of an i or a j) or under one (of a ! or a ?) is part
    // of it.
    let mut heights: Vec<f64> = groups.iter().map(|g| g.0.height()).collect();
    heights.sort_by(f64::total_cmp);
    let mid = heights.get(heights.len() / 2).copied().unwrap_or(0.0);
    let mut k = 0;
    while k < groups.len() {
        let p = groups[k].0;
        let small = p.height() < 0.4 * mid && p.width() < 0.6 * mid;
        let under = small
            .then(|| {
                groups.iter().position(|q| {
                    let q = q.0;
                    q != p
                        && q.height() > 1.5 * p.height()
                        && (p.intersect(q).area() > 0.3 * p.area()
                            || (p.y0 >= q.y1 - 0.05 * mid && p.y0 - q.y1 < 0.6 * mid)
                            || (p.y1 <= q.y0 + 0.05 * mid && q.y0 - p.y1 < 0.5 * mid))
                        && (p.x0 + p.x1) / 2.0 >= q.x0 - 0.05 * mid
                        && (p.x0 + p.x1) / 2.0 <= q.x1 + 0.05 * mid
                })
            })
            .flatten();
        match under {
            Some(q) => {
                let (bbox, idx) = groups.remove(k);
                let q = if q > k { q - 1 } else { q };
                groups[q].0 = groups[q].0.union(bbox);
                groups[q].1.extend(idx);
                k = 0;
            }
            None => k += 1,
        }
    }
    groups.sort_by(|a, b| (a.0.x0 + a.0.x1).total_cmp(&(b.0.x0 + b.0.x1)));
    groups
        .into_iter()
        .map(|(bbox, idx)| {
            let mut p = BezPath::new();
            for i in idx {
                p.extend(pieces[i].elements().iter().copied());
            }
            (bbox, p)
        })
        .collect()
}

/// `path` drawn by `to` on a `w` x `h` grid: each pixel's coverage.
fn draw(path: &BezPath, to: Affine, w: usize, h: usize) -> Option<Vec<f32>> {
    let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32)?;
    let mut pb = tiny_skia::PathBuilder::new();
    for el in (to * path.clone()).elements() {
        match *el {
            PathEl::MoveTo(p) => pb.move_to(p.x as f32, p.y as f32),
            PathEl::LineTo(p) => pb.line_to(p.x as f32, p.y as f32),
            PathEl::QuadTo(a, p) => pb.quad_to(a.x as f32, a.y as f32, p.x as f32, p.y as f32),
            PathEl::CurveTo(a, c, p) => {
                pb.cubic_to(a.x as f32, a.y as f32, c.x as f32, c.y as f32, p.x as f32, p.y as f32)
            }
            PathEl::ClosePath => pb.close(),
        }
    }
    let mut paint = tiny_skia::Paint::default();
    paint.set_color_rgba8(0, 0, 0, 255);
    paint.anti_alias = true;
    pm.fill_path(
        &pb.finish()?,
        &paint,
        tiny_skia::FillRule::EvenOdd,
        tiny_skia::Transform::identity(),
        None,
    );
    Some(pm.pixels().iter().map(|p| p.alpha() as f32 / 255.0).collect())
}

/// The curve's letters drawn at `k` pixels per unit, each on a grid a
/// little larger than its box, its box's lower left corner at (2, 2)
/// from the grid's lower left.
fn letters(boxes: &[(Rect, BezPath)], k: f64) -> Option<Vec<Letter>> {
    boxes
        .iter()
        .map(|(b, p)| {
            let (w, h) = (
                (b.width() * k * 1.15).ceil() as usize + 5,
                (b.height() * k * 1.15).ceil() as usize + 5,
            );
            let to = Affine::new([k, 0.0, 0.0, -k, 2.0 - b.x0 * k, h as f64 - 2.0 + b.y0 * k]);
            Some(Letter {
                bbox: *b,
                w,
                h,
                mask: draw(p, to, w, h)?,
            })
        })
        .collect()
}

/// How much the outline of `g` (drawn at `s` units per font unit and
/// `k` pixels per unit, its box's corner on the letter's) differs from
/// the letter: the area covered by one only over the area of both.
fn difference(l: &Letter, g: &Glyph, s: f64, k: f64) -> f64 {
    let ks = k * s;
    let to = Affine::new([
        ks,
        0.0,
        0.0,
        -ks,
        2.0 - g.bbox.x0 * ks,
        l.h as f64 - 2.0 + g.bbox.y0 * ks,
    ]);
    let Some(m) = draw(&g.path, to, l.w, l.h) else {
        return 1.0;
    };
    let (mut diff, mut both) = (0f64, 0f64);
    for (a, b) in l.mask.iter().zip(&m) {
        diff += (a - b).abs() as f64;
        both += a.max(*b) as f64;
    }
    if both <= 0.0 {
        1.0
    } else {
        diff / both
    }
}

/// The size (units per font unit) at which most of the letters are the
/// size of one of the face's letters.
fn size_of_most(ls: &[Letter], glyphs: &[&Glyph]) -> Option<f64> {
    let mut votes: Vec<(f64, usize)> = Vec::new();
    for (li, l) in ls.iter().enumerate() {
        for g in glyphs {
            let s = l.bbox.height() / g.bbox.height();
            let wr = l.bbox.width() / (g.bbox.width() * s);
            if (1.0 - wr).abs() <= WIDTH_TOLERANCE {
                votes.push((s.ln(), li));
            }
        }
    }
    votes.sort_by(|a, b| a.0.total_cmp(&b.0));
    let span = 2.0 * HEIGHT_TOLERANCE * 0.6;
    let (mut best, mut at) = (0, None);
    let mut seen = vec![0usize; ls.len()];
    let mut stamp = 0;
    for i in 0..votes.len() {
        stamp += 1;
        let mut count = 0;
        let mut sum = 0.0;
        let mut j = i;
        while j < votes.len() && votes[j].0 - votes[i].0 <= span {
            if seen[votes[j].1] != stamp {
                seen[votes[j].1] = stamp;
                count += 1;
            }
            sum += votes[j].0;
            j += 1;
        }
        if count > best {
            best = count;
            at = Some(sum / (j - i) as f64);
        }
    }
    (best * 10 >= ls.len() * 6).then_some(at?.exp())
}

/// What a letter is: capital, small letter or figure.
fn kind(c: char) -> u8 {
    if c.is_ascii_uppercase() {
        0
    } else if c.is_ascii_lowercase() || ('\u{FB00}'..='\u{FB04}').contains(&c) {
        1
    } else if c.is_ascii_digit() {
        2
    } else {
        3
    }
}

/// The row read in face `f`: the mean and worst differences, the
/// letters, their origins and advances and the word space (units).
fn read_in(f: &Face, ls: &[Letter], k: f64) -> Option<(f64, f64, String, Vec<f64>, Vec<f64>, f64)> {
    let glyphs: Vec<&Glyph> = f.glyphs.iter().chain(&f.lower).collect();
    let s = size_of_most(ls, &glyphs)?;
    // Each letter's candidates, closest first.
    let mut picks: Vec<Vec<(f64, &Glyph)>> = Vec::with_capacity(ls.len());
    for l in ls {
        let (lw, lh) = (l.bbox.width(), l.bbox.height());
        let mut c: Vec<(f64, &Glyph)> = glyphs
            .iter()
            .filter(|g| {
                (g.bbox.height() * s - lh).abs() <= HEIGHT_TOLERANCE * lh
                    && (g.bbox.width() * s - lw).abs() <= WIDTH_TOLERANCE * lw + 0.03 * lh
            })
            .map(|g| (difference(l, g, s, k), *g))
            .collect();
        c.sort_by(|a, b| a.0.total_cmp(&b.0));
        picks.push(c);
    }
    let chosen: Vec<Option<(f64, &Glyph)>> = picks.iter().map(|c| c.first().copied()).collect();
    // Near ties go the way of the other letters of the row.
    let mut kinds = [0usize; 4];
    for c in chosen.iter().flatten() {
        kinds[kind(c.1.ch) as usize] += 1;
    }
    let mut out: Vec<(f64, &Glyph)> = Vec::with_capacity(ls.len());
    for (i, c) in picks.iter().enumerate() {
        let Some(first) = chosen[i] else {
            return None;
        };
        let mut pick = first;
        let near: Vec<&(f64, &Glyph)> = c.iter().filter(|x| x.0 - first.0 < TIE).collect();
        if near.len() > 1 {
            // The kind of the letters next to it, else of the row.
            let side = |j: Option<usize>| j.and_then(|j| chosen.get(j).copied().flatten());
            let next: Vec<u8> = [side(i.checked_sub(1)), side(Some(i + 1))]
                .iter()
                .flatten()
                .map(|x| kind(x.1.ch))
                .collect();
            let want = next.first().copied().unwrap_or_else(|| {
                (0..4u8).max_by_key(|&k| kinds[k as usize]).unwrap_or(0)
            });
            if let Some(x) = near.iter().find(|x| kind(x.1.ch) == want) {
                pick = **x;
            }
        }
        out.push(pick);
    }
    let mean = out.iter().map(|x| x.0).sum::<f64>() / out.len().max(1) as f64;
    let worst = out.iter().map(|x| x.0).fold(0.0, f64::max);
    let text: String = out.iter().map(|x| x.1.ch).collect();
    let origins: Vec<f64> = ls
        .iter()
        .zip(&out)
        .map(|(l, x)| l.bbox.x0 - x.1.bbox.x0 * s)
        .collect();
    let advs: Vec<f64> = out.iter().map(|x| x.1.adv * s).collect();
    Some((mean, worst, text, origins, advs, f.space * s))
}

/// Read the curve `path` by its outlines (see the module's notes).
pub(super) fn read(
    path: &BezPath,
    cancel: Option<&Cancel>,
    progress: Option<&ReadProgress>,
) -> Read {
    let boxes = letter_boxes(path);
    if boxes.is_empty() || boxes.len() > 400 {
        return Read::Nothing;
    }
    let mut hs: Vec<f64> = boxes.iter().map(|b| b.0.height()).collect();
    hs.sort_by(f64::total_cmp);
    let mid = hs[hs.len() / 2];
    if !(mid > 0.0 && mid.is_finite()) {
        return Read::Nothing;
    }
    let k = GRID / mid;
    let Some(ls) = letters(&boxes, k) else {
        return Read::Nothing;
    };
    let faces: Vec<&Face> = bundled_faces()
        .iter()
        .chain(installed_faces())
        .chain(installed_twins())
        .collect();
    if let Some(p) = progress {
        p.start(ReadProgress::FONTS, faces.len());
    }
    let Some(found) = par_map(faces.len(), cancel, |fi| {
        let r = read_in(faces[fi], &ls, k);
        if let Some(p) = progress {
            p.tick();
        }
        r
    }) else {
        return Read::Nothing;
    };
    let best = found
        .into_iter()
        .zip(&faces)
        .filter_map(|(r, f)| r.map(|r| (r, *f)))
        .min_by(|a, b| a.0 .0.total_cmp(&b.0 .0));
    let Some(((mean, worst, text, origins, advs, space), f)) = best else {
        return Read::Nothing;
    };
    if let Some(p) = progress {
        p.start(ReadProgress::PLACING, 1);
    }
    let text = unligated(&with_spaces(&text, &origins, &advs, space));
    if mean > MAX_MEAN || worst > MAX_LETTER {
        return Read::Near {
            face: f.name.clone(),
            text,
        };
    }
    let Some((family, weight)) = f.name.rsplit_once(' ') else {
        return Read::Nothing;
    };
    let Ok(weight) = weight.parse() else {
        return Read::Nothing;
    };
    Read::Text(CurvesRead {
        family: family.to_string(),
        weight,
        text,
        error: mean,
    })
}

