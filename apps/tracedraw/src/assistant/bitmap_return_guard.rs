//! H09: allow one verified H07 result through a live drawing / bitmap link.
//! The caller still confirms the target and runs the undoable document command.
use super::nondestruct_edit::{action_name, Bitmap, Edit};
use super::nondestruct_manifest::{
    sha256_hex, EditManifest, ManifestError, ALPHA_STRAIGHT, COLOR_BITS, COLOR_MODEL,
};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug)]
pub enum End {
    Drawing,
    Bitmap,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Rejection {
    Closed,
    Stale,
    SourceChanged,
    InvalidResult,
    Manifest(ManifestError),
}

struct Attempt {
    task: String,
    digest: String,
    source_hash: String,
    source_size: (u32, u32),
    result_size: (u32, u32),
    action: &'static str,
}

/// One in-memory link per drawing. Both ends start closed.
#[derive(Default)]
pub struct ReturnGuard {
    drawing_open: bool,
    bitmap_open: bool,
    pending: Option<Attempt>,
}

impl ReturnGuard {
    pub fn set_open(&mut self, end: End, open: bool) {
        match end {
            End::Drawing => self.drawing_open = open,
            End::Bitmap => self.bitmap_open = open,
        }
        if !open {
            self.pending = None;
        }
    }

    /// Start or supersede a request. Send the returned task id to the bitmap host.
    pub fn begin(
        &mut self,
        source: &Bitmap,
        digest: &str,
        edit: &Edit,
    ) -> Result<String, Rejection> {
        if !self.drawing_open || !self.bitmap_open {
            return Err(Rejection::Closed);
        }
        self.pending = None;
        if source.width() == 0 || source.height() == 0 {
            return Err(Rejection::SourceChanged);
        }
        // Recreating the link must not recycle a callback id in this process.
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let task = format!("bitmap-{}", NEXT.fetch_add(1, Ordering::Relaxed));
        let source_size = (source.width(), source.height());
        self.pending = Some(Attempt {
            task: task.clone(),
            digest: digest.to_owned(),
            source_hash: sha256_hex(source.pixels()),
            source_size,
            result_size: match edit {
                Edit::Crop { width, height, .. } => (*width, *height),
                _ => source_size,
            },
            action: action_name(edit),
        });
        Ok(task)
    }

    /// Call with the live source and capability digest just before applying.
    /// Malformed or unrelated replies cannot consume a newer task. Once a parsed
    /// reply matches, retry with a fresh task after any refusal.
    pub fn accept(
        &mut self,
        source: &Bitmap,
        digest: &str,
        json: &str,
        pixels: &Bitmap,
    ) -> Result<EditManifest, Rejection> {
        if !self.drawing_open || !self.bitmap_open {
            return Err(Rejection::Closed);
        }
        let active = self.pending.as_ref().ok_or(Rejection::Stale)?;
        let reply = EditManifest::parse(json).map_err(Rejection::Manifest)?;
        if reply.task != active.task {
            return Err(Rejection::Stale);
        }
        let active = self.pending.take().ok_or(Rejection::Stale)?;
        if active.digest != digest {
            return Err(Rejection::Manifest(ManifestError::CapabilityChanged));
        }
        if active.source_size != (source.width(), source.height())
            || active.source_hash != reply.original_sha256
        {
            return Err(Rejection::SourceChanged);
        }
        if !reply.succeeded
            || reply.reason.is_some()
            || reply.action != active.action
            || (reply.width_px, reply.height_px) != active.result_size
            || (pixels.width(), pixels.height()) != active.result_size
            || pixels.pixels().is_empty()
            || reply.alpha != ALPHA_STRAIGHT
            || reply.color.model != COLOR_MODEL
            || reply.color.bits != COLOR_BITS
            || reply.color.icc_sha256.is_some()
        {
            return Err(Rejection::InvalidResult);
        }
        reply
            .check(&active.task, digest, pixels.pixels(), source.pixels())
            .map_err(Rejection::Manifest)?;
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::nondestruct_edit::{Original, Session};
    use crate::assistant::nondestruct_manifest::from_result;

    fn ready() -> ReturnGuard {
        let mut link = ReturnGuard::default();
        link.set_open(End::Drawing, true);
        link.set_open(End::Bitmap, true);
        link
    }

    fn source() -> Bitmap {
        Bitmap::solid(3, 2, [90, 70, 50, 255]).unwrap()
    }

    fn request(link: &mut ReturnGuard) -> (EditManifest, Bitmap) {
        let edit = Edit::Crop {
            x: 1,
            y: 0,
            width: 2,
            height: 1,
        };
        let digest = sha256_hex(b"capabilities");
        let task = link.begin(&source(), &digest, &edit).unwrap();
        let mut session = Session::begin(&Original::new(source()));
        let result = session.apply(edit).unwrap();
        let reply = from_result(&session, &result, &task, &digest).unwrap();
        (reply, session.working().clone())
    }

    fn receive(
        link: &mut ReturnGuard,
        reply: &EditManifest,
        result: &Bitmap,
    ) -> Result<EditManifest, Rejection> {
        link.accept(
            &source(),
            &sha256_hex(b"capabilities"),
            &reply.to_json().unwrap(),
            result,
        )
    }

    #[test]
    fn closing_either_end_retires_its_task_even_after_reopening() {
        for end in [End::Drawing, End::Bitmap] {
            let mut link = ready();
            let (old, pixels) = request(&mut link);
            link.set_open(end, false);
            assert_eq!(receive(&mut link, &old, &pixels), Err(Rejection::Closed));
            link.set_open(end, true);
            assert_eq!(receive(&mut link, &old, &pixels), Err(Rejection::Stale));
            let (new, current) = request(&mut link);
            assert_ne!(new.task, old.task);
            assert_eq!(receive(&mut link, &old, &pixels), Err(Rejection::Stale));
            assert_eq!(receive(&mut link, &new, &current).unwrap(), new);
            assert_eq!(receive(&mut link, &new, &current), Err(Rejection::Stale));
        }
    }

    #[test]
    fn a_late_or_unparseable_reply_cannot_consume_a_new_task() {
        let mut link = ready();
        let (first, old) = request(&mut link);
        let (next, pixels) = request(&mut link);
        let digest = &next.capability_digest;
        assert_eq!(receive(&mut link, &first, &old), Err(Rejection::Stale));
        assert_eq!(
            link.accept(&source(), digest, "{", &pixels),
            Err(Rejection::Manifest(ManifestError::InvalidJson))
        );
        assert_eq!(receive(&mut link, &next, &pixels).unwrap(), next);
    }

    #[test]
    fn changing_a_single_pixel_or_the_returned_bytes_retires_the_request() {
        let mut link = ready();
        let (reply, pixels) = request(&mut link);
        let mut bytes = source().pixels().to_vec();
        bytes[0] ^= 1;
        let changed = Bitmap::new(3, 2, bytes).unwrap();
        let json = reply.to_json().unwrap();
        assert_eq!(
            link.accept(&changed, &reply.capability_digest, &json, &pixels),
            Err(Rejection::Manifest(ManifestError::OriginalReplaced))
        );
        assert_eq!(receive(&mut link, &reply, &pixels), Err(Rejection::Stale));
        let (retry, correct) = request(&mut link);
        let damaged = Bitmap::solid(2, 1, [42; 4]).unwrap();
        assert_eq!(
            receive(&mut link, &retry, &damaged),
            Err(Rejection::Manifest(ManifestError::ChecksumMismatch))
        );
        assert_eq!(receive(&mut link, &retry, &correct), Err(Rejection::Stale));
    }

    #[test]
    fn changed_source_cannot_be_rebound_by_a_matching_reply() {
        for changed in [
            Bitmap::solid(3, 2, [90, 70, 51, 255]).unwrap(),
            Bitmap::new(2, 3, source().pixels().to_vec()).unwrap(),
        ] {
            let mut link = ready();
            let (mut reply, pixels) = request(&mut link);
            reply.original_sha256 = sha256_hex(changed.pixels());
            let json = reply.to_json().unwrap();
            let digest = &reply.capability_digest;
            assert_eq!(
                link.accept(&changed, digest, &json, &pixels),
                Err(Rejection::SourceChanged)
            );
            assert_eq!(receive(&mut link, &reply, &pixels), Err(Rejection::Stale));
        }
    }

    #[test]
    fn renegotiation_rejects_even_a_reply_with_the_new_digest() {
        let mut link = ready();
        let (mut reply, pixels) = request(&mut link);
        let new_digest = sha256_hex(b"other capabilities");
        reply.capability_digest = new_digest.clone();
        let json = reply.to_json().unwrap();
        assert_eq!(
            link.accept(&source(), &new_digest, &json, &pixels),
            Err(Rejection::Manifest(ManifestError::CapabilityChanged))
        );
    }

    #[test]
    fn refused_and_corrupt_replies_never_reach_the_drawing_and_can_be_retried() {
        let mut link = ready();
        let mut drawing = source();
        for damage in [
            |m: &mut EditManifest| m.image_sha256 = sha256_hex(b"bad"),
            |m: &mut EditManifest| m.original_sha256 = sha256_hex(b"bad"),
            |m: &mut EditManifest| m.replace_original = true,
            |m: &mut EditManifest| m.succeeded = false,
            |m: &mut EditManifest| m.width_px += 1,
            |m: &mut EditManifest| m.action = "mask".into(),
        ] {
            let (mut reply, pixels) = request(&mut link);
            damage(&mut reply);
            if receive(&mut link, &reply, &pixels).is_ok() {
                drawing = pixels;
            }
            assert_eq!(drawing, source());
        }
        let (reply, pixels) = request(&mut link);
        receive(&mut link, &reply, &pixels).unwrap();
        drawing = pixels;
        assert_eq!((drawing.width(), drawing.height()), (2, 1));
    }
}
