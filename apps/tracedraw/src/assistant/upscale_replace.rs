//! Offline, single-use approval of an upscaled or edited bitmap. Only confirmation edits the drawing.

use super::guard::{check_app, GuardPolicy};
use super::nondestruct_edit::Bitmap;
use super::nondestruct_manifest::{EditManifest, ALPHA_STRAIGHT, COLOR_BITS, COLOR_MODEL};
use super::snapshot::SelectionSnapshot;
use crate::app::App;
use crate::bitmap_fx;
use tracedraw_core::document::Shape;
use tracedraw_core::geometry::Rect;
use tracedraw_core::{Command, ShapeKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplaceError {
    Stale,
    InvalidSelection,
    Blocked,
    UnsupportedSource,
    InvalidScale,
    InvalidEdit,
    EncodingFailed,
    ApplyFailed,
}

/// The exact pixels offered for approval, bound to the original drawing and asset.
#[derive(Debug)]
pub struct PendingReplacement {
    snapshot: SelectionSnapshot,
    original: ShapeKind,
    replacement: ShapeKind,
}

impl PendingReplacement {
    /// For synchronous work only. Async callers must capture the selection before dispatch.
    pub fn prepare(app: &App, candidate: &Bitmap) -> Result<Self, ReplaceError> {
        Self::prepare_from(app, SelectionSnapshot::take(app), candidate)
    }

    /// Bind a completed result to the A05 snapshot taken before starting the job.
    pub fn prepare_from(
        app: &App,
        snapshot: SelectionSnapshot,
        candidate: &Bitmap,
    ) -> Result<Self, ReplaceError> {
        let shape = checked_target(app, &snapshot)?;
        let ShapeKind::Bitmap {
            rect,
            width_px,
            height_px,
            png,
            ..
        } = &shape.kind
        else {
            return Err(ReplaceError::InvalidSelection);
        };
        let (width, height) = (candidate.width(), candidate.height());
        let factor = width.checked_div(*width_px).ok_or(ReplaceError::InvalidScale)?;
        if factor < 2
            || *height_px == 0
            || width_px.checked_mul(factor) != Some(width)
            || height_px.checked_mul(factor) != Some(height)
        {
            return Err(ReplaceError::InvalidScale);
        }
        // A corrupt source or stale pixel dimensions cannot establish the scale.
        if bitmap_fx::decode(png).map(|image| image.dimensions()) != Some((*width_px, *height_px)) {
            return Err(ReplaceError::UnsupportedSource);
        }
        Self::encode(snapshot, &shape.kind, *rect, candidate)
    }

    /// Prepare an H07 edit against the selection captured at dispatch. Use the
    /// local task and capability digest, never values copied from the reply.
    pub fn prepare_edit_from(
        app: &App,
        snapshot: SelectionSnapshot,
        task: &str,
        digest: &str,
        manifest_json: &str,
        candidate: &Bitmap,
    ) -> Result<Self, ReplaceError> {
        let shape = checked_target(app, &snapshot)?;
        let ShapeKind::Bitmap {
            rect,
            width_px,
            height_px,
            png,
            ..
        } = &shape.kind
        else {
            return Err(ReplaceError::InvalidSelection);
        };
        let edit = EditManifest::parse(manifest_json).map_err(|_| ReplaceError::InvalidEdit)?;
        // H07 emits straight RGBA8. A crop can shrink the working copy before
        // masking or color adjustment, but no edit can enlarge the source.
        if !edit.succeeded
            || edit.reason.is_some()
            || edit.alpha != ALPHA_STRAIGHT
            || edit.color.model != COLOR_MODEL
            || edit.color.bits != COLOR_BITS
            || edit.color.icc_sha256.is_some()
            || edit.width_px != candidate.width()
            || edit.height_px != candidate.height()
            || !(1..=*width_px).contains(&edit.width_px)
            || !(1..=*height_px).contains(&edit.height_px)
        {
            return Err(ReplaceError::InvalidEdit);
        }
        // H07 checksums cover decoded pixels, not the encoded PNG file.
        let source = bitmap_fx::decode(png)
            .filter(|image| image.dimensions() == (*width_px, *height_px))
            .ok_or(ReplaceError::UnsupportedSource)?;
        edit.check(task, digest, candidate.pixels(), source.as_raw())
            .map_err(|_| ReplaceError::InvalidEdit)?;
        drop(source);
        Self::encode(snapshot, &shape.kind, *rect, candidate)
    }

    fn encode(
        snapshot: SelectionSnapshot,
        original: &ShapeKind,
        rect: Rect,
        candidate: &Bitmap,
    ) -> Result<Self, ReplaceError> {
        let (width, height) = (candidate.width(), candidate.height());
        let image = image::RgbaImage::from_raw(width, height, candidate.pixels().to_vec())
            .ok_or(ReplaceError::EncodingFailed)?;
        let encoded = bitmap_fx::encode(&image).ok_or(ReplaceError::EncodingFailed)?;
        Ok(Self {
            snapshot,
            original: original.clone(),
            replacement: ShapeKind::Bitmap {
                rect,
                width_px: width,
                height_px: height,
                png: encoded.into(),
                fx: None,
            },
        })
    }

    /// Commit one undo step and return the original asset only after success.
    pub fn confirm(self, app: &mut App) -> Result<ShapeKind, ReplaceError> {
        let shape = checked_target(app, &self.snapshot)?;
        if shape.kind != self.original {
            return Err(ReplaceError::Stale);
        }
        let command = Command::SetShapeKind {
            shape: shape.id,
            kind: self.replacement,
        };
        super::batch::atomic_edit(app, "Replace Image", |app| {
            app.engine.run(&command).map_err(|_| ReplaceError::ApplyFailed)
        })?;
        Ok(self.original)
    }

    /// Discard the prepared pixels without touching the document or history.
    pub fn cancel(self) {}
}

fn checked_target<'a>(app: &'a App, snapshot: &SelectionSnapshot) -> Result<&'a Shape, ReplaceError> {
    if !snapshot.still_holds(app) {
        return Err(ReplaceError::Stale);
    }
    let [target] = snapshot.objects.as_slice() else {
        return Err(ReplaceError::InvalidSelection);
    };
    let policy = GuardPolicy { allow_clip_members: true, ..GuardPolicy::default() };
    let layers = app.doc().layers_for_page(app.page).unwrap_or_default();
    if app.engine.in_preview()
        || super::guard::layer_holding(&layers, target.id).is_none()
        || !check_app(app, &policy).can_apply()
        || app.locked_ids().contains(&target.id)
    {
        return Err(ReplaceError::Blocked);
    }
    let mut child = target.id;
    for id in app.doc().ancestors(target.id).into_iter().rev() {
        let parent = app.doc().find_shape(id).ok_or(ReplaceError::Stale)?;
        if parent.locked || !parent.visible
            || !matches!(&parent.kind, ShapeKind::ClipFrame { frame, .. } if frame.id != child)
        {
            return Err(ReplaceError::Blocked);
        }
        child = id;
    }
    let shape = app.doc().find_shape(target.id).ok_or(ReplaceError::Stale)?;
    let ShapeKind::Bitmap { fx, .. } = &shape.kind else {
        return Err(ReplaceError::InvalidSelection);
    };
    // Never flatten a stack, leave a watcher active or reuse pixel-dependent metadata.
    if fx.is_some()
        || shape.raster_fx.is_some()
        || !shape.effects.is_empty()
        || !shape.parked_effects.is_empty()
        || shape.shadow.is_some()
        || shape.data.iter().any(|(key, _)| key == crate::package::LINK_KEY)
        || shape.cmyk_bitmap
        || shape.picture_inks.is_some()
        || shape.opacity_mask.is_some()
        || shape.bitmap_alpha_fill
    {
        return Err(ReplaceError::UnsupportedSource);
    }
    Ok(shape)
}

#[cfg(test)]
#[path = "upscale_replace_tests.rs"]
mod tests;
