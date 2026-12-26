use super::nondestruct_edit::Bitmap;
use super::protected_qr::verify;
pub use super::protected_qr::QrError;
use tracedraw_core::{document::ShapeKind, Shape, ShapeId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocked {
    Protected,
    InvalidSize,
    SourceMismatch,
    InvalidMask,
    Qr(QrError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Region {
    Text,
    Vector,
    Protected,
    Bitmap { width: u32, height: u32 },
}

pub fn regions(roots: &[Shape]) -> Vec<(ShapeId, Region)> {
    let mut result = Vec::new();
    visit(roots, |shape, region| {
        if let Some(region) = region {
            result.push((shape.id, region));
        }
    });
    result
}

fn visit<'a>(roots: &'a [Shape], mut inspect: impl FnMut(&'a Shape, Option<Region>)) {
    let mut stack: Vec<_> = roots.iter().rev().map(|s| (s, false)).collect();
    while let Some((shape, inherited)) = stack.pop() {
        let protected = inherited || shape.locked || !shape.visible;
        let region = match &shape.kind {
            ShapeKind::Group { children } => {
                inspect(shape, None);
                stack.extend(children.iter().rev().map(|s| (s, protected)));
                continue;
            }
            ShapeKind::ClipFrame { frame, contents } => {
                inspect(shape, None);
                stack.extend(contents.iter().rev().map(|s| (s, protected)));
                stack.push((frame.as_ref(), true));
                continue;
            }
            _ if protected => Region::Protected,
            ShapeKind::Text { .. } => Region::Text,
            ShapeKind::Bitmap { width_px, height_px, .. } if !shape.bitmap_alpha_fill => {
                Region::Bitmap { width: *width_px, height: *height_px }
            }
            _ => Region::Vector,
        };
        inspect(shape, Some(region));
    }
}

/// The optional source-sized mask marks pixels to preserve, not pixels to send.
pub fn checked_replacement(
    roots: &[Shape],
    target: ShapeId,
    before: &Bitmap,
    mut candidate: Bitmap,
    ignore: Option<&[bool]>,
) -> Result<Bitmap, Blocked> {
    let mut found = None;
    let mut duplicate = false;
    visit(roots, |shape, region| {
        if shape.id == target && found.replace((shape, region)).is_some() {
            duplicate = true;
        }
    });
    let Some((shape, Some(Region::Bitmap { width, height }))) = found else {
        return Err(Blocked::Protected);
    };
    let ShapeKind::Bitmap { png, fx: None, .. } = &shape.kind else {
        return Err(Blocked::Protected);
    };
    if duplicate {
        return Err(Blocked::Protected);
    }
    if width == 0 || height == 0 || (width, height) != (before.width(), before.height()) {
        return Err(Blocked::InvalidSize);
    }
    let factor = candidate.width() / width;
    if factor < 2
        || width.checked_mul(factor) != Some(candidate.width())
        || height.checked_mul(factor) != Some(candidate.height())
    {
        return Err(Blocked::InvalidSize);
    }
    super::protected_qr::checked_size(&candidate).map_err(Blocked::Qr)?;
    let decoder = image::codecs::png::PngDecoder::new(std::io::Cursor::new(png.as_ref()))
        .map_err(|_| Blocked::SourceMismatch)?;
    if image::ImageDecoder::dimensions(&decoder) != (width, height) {
        return Err(Blocked::SourceMismatch);
    }
    let source = image::DynamicImage::from_decoder(decoder)
        .map_err(|_| Blocked::SourceMismatch)?
        .into_rgba8();
    if source.as_raw().as_slice() != before.pixels() {
        return Err(Blocked::SourceMismatch);
    }
    drop(source);
    if let Some(mask) = ignore {
        if mask.len() != before.pixels().len() / 4 {
            return Err(Blocked::InvalidMask);
        }
        if mask.iter().all(|&keep| keep) {
            return Err(Blocked::Protected);
        }
        let mut pixels = candidate.pixels().to_vec();
        let out_width = candidate.width() as usize;
        let scale = factor as usize;
        for (i, pixel) in pixels.chunks_exact_mut(4).enumerate() {
            let x = i % out_width / scale;
            let y = i / out_width / scale;
            let index = y * width as usize + x;
            if *mask.get(index).ok_or(Blocked::InvalidMask)? {
                let original = before.pixel(x as u32, y as u32).ok_or(Blocked::InvalidSize)?;
                pixel.copy_from_slice(&original);
            }
        }
        candidate = Bitmap::new(candidate.width(), candidate.height(), pixels)
            .map_err(|_| Blocked::InvalidSize)?;
    }
    verify(before, &candidate).map_err(Blocked::Qr)?;
    Ok(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Rect;

    fn image() -> Shape {
        Shape::new(ShapeId(1), ShapeKind::Bitmap {
            rect: Rect::new(0., 0., 30., 30.),
            width_px: 64,
            height_px: 64,
            png: crate::bitmap_fx::encode(&image::RgbaImage::from_pixel(64, 64, image::Rgba([255; 4]))).unwrap().into(),
            fx: None,
        })
    }

    fn replace(roots: &[Shape], mask: Option<&[bool]>) -> Result<Bitmap, Blocked> {
        let source = Bitmap::solid(64, 64, [255; 4]).unwrap();
        let proposed = Bitmap::solid(128, 128, [180, 180, 180, 255]).unwrap();
        checked_replacement(roots, ShapeId(1), &source, proposed, mask)
    }

    #[test]
    fn ignored_pixels_are_restored_before_review() {
        let mut mask = vec![false; 64 * 64];
        mask[65] = true;
        let result = replace(&[image()], Some(&mask)).unwrap();
        for y in 2..4 {
            for x in 2..4 {
                assert_eq!(result.pixel(x, y), Some([255; 4]));
            }
        }
        assert_eq!(result.pixel(4, 3), Some([180, 180, 180, 255]));
        assert_eq!(replace(&[image()], Some(&[])), Err(Blocked::InvalidMask));
        mask.fill(true);
        assert_eq!(replace(&[image()], Some(&mask)), Err(Blocked::Protected));
    }

    #[test]
    fn vectors_and_locked_descendants_are_never_targets() {
        let logo = Shape::new(ShapeId(1), ShapeKind::SymbolInstance { index: 0 });
        assert_eq!(replace(&[logo], None), Err(Blocked::Protected));
        let mut group = Shape::new(ShapeId(2), ShapeKind::Group { children: vec![image()] });
        group.locked = true;
        assert_eq!(replace(&[group], None), Err(Blocked::Protected));
        assert_eq!(replace(&[image(), image()], None), Err(Blocked::Protected));
    }

    #[test]
    fn text_and_clip_boundaries_are_kept_out_of_the_bitmap_pass() {
        use tracedraw_core::document::{ParagraphStyle, TextAlign, TextSpan};
        let text = Shape::new(
            ShapeId(3),
            ShapeKind::Text {
                spans: vec![TextSpan::new("Example", "Sans", 12.0)],
                origin: tracedraw_core::geometry::Point::new(0., 0.),
                frame: None,
                align: TextAlign::Left,
                para: ParagraphStyle::default(),
                on_path: None,
            },
        );
        let clip = Shape::new(
            ShapeId(2),
            ShapeKind::ClipFrame {
                frame: Box::new(image()),
                contents: vec![text],
            },
        );
        assert_eq!(regions(&[clip]), vec![
            (ShapeId(1), Region::Protected),
            (ShapeId(3), Region::Text),
        ]);
    }

    #[test]
    fn rejects_unrelated_pixels_corrupt_sources_and_ambiguous_containers() {
        let unrelated = Bitmap::solid(64, 64, [254; 4]).unwrap();
        let output = Bitmap::solid(128, 128, [255; 4]).unwrap();
        assert_eq!(checked_replacement(&[image()], ShapeId(1), &unrelated, output, None), Err(Blocked::SourceMismatch));
        let mut corrupt = image();
        if let ShapeKind::Bitmap { png, .. } = &mut corrupt.kind {
            *png = Vec::new().into();
        }
        assert_eq!(replace(&[corrupt], None), Err(Blocked::SourceMismatch));
        let group = Shape::new(ShapeId(1), ShapeKind::Group { children: vec![image()] });
        assert_eq!(replace(&[group], None), Err(Blocked::Protected));
    }

    #[test]
    fn rejects_stretched_output() {
        let source = Bitmap::solid(64, 64, [255; 4]).unwrap();
        let output = Bitmap::solid(128, 127, [255; 4]).unwrap();
        assert_eq!(checked_replacement(&[image()], ShapeId(1), &source, output, None), Err(Blocked::InvalidSize));
    }
}
