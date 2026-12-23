//! The measures of an object's effects resized with the object, as the
//! outline's "Scale with Object" resizes its width.
//!
//! Shadows, glows, feathering, blur, grain and halftone screens are
//! measured on the page wherever the object is. The effects that draw
//! shapes (contour, extrusion, bevel and the others) are measured in the
//! space the object lives in, so a member of a group that is resized
//! already takes those with the group's transform.

use crate::document::{Shadow, Shape, ShapeKind};
use crate::live::Effect;

impl Shape {
    /// Multiply the lengths of the effects of this object, and of what it
    /// holds, by `factor`: what resizing the object by that much does to
    /// its own size. A factor that is not a positive number, or is 1,
    /// changes nothing.
    pub fn scale_effects(&mut self, factor: f64) {
        if !factor.is_finite() || factor <= 1e-9 || (factor - 1.0).abs() <= 1e-9 {
            return;
        }
        scale_shape(self, factor, false);
    }
}

fn scale_shape(s: &mut Shape, f: f64, member: bool) {
    if let Some(shadow) = &mut s.shadow {
        scale_shadow(shadow, f);
    }
    let parked = s.parked_effects.iter_mut().map(|p| &mut p.effect);
    for e in s.effects.iter_mut().chain(parked) {
        scale_on_page(e, f);
        if !member {
            scale_drawn(e, f);
        }
    }
    match &mut s.kind {
        ShapeKind::Group { children } => {
            for c in children {
                scale_shape(c, f, true);
            }
        }
        ShapeKind::ClipFrame { frame, contents } => {
            scale_shape(frame, f, true);
            for c in contents {
                scale_shape(c, f, true);
            }
        }
        _ => {}
    }
}

/// `v` times `f`, kept as it was should that overflow.
fn times(v: &mut f64, f: f64) {
    let scaled = *v * f;
    if scaled.is_finite() {
        *v = scaled;
    }
}

fn scale_shadow(s: &mut Shadow, f: f64) {
    times(&mut s.offset.x, f);
    times(&mut s.offset.y, f);
    times(&mut s.blur, f);
}

/// The effects measured on the page.
fn scale_on_page(e: &mut Effect, f: f64) {
    match e {
        Effect::InnerShadow { offset, blur, .. } | Effect::OuterShadow { offset, blur, .. } => {
            times(&mut offset.x, f);
            times(&mut offset.y, f);
            times(blur, f);
        }
        Effect::Glow { blur, .. } => times(blur, f),
        Effect::Feather { radius } => times(radius, f),
        Effect::GaussianBlur { radius, pins } => {
            times(radius, f);
            for p in pins {
                times(&mut p.radius, f);
            }
        }
        Effect::Grain { size, .. } | Effect::Halftone { size, .. } => times(size, f),
        _ => {}
    }
}

/// The effects that draw shapes in the object's parent space.
fn scale_drawn(e: &mut Effect, f: f64) {
    match e {
        Effect::Contour { offset, .. } => times(offset, f),
        Effect::Extrude { depth, bevel, .. } => {
            times(&mut depth.x, f);
            times(&mut depth.y, f);
            times(bevel, f);
        }
        Effect::Bevel { distance, .. } => times(distance, f),
        Effect::BlockShadow {
            offset,
            gap,
            expand,
            ..
        } => {
            times(&mut offset.x, f);
            times(&mut offset.y, f);
            times(gap, f);
            times(expand, f);
        }
        Effect::Transform {
            move_x,
            move_y,
            pivot_x,
            pivot_y,
            ..
        } => {
            for v in [move_x, move_y, pivot_x, pivot_y] {
                times(v, f);
            }
        }
        Effect::Grid {
            gap_x,
            gap_y,
            shift_x,
            shift_y,
            more,
            ..
        } => {
            times(gap_x, f);
            times(gap_y, f);
            times(&mut more.gap_random, f);
            // Percent shifts follow the cells by themselves.
            if !more.shift_relative {
                times(shift_x, f);
                times(shift_y, f);
            }
        }
        Effect::PathPattern {
            pattern,
            pattern_id,
            options,
        } => {
            // A pattern that follows an object of the drawing keeps that
            // object's size.
            if pattern_id.is_none() {
                pattern.transform_by(crate::geometry::Affine::scale(f));
            }
            if !options.relative {
                times(&mut options.spacing, f);
                times(&mut options.normal_offset, f);
                times(&mut options.tangent_offset, f);
            }
        }
        Effect::Distort(crate::distort::Distort::Zipper { amplitude, .. }) => times(amplitude, f),
        Effect::OffsetPath {
            distance, smooth, ..
        } => {
            times(distance, f);
            times(smooth, f);
        }
        Effect::Roughen { size, .. } => times(size, f),
        Effect::JitterNodes { across, down, .. } => {
            times(across, f);
            times(down, f);
        }
        Effect::Scribble {
            spacing,
            width,
            loose,
            overlap,
            ..
        } => {
            for v in [spacing, width, loose, overlap] {
                times(v, f);
            }
        }
        Effect::ShapeFrame { pad, radius, .. } => {
            times(pad, f);
            times(radius, f);
        }
        Effect::TrimMarks { length, gap, width } => {
            for v in [length, gap, width] {
                times(v, f);
            }
        }
        Effect::Spray { size, spacing, .. } => {
            times(size, f);
            times(spacing, f);
        }
        Effect::Tiles { width, .. } => times(width, f),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;
    use crate::ShapeId;

    fn square() -> Shape {
        let mut s = Shape::new(
            ShapeId(1),
            ShapeKind::rect_with_corners(Rect::new(0.0, 0.0, 10.0, 10.0), Default::default()),
        );
        s.shadow = Some(Shadow::default());
        s.effects = vec![
            Effect::Feather { radius: 1.0 },
            Effect::Roughen {
                size: 2.0,
                detail: 5,
                smooth: false,
                seed: 1,
            },
        ];
        s
    }

    fn roughen_size(s: &Shape) -> f64 {
        match s.effects[1] {
            Effect::Roughen { size, .. } => size,
            _ => unreachable!(),
        }
    }

    #[test]
    fn a_resized_object_takes_its_effects_with_it() {
        let mut s = square();
        s.scale_effects(2.0);
        let shadow = s.shadow.unwrap();
        assert_eq!((shadow.offset.x, shadow.offset.y), (4.0, -4.0));
        assert_eq!(shadow.blur, 3.0);
        assert_eq!(s.effects[0], Effect::Feather { radius: 2.0 });
        assert_eq!(roughen_size(&s), 4.0);
    }

    #[test]
    fn a_group_member_keeps_what_the_groups_transform_scales() {
        let mut g = Shape::new(
            ShapeId(2),
            ShapeKind::Group {
                children: vec![square()],
            },
        );
        g.scale_effects(2.0);
        let ShapeKind::Group { children } = &g.kind else {
            unreachable!()
        };
        // The shadow and the feathering are measured on the page.
        assert_eq!(children[0].shadow.unwrap().blur, 3.0);
        assert_eq!(children[0].effects[0], Effect::Feather { radius: 2.0 });
        // The rough edge is drawn under the group's transform already.
        assert_eq!(roughen_size(&children[0]), 2.0);
    }

    #[test]
    fn a_factor_that_resizes_nothing_changes_nothing() {
        for f in [1.0, 0.0, -2.0, f64::NAN, f64::INFINITY] {
            let mut s = square();
            s.scale_effects(f);
            assert_eq!(s, square(), "factor {f}");
        }
    }
}
