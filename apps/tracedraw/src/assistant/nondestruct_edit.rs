//! Non-destructive bitmap editing (H07): crop, mask and color adjustment
//! run against a working copy cloned from a read-only original snapshot.
//!
//! Every edit is validated before the working copy changes. A failed edit
//! leaves the copy byte for byte as it was, and undo or cancel restores the
//! original pixels without ever writing to the original snapshot.

use std::fmt;

/// Action name for cropping, used by capability and exchange manifests.
pub const ACTION_CROP: &str = "crop";
/// Action name for masking.
pub const ACTION_MASK: &str = "mask";
/// Action name for color adjustment.
pub const ACTION_COLOR_ADJUST: &str = "color_adjust";
/// Largest accepted absolute value for brightness, contrast and saturation.
pub const MAX_PARAM_ABS: i16 = 100;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// A lightweight RGBA pixel buffer standing in for a host bitmap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bitmap {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Bitmap {
    /// An empty bitmap, also returned by [`Session::original`] when no
    /// original has been attached.
    pub const EMPTY: Bitmap = Bitmap {
        width: 0,
        height: 0,
        pixels: Vec::new(),
    };

    /// Build a bitmap from an RGBA buffer whose length is `width * height * 4`.
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Result<Bitmap, Failure> {
        if pixels.len() != rgba_len(width, height)? {
            return Err(Failure::InvalidParameter);
        }
        Ok(Bitmap { width, height, pixels })
    }

    /// Build a solid-color bitmap, useful for simulated hosts and tests.
    pub fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Result<Bitmap, Failure> {
        let count = rgba_len(width, height)? / 4;
        let mut pixels = Vec::new();
        pixels.reserve(count.min(1024) * 4);
        for _ in 0..count {
            pixels.extend_from_slice(&rgba);
        }
        Bitmap::new(width, height, pixels)
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Deterministic FNV-1a hash of the pixel bytes.
    pub fn checksum(&self) -> u64 {
        fnv1a(&self.pixels)
    }

    /// One RGBA pixel, or `None` when the coordinates are outside the image.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let offset = usize::try_from(y)
            .ok()?
            .checked_mul(usize::try_from(self.width).ok()?)?
            .checked_add(usize::try_from(x).ok()?)?
            .checked_mul(4)?;
        let end = offset.checked_add(4)?;
        let bytes = self.pixels.get(offset..end)?;
        Some(bytes.try_into().ok()?)
    }
}

/// Shared empty bitmap, returned by [`Session::original`] when no original
/// has been attached and used by [`Session::cancel`] in the same case.
static EMPTY_BITMAP: Bitmap = Bitmap::EMPTY;

/// A read-only snapshot of the source bitmap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Original {
    bitmap: Bitmap,
}

impl Original {
    pub fn new(bitmap: Bitmap) -> Original {
        Original { bitmap }
    }

    pub fn bitmap(&self) -> &Bitmap {
        &self.bitmap
    }

    pub fn checksum(&self) -> u64 {
        self.bitmap.checksum()
    }
}

/// The editable clone, holding one pre-edit pixel snapshot per successful edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkingCopy {
    bitmap: Bitmap,
    undo_stack: Vec<Bitmap>,
}

impl WorkingCopy {
    pub fn empty() -> WorkingCopy {
        WorkingCopy {
            bitmap: Bitmap::EMPTY,
            undo_stack: Vec::new(),
        }
    }

    pub fn from_original(original: &Original) -> WorkingCopy {
        WorkingCopy {
            bitmap: original.bitmap.clone(),
            undo_stack: Vec::new(),
        }
    }

    pub fn bitmap(&self) -> &Bitmap {
        &self.bitmap
    }

    pub fn history_len(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    fn apply(&mut self, edit: &Edit) -> Result<EditResult, Failure> {
        let action = action_name(edit);
        let next = execute(&self.bitmap, edit)?;
        self.undo_stack.push(self.bitmap.clone());
        self.bitmap = next;
        Ok(EditResult::success(action, self.bitmap.checksum()))
    }

    fn undo(&mut self) -> bool {
        match self.undo_stack.pop() {
            Some(previous) => {
                self.bitmap = previous;
                true
            }
            None => false,
        }
    }

    fn reset(&mut self, original: &Bitmap) {
        self.bitmap = original.clone();
        self.undo_stack.clear();
    }
}

/// A region of a bitmap to keep visible in a mask edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MaskShape {
    Rect { x: i32, y: i32, width: u32, height: u32 },
    Ellipse { cx: i32, cy: i32, rx: u32, ry: u32 },
}

/// One non-destructive edit to apply to a working copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    Crop { x: u32, y: u32, width: u32, height: u32 },
    Mask { shape: MaskShape, invert: bool },
    ColorAdjust { brightness: i16, contrast: i16, saturation: i16 },
}

/// Structured reason an edit was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    InvalidRect,
    OutOfBounds,
    InvalidParameter,
    NoOriginal,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::InvalidRect => write!(f, "invalid edit rectangle"),
            Failure::OutOfBounds => write!(f, "edit rectangle exceeds bitmap bounds"),
            Failure::InvalidParameter => write!(f, "edit parameter out of range"),
            Failure::NoOriginal => write!(f, "no original bitmap is attached"),
        }
    }
}

impl std::error::Error for Failure {}

/// A structured report for one attempted edit, ready for exchange manifests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditResult {
    /// One of [`ACTION_CROP`], [`ACTION_MASK`] or [`ACTION_COLOR_ADJUST`].
    pub action: &'static str,
    pub succeeded: bool,
    /// Checksum of the resulting bitmap, or of the unchanged bitmap on refusal.
    pub checksum: u64,
    pub failure: Option<Failure>,
}

impl EditResult {
    pub fn success(action: &'static str, checksum: u64) -> EditResult {
        EditResult {
            action,
            succeeded: true,
            checksum,
            failure: None,
        }
    }

    pub fn failure(action: &'static str, failure: Failure, checksum: u64) -> EditResult {
        EditResult {
            action,
            succeeded: false,
            checksum,
            failure: Some(failure),
        }
    }
}

/// Ties an immutable original to its editable working copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    original: Option<Original>,
    working: WorkingCopy,
}

impl Default for Session {
    fn default() -> Session {
        Session::empty()
    }
}

impl Session {
    pub fn begin(original: &Original) -> Session {
        Session {
            original: Some(original.clone()),
            working: WorkingCopy::from_original(original),
        }
    }

    /// A session with no original attached; edits report `Failure::NoOriginal`.
    pub fn empty() -> Session {
        Session {
            original: None,
            working: WorkingCopy::empty(),
        }
    }

    /// Apply `edit` to the working copy only, pushing the previous pixels on
    /// to the undo stack after validation succeeds.
    pub fn apply(&mut self, edit: Edit) -> Result<EditResult, Failure> {
        if self.original.is_none() {
            return Err(Failure::NoOriginal);
        }
        self.working.apply(&edit)
    }

    /// Report what `edit` would produce without changing this session.
    pub fn preview(&self, edit: &Edit) -> EditResult {
        let action = action_name(edit);
        let current = self.working.bitmap().checksum();
        if self.original.is_none() {
            return EditResult::failure(action, Failure::NoOriginal, current);
        }
        match execute(self.working.bitmap(), edit) {
            Ok(next) => EditResult::success(action, next.checksum()),
            Err(failure) => EditResult::failure(action, failure, current),
        }
    }

    pub fn undo(&mut self) -> bool {
        self.working.undo()
    }

    /// Discard all edits and the undo stack, returning to the original pixels.
    pub fn cancel(&mut self) {
        let source = self
            .original
            .as_ref()
            .map_or(&EMPTY_BITMAP, Original::bitmap);
        self.working.reset(source);
    }

    pub fn working(&self) -> &Bitmap {
        self.working.bitmap()
    }

    pub fn original(&self) -> &Bitmap {
        self.original
            .as_ref()
            .map_or(&EMPTY_BITMAP, Original::bitmap)
    }

    pub fn original_snapshot(&self) -> Option<&Original> {
        self.original.as_ref()
    }

    pub fn history_len(&self) -> usize {
        self.working.history_len()
    }

    pub fn can_undo(&self) -> bool {
        self.working.can_undo()
    }
}

/// The action name used in capability and exchange manifests.
pub fn action_name(edit: &Edit) -> &'static str {
    match edit {
        Edit::Crop { .. } => ACTION_CROP,
        Edit::Mask { .. } => ACTION_MASK,
        Edit::ColorAdjust { .. } => ACTION_COLOR_ADJUST,
    }
}

fn rgba_len(width: u32, height: u32) -> Result<usize, Failure> {
    let w = usize::try_from(width).map_err(|_| Failure::InvalidRect)?;
    let h = usize::try_from(height).map_err(|_| Failure::InvalidRect)?;
    let count = w.checked_mul(h).ok_or(Failure::InvalidRect)?;
    count.checked_mul(4).ok_or(Failure::InvalidRect)
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

fn execute(bitmap: &Bitmap, edit: &Edit) -> Result<Bitmap, Failure> {
    match edit {
        Edit::Crop { x, y, width, height } => crop(bitmap, *x, *y, *width, *height),
        Edit::Mask { shape, invert } => mask(bitmap, shape, *invert),
        Edit::ColorAdjust {
            brightness,
            contrast,
            saturation,
        } => color_adjust(bitmap, *brightness, *contrast, *saturation),
    }
}

fn crop(bitmap: &Bitmap, x: u32, y: u32, width: u32, height: u32) -> Result<Bitmap, Failure> {
    if width == 0 || height == 0 {
        return Err(Failure::InvalidRect);
    }
    let right = x.checked_add(width).ok_or(Failure::OutOfBounds)?;
    let bottom = y.checked_add(height).ok_or(Failure::OutOfBounds)?;
    if right > bitmap.width() || bottom > bitmap.height() {
        return Err(Failure::OutOfBounds);
    }
    let source_width = bitmap.width() as usize;
    let mut pixels = Vec::with_capacity(rgba_len(width, height)?);
    for (index, chunk) in bitmap.pixels().chunks_exact(4).enumerate() {
        let px = (index % source_width) as u32;
        let py = (index / source_width) as u32;
        if px >= x && px < right && py >= y && py < bottom {
            pixels.extend_from_slice(chunk);
        }
    }
    Bitmap::new(width, height, pixels)
}

fn validate_mask(shape: &MaskShape) -> Result<(), Failure> {
    match shape {
        MaskShape::Rect { width, height, .. } => {
            if *width == 0 || *height == 0 {
                Err(Failure::InvalidRect)
            } else {
                Ok(())
            }
        }
        MaskShape::Ellipse { rx, ry, .. } => {
            if *rx == 0 || *ry == 0 {
                Err(Failure::InvalidRect)
            } else {
                Ok(())
            }
        }
    }
}

fn shape_contains(shape: &MaskShape, x: i64, y: i64) -> bool {
    match shape {
        MaskShape::Rect {
            x: left,
            y: top,
            width,
            height,
        } => {
            x >= i64::from(*left)
                && x < i64::from(*left).saturating_add(i64::from(*width))
                && y >= i64::from(*top)
                && y < i64::from(*top).saturating_add(i64::from(*height))
        }
        MaskShape::Ellipse { cx, cy, rx, ry } => {
            let nx = (x - i64::from(*cx)) as f64 / f64::from(*rx);
            let ny = (y - i64::from(*cy)) as f64 / f64::from(*ry);
            nx * nx + ny * ny <= 1.0
        }
    }
}

fn mask(bitmap: &Bitmap, shape: &MaskShape, invert: bool) -> Result<Bitmap, Failure> {
    validate_mask(shape)?;
    let mut pixels = bitmap.pixels().to_vec();
    let width = i64::from(bitmap.width());
    for (index, chunk) in pixels.chunks_exact_mut(4).enumerate() {
        let position = index as i64;
        let x = position % width;
        let y = position / width;
        let inside = shape_contains(shape, x, y);
        if inside == invert {
            if let [_, _, _, alpha] = chunk {
                *alpha = 0;
            }
        }
    }
    Bitmap::new(bitmap.width(), bitmap.height(), pixels)
}

fn validate_parameter(value: i16) -> Result<(), Failure> {
    if i32::from(value.unsigned_abs()) > i32::from(MAX_PARAM_ABS) {
        Err(Failure::InvalidParameter)
    } else {
        Ok(())
    }
}

fn clamp_u8(value: i32) -> u8 {
    if value <= 0 {
        0
    } else if value >= 255 {
        255
    } else {
        value as u8
    }
}

fn color_adjust(
    bitmap: &Bitmap,
    brightness: i16,
    contrast: i16,
    saturation: i16,
) -> Result<Bitmap, Failure> {
    validate_parameter(brightness)?;
    validate_parameter(contrast)?;
    validate_parameter(saturation)?;
    let mut pixels = bitmap.pixels().to_vec();
    let brightness_delta = i32::from(brightness) * 255 / 100;
    let contrast_factor = 100 + i32::from(contrast);
    let saturation_factor = 100 + i32::from(saturation);
    for chunk in pixels.chunks_exact_mut(4) {
        if let [r, g, b, a] = chunk {
            if *a == 0 {
                continue;
            }
            let [rv, gv, bv] = [i32::from(*r), i32::from(*g), i32::from(*b)];
            let luma = (rv * 77 + gv * 150 + bv * 29) / 256;
            let sr = clamp_u8(luma + (rv - luma) * saturation_factor / 100);
            let sg = clamp_u8(luma + (gv - luma) * saturation_factor / 100);
            let sb = clamp_u8(luma + (bv - luma) * saturation_factor / 100);
            let cr = clamp_u8((i32::from(sr) - 128) * contrast_factor / 100 + 128);
            let cg = clamp_u8((i32::from(sg) - 128) * contrast_factor / 100 + 128);
            let cb = clamp_u8((i32::from(sb) - 128) * contrast_factor / 100 + 128);
            *r = clamp_u8(i32::from(cr) + brightness_delta);
            *g = clamp_u8(i32::from(cg) + brightness_delta);
            *b = clamp_u8(i32::from(cb) + brightness_delta);
        }
    }
    Bitmap::new(bitmap.width(), bitmap.height(), pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_bitmap() -> Bitmap {
        let width = 4u32;
        let height = 3u32;
        let mut pixels = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let r = (x * 40 + 20) as u8;
                let g = (y * 60 + 30) as u8;
                let b = ((x + y) * 25 + 10) as u8;
                let a = if x == 0 && y == 0 { 0 } else { 255 };
                pixels.extend_from_slice(&[r, g, b, a]);
            }
        }
        Bitmap::new(width, height, pixels).unwrap()
    }

    fn rect_mask() -> Edit {
        Edit::Mask {
            shape: MaskShape::Rect {
                x: 1,
                y: 1,
                width: 2,
                height: 2,
            },
            invert: false,
        }
    }

    fn color_edit() -> Edit {
        Edit::ColorAdjust {
            brightness: 30,
            contrast: 20,
            saturation: 10,
        }
    }

    #[test]
    fn crop_changes_working_dimensions_and_pixels_only() {
        let original = Original::new(sample_bitmap());
        let checksum = original.checksum();
        let mut session = Session::begin(&original);

        let result = session
            .apply(Edit::Crop {
                x: 1,
                y: 1,
                width: 2,
                height: 2,
            })
            .unwrap();

        assert!(result.succeeded);
        assert_eq!(result.action, ACTION_CROP);
        assert_eq!(result.checksum, session.working().checksum());
        assert_eq!(session.working().width(), 2);
        assert_eq!(session.working().height(), 2);
        assert_eq!(session.original().width(), 4);
        assert_eq!(session.original().height(), 3);
        assert_ne!(session.working().checksum(), checksum);
        assert_eq!(session.working().pixel(0, 0), original.bitmap().pixel(1, 1));
        assert_eq!(session.working().pixel(1, 1), original.bitmap().pixel(2, 2));
    }

    #[test]
    fn mask_zeroes_alpha_outside_a_rect_and_keeps_rgb() {
        let original = Original::new(sample_bitmap());
        let mut session = Session::begin(&original);

        let result = session.apply(rect_mask()).unwrap();
        assert!(result.succeeded);
        assert_eq!(result.action, ACTION_MASK);
        assert_eq!(session.working().width(), 4);
        assert_eq!(session.working().height(), 3);
        assert_ne!(session.working().checksum(), original.checksum());

        for y in 0..3 {
            for x in 0..4 {
                let before = original.bitmap().pixel(x, y).unwrap();
                let after = session.working().pixel(x, y).unwrap();
                assert_eq!([after[0], after[1], after[2]], [before[0], before[1], before[2]]);
                let expected_alpha = if (1..3).contains(&x) && (1..3).contains(&y) {
                    before[3]
                } else {
                    0
                };
                assert_eq!(after[3], expected_alpha);
            }
        }
    }

    #[test]
    fn inverted_ellipse_mask_keeps_only_pixels_outside_the_shape() {
        let bitmap = Bitmap::solid(5, 5, [10, 20, 30, 255]).unwrap();
        let original = Original::new(bitmap);
        let mut session = Session::begin(&original);
        let edit = Edit::Mask {
            shape: MaskShape::Ellipse {
                cx: 2,
                cy: 2,
                rx: 1,
                ry: 1,
            },
            invert: true,
        };

        session.apply(edit).unwrap();
        for y in 0..5 {
            for x in 0..5 {
                let inside = (x as i64 - 2).pow(2) + (y as i64 - 2).pow(2) <= 1;
                let expected = if inside { 0 } else { 255 };
                assert_eq!(session.working().pixel(x, y).unwrap()[3], expected);
            }
        }
        assert_eq!(session.working().pixel(1, 1).unwrap()[3], 255);
    }

    #[test]
    fn color_adjust_changes_visible_pixels_deterministically() {
        let original = Original::new(sample_bitmap());
        let mut first = Session::begin(&original);
        let mut second = Session::begin(&original);

        let result = first.apply(color_edit()).unwrap();
        assert!(result.succeeded);
        assert_eq!(result.action, ACTION_COLOR_ADJUST);
        assert_ne!(first.working().checksum(), original.checksum());
        assert_eq!(first.working().width(), 4);
        assert_eq!(first.working().height(), 3);

        second.apply(color_edit()).unwrap();
        assert_eq!(first.working().pixels(), second.working().pixels());
        for y in 0..3 {
            for x in 0..4 {
                assert_eq!(
                    first.working().pixel(x, y).unwrap()[3],
                    original.bitmap().pixel(x, y).unwrap()[3]
                );
            }
        }
        assert_eq!(first.working().pixel(0, 0), original.bitmap().pixel(0, 0));
    }

    #[test]
    fn color_adjust_clamps_channels_and_supports_identity_and_grayscale() {
        let pixel = Bitmap::new(1, 1, vec![200, 100, 50, 255]).unwrap();
        let original = Original::new(pixel);
        let mut session = Session::begin(&original);

        session
            .apply(Edit::ColorAdjust {
                brightness: 0,
                contrast: 0,
                saturation: 0,
            })
            .unwrap();
        assert_eq!(session.working().pixels(), original.bitmap().pixels());

        session
            .apply(Edit::ColorAdjust {
                brightness: 0,
                contrast: 0,
                saturation: -100,
            })
            .unwrap();
        assert_eq!(session.working().pixel(0, 0), Some([124, 124, 124, 255]));

        session.cancel();
        session
            .apply(Edit::ColorAdjust {
                brightness: -100,
                contrast: -100,
                saturation: -100,
            })
            .unwrap();
        assert_eq!(session.working().pixel(0, 0), Some([0, 0, 0, 255]));

        session.cancel();
        session
            .apply(Edit::ColorAdjust {
                brightness: 100,
                contrast: 100,
                saturation: 100,
            })
            .unwrap();
        assert_eq!(session.working().pixel(0, 0), Some([255, 255, 255, 255]));
    }

    #[test]
    fn original_bytes_and_checksum_never_change_across_edits_undo_and_cancel() {
        let original = Original::new(sample_bitmap());
        let bytes = original.bitmap().pixels().to_vec();
        let checksum = original.checksum();
        let mut session = Session::begin(&original);

        session
            .apply(Edit::Crop {
                x: 0,
                y: 0,
                width: 3,
                height: 2,
            })
            .unwrap();
        session.apply(rect_mask()).unwrap();
        session.apply(color_edit()).unwrap();
        assert!(session.undo());
        assert_eq!(original.bitmap().pixels(), bytes.as_slice());
        assert_eq!(original.checksum(), checksum);
        assert_eq!(session.original().pixels(), bytes.as_slice());

        session.cancel();
        assert_eq!(original.bitmap().pixels(), bytes.as_slice());
        assert_eq!(original.checksum(), checksum);
        assert_eq!(session.original_snapshot().unwrap().checksum(), checksum);
    }

    #[test]
    fn cancel_discards_every_edit_and_the_undo_stack() {
        let original = Original::new(sample_bitmap());
        let mut session = Session::begin(&original);

        session
            .apply(Edit::Crop {
                x: 1,
                y: 0,
                width: 3,
                height: 3,
            })
            .unwrap();
        session.apply(rect_mask()).unwrap();
        session.apply(color_edit()).unwrap();
        assert_eq!(session.history_len(), 3);
        assert!(session.can_undo());

        session.cancel();
        assert_eq!(session.working().pixels(), original.bitmap().pixels());
        assert_eq!(session.working().checksum(), original.checksum());
        assert_eq!(session.history_len(), 0);
        assert!(!session.can_undo());
        assert!(!session.undo());
    }

    #[test]
    fn undo_steps_back_to_original_and_repeats_safely() {
        let original = Original::new(sample_bitmap());
        let mut session = Session::begin(&original);
        let step1 = Edit::Crop {
            x: 0,
            y: 0,
            width: 4,
            height: 2,
        };
        let step2 = rect_mask();
        let step3 = color_edit();

        session.apply(step1.clone()).unwrap();
        let after1 = session.working().checksum();
        session.apply(step2.clone()).unwrap();
        let after2 = session.working().checksum();
        session.apply(step3.clone()).unwrap();
        let after3 = session.working().checksum();
        assert_eq!(session.history_len(), 3);

        assert!(session.undo());
        assert_eq!(session.working().checksum(), after2);
        assert_eq!(session.history_len(), 2);
        assert!(session.undo());
        assert_eq!(session.working().checksum(), after1);
        assert_eq!(session.history_len(), 1);
        assert!(session.undo());
        assert_eq!(session.working().checksum(), original.checksum());
        assert_eq!(session.working().pixels(), original.bitmap().pixels());
        assert_eq!(session.history_len(), 0);
        assert!(!session.can_undo());
        assert!(!session.undo());
        assert!(!session.undo());
        assert_eq!(session.working().pixels(), original.bitmap().pixels());

        session.apply(step1).unwrap();
        session.apply(step2).unwrap();
        session.apply(step3).unwrap();
        assert_eq!(session.working().checksum(), after3);
    }

    #[test]
    fn failed_edits_return_err_and_leave_the_working_copy_untouched() {
        let original = Original::new(sample_bitmap());
        let mut session = Session::begin(&original);
        let before = session.working().pixels().to_vec();
        let before_checksum = session.working().checksum();

        let bad_edits = vec![
            (
                Edit::Crop {
                    x: 0,
                    y: 0,
                    width: 0,
                    height: 2,
                },
                Failure::InvalidRect,
            ),
            (
                Edit::Crop {
                    x: 2,
                    y: 2,
                    width: 3,
                    height: 2,
                },
                Failure::OutOfBounds,
            ),
            (
                Edit::Crop {
                    x: u32::MAX,
                    y: 0,
                    width: 2,
                    height: 1,
                },
                Failure::OutOfBounds,
            ),
            (
                Edit::Mask {
                    shape: MaskShape::Rect {
                        x: 0,
                        y: 0,
                        width: 0,
                        height: 2,
                    },
                    invert: false,
                },
                Failure::InvalidRect,
            ),
            (
                Edit::Mask {
                    shape: MaskShape::Ellipse {
                        cx: 1,
                        cy: 1,
                        rx: 2,
                        ry: 0,
                    },
                    invert: true,
                },
                Failure::InvalidRect,
            ),
            (
                Edit::ColorAdjust {
                    brightness: 101,
                    contrast: 0,
                    saturation: 0,
                },
                Failure::InvalidParameter,
            ),
            (
                Edit::ColorAdjust {
                    brightness: 0,
                    contrast: -101,
                    saturation: 0,
                },
                Failure::InvalidParameter,
            ),
            (
                Edit::ColorAdjust {
                    brightness: 0,
                    contrast: 0,
                    saturation: i16::MIN,
                },
                Failure::InvalidParameter,
            ),
        ];

        for (edit, expected) in bad_edits {
            assert_eq!(session.apply(edit.clone()), Err(expected.clone()));
            assert_eq!(session.working().pixels(), before.as_slice());
            assert_eq!(session.working().checksum(), before_checksum);
            assert_eq!(session.history_len(), 0);
            assert!(!session.can_undo());
            let report = session.preview(&edit);
            assert!(!report.succeeded);
            assert_eq!(report.failure, Some(expected));
            assert_eq!(report.checksum, before_checksum);
        }

        // A valid edit after the refusals still pushes exactly one snapshot.
        session.apply(color_edit()).unwrap();
        assert_eq!(session.history_len(), 1);
        assert!(session.undo());
        assert_eq!(session.working().pixels(), before.as_slice());
    }

    #[test]
    fn empty_and_single_pixel_bitmaps_are_handled() {
        let empty = Original::new(Bitmap::EMPTY);
        let mut session = Session::begin(&empty);
        assert_eq!(session.working().width(), 0);
        assert_eq!(session.working().height(), 0);

        assert_eq!(
            session.apply(Edit::Crop {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            }),
            Err(Failure::OutOfBounds)
        );
        session.apply(rect_mask()).unwrap();
        session.apply(color_edit()).unwrap();
        assert_eq!(session.working().checksum(), empty.checksum());
        assert_eq!(session.history_len(), 2);
        assert!(session.undo());
        assert!(session.undo());
        assert!(!session.undo());

        let one = Original::new(Bitmap::solid(1, 1, [10, 20, 30, 255]).unwrap());
        let mut tiny = Session::begin(&one);
        assert_eq!(tiny.working().pixel(0, 0), Some([10, 20, 30, 255]));
        assert_eq!(tiny.working().pixel(1, 0), None);
        tiny.apply(Edit::Crop {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        })
        .unwrap();
        assert_eq!(tiny.working().checksum(), one.checksum());
        tiny.apply(Edit::Mask {
            shape: MaskShape::Rect {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
            invert: false,
        })
        .unwrap();
        assert_eq!(tiny.working().pixel(0, 0), Some([10, 20, 30, 255]));
        tiny.apply(Edit::Mask {
            shape: MaskShape::Rect {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
            invert: true,
        })
        .unwrap();
        assert_eq!(tiny.working().pixel(0, 0), Some([10, 20, 30, 0]));
        tiny.cancel();
        tiny.apply(Edit::ColorAdjust {
            brightness: 20,
            contrast: 0,
            saturation: 0,
        })
        .unwrap();
        assert_eq!(tiny.working().pixel(0, 0).unwrap()[3], 255);
        assert_ne!(tiny.working().checksum(), one.checksum());
    }

    #[test]
    fn edit_result_reports_action_success_and_failure() {
        let original = Original::new(sample_bitmap());
        let mut session = Session::begin(&original);

        let crop = Edit::Crop {
            x: 1,
            y: 1,
            width: 1,
            height: 1,
        };
        let crop_report = session.preview(&crop);
        assert_eq!(crop_report.action, "crop");
        assert!(crop_report.succeeded);
        assert_eq!(crop_report.failure, None);
        assert_eq!(session.apply(crop).unwrap(), crop_report);

        let mask = rect_mask();
        assert_eq!(action_name(&mask), "mask");
        let mask_report = session.apply(mask).unwrap();
        assert_eq!(mask_report.action, "mask");
        assert!(mask_report.succeeded);
        assert_eq!(mask_report.checksum, session.working().checksum());

        let adjust = color_edit();
        assert_eq!(action_name(&adjust), "color_adjust");
        let adjust_report = session.apply(adjust).unwrap();
        assert_eq!(adjust_report.action, "color_adjust");
        assert!(adjust_report.succeeded);
        assert_eq!(adjust_report.failure, None);

        let refused = Edit::Crop {
            x: 10,
            y: 0,
            width: 1,
            height: 1,
        };
        assert_eq!(session.apply(refused.clone()), Err(Failure::OutOfBounds));
        let refused_report = session.preview(&refused);
        assert_eq!(refused_report.action, "crop");
        assert!(!refused_report.succeeded);
        assert_eq!(refused_report.failure, Some(Failure::OutOfBounds));
        assert_eq!(refused_report.checksum, session.working().checksum());

        assert!(!Failure::InvalidRect.to_string().is_empty());
        assert!(!Failure::OutOfBounds.to_string().is_empty());
        assert!(!Failure::InvalidParameter.to_string().is_empty());
        assert!(!Failure::NoOriginal.to_string().is_empty());
    }

    #[test]
    fn session_without_original_refuses_edits() {
        let mut session = Session::empty();
        assert_eq!(session.original(), &Bitmap::EMPTY);
        assert_eq!(session.working(), &Bitmap::EMPTY);
        assert_eq!(session.original_snapshot(), None);
        assert_eq!(session.history_len(), 0);
        assert!(!session.can_undo());
        assert!(!session.undo());

        let edit = color_edit();
        assert_eq!(session.apply(edit.clone()), Err(Failure::NoOriginal));
        let report = session.preview(&edit);
        assert_eq!(report.action, ACTION_COLOR_ADJUST);
        assert!(!report.succeeded);
        assert_eq!(report.failure, Some(Failure::NoOriginal));
        session.cancel();
        assert_eq!(session.working(), &Bitmap::EMPTY);
    }

    #[test]
    fn bitmap_construction_validates_buffer_and_dimensions() {
        assert_eq!(Bitmap::new(2, 2, vec![0; 15]), Err(Failure::InvalidParameter));
        assert_eq!(Bitmap::new(u32::MAX, u32::MAX, Vec::new()), Err(Failure::InvalidRect));
        let solid = Bitmap::solid(2, 2, [1, 2, 3, 4]).unwrap();
        assert_eq!(solid.pixels().len(), 16);
        assert_eq!(solid.pixel(0, 0), Some([1, 2, 3, 4]));
        assert_eq!(solid.pixel(2, 0), None);
        assert_eq!(solid.checksum(), fnv1a(solid.pixels()));
        assert_eq!(Bitmap::EMPTY.checksum(), FNV_OFFSET);
    }
}
