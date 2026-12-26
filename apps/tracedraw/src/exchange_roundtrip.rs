//! Offline bitmap round trip. The temporary PNG lives only in memory.
//! A validated result is a candidate, never a write to the source document.

use crate::exchange_manifest::{
    sha256_hex, Alpha, ColorInfo, ColorModel, ExchangeManifest, ManifestError,
};
use std::{io::Cursor, sync::Arc};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Manifest(ManifestError),
    InvalidPng,
    Metadata,
    HostFailed,
    Expired,
    Stale,
}

#[derive(Debug, Clone)]
pub struct TemporaryPng {
    pub manifest: String,
    pub png: Vec<u8>,
    // Local identity distinguishes two sends even if task and contents match.
    ticket: Arc<ExchangeManifest>,
}

#[derive(Default)]
pub struct MockExchange {
    pending: Option<(Arc<ExchangeManifest>, u64)>,
}

impl MockExchange {
    /// A new attempt invalidates the previous one. Times use the same monotonic
    /// millisecond clock on the caller side. The host only borrows the input.
    pub fn send(
        &mut self,
        manifest: &str,
        source: &[u8],
        expires_ms: u64,
        edit: impl FnOnce(&[u8]) -> Option<Vec<u8>>,
    ) -> Result<TemporaryPng, Error> {
        self.pending = None;
        let mut result = ExchangeManifest::parse(manifest).map_err(Error::Manifest)?;
        if sha256_hex(source) != result.image_sha256 {
            return Err(Error::Manifest(ManifestError::ChecksumMismatch));
        }
        let (width, height, alpha, color) = inspect_png(source)?;
        if width != result.width_px
            || height != result.height_px
            || alpha != result.alpha
            || color != result.color
        {
            return Err(Error::Metadata);
        }

        let png = edit(source).ok_or(Error::HostFailed)?;
        // A crop may change the size. Bind the reply to the actual output.
        (
            result.width_px,
            result.height_px,
            result.alpha,
            result.color,
        ) = inspect_png(&png)?;
        result.image_sha256 = sha256_hex(&png);
        let manifest = result.to_json().map_err(Error::Manifest)?;
        let ticket = Arc::new(result);
        self.pending = Some((ticket.clone(), expires_ms));
        Ok(TemporaryPng {
            manifest,
            png,
            ticket,
        })
    }

    /// A stale delivery cannot consume a newer attempt. Consume the matching
    /// ticket even on failure, so retrying requires a fresh send.
    pub fn receive(
        &mut self,
        reply: TemporaryPng,
        now_ms: u64,
        current_digest: &str,
    ) -> Result<Vec<u8>, Error> {
        let (active, deadline) = self.pending.as_ref().ok_or(Error::Stale)?;
        if !Arc::ptr_eq(active, &reply.ticket) {
            return Err(Error::Stale);
        }
        let expired = now_ms >= *deadline;
        self.pending = None;
        if expired {
            return Err(Error::Expired);
        }
        let manifest = ExchangeManifest::parse(&reply.manifest).map_err(Error::Manifest)?;
        manifest
            .check(&reply.ticket.task, current_digest, &reply.png)
            .map_err(Error::Manifest)?;
        if manifest != *reply.ticket {
            return Err(Error::Stale);
        }
        Ok(reply.png)
    }
}

// Verify every row and the end marker, without allocating a second bitmap.
// This fixture exchanges single, direct-colour or grayscale PNGs only.
fn inspect_png(png: &[u8]) -> Result<(u32, u32, Alpha, ColorInfo), Error> {
    let mut cursor = Cursor::new(png);
    let mut decoder = png::Decoder::new(&mut cursor);
    decoder.set_ignore_text_chunk(true);
    let mut reader = decoder.read_info().map_err(|_| Error::InvalidPng)?;
    let info = reader.info();
    let (width, height) = (info.width, info.height);
    if info.animation_control.is_some()
        || info.trns.is_some()
        || u64::from(width) * u64::from(height) > tracedraw_render::MAX_PIXELS
    {
        return Err(Error::InvalidPng);
    }
    let (model, alpha) = match info.color_type {
        png::ColorType::Rgb => (ColorModel::Rgb, Alpha::None),
        png::ColorType::Rgba => (ColorModel::Rgb, Alpha::Straight),
        png::ColorType::Grayscale => (ColorModel::Gray, Alpha::None),
        png::ColorType::GrayscaleAlpha => (ColorModel::Gray, Alpha::Straight),
        png::ColorType::Indexed => return Err(Error::InvalidPng),
    };
    let bits = match info.bit_depth {
        png::BitDepth::Eight => 8,
        png::BitDepth::Sixteen => 16,
        _ => return Err(Error::InvalidPng),
    };
    let icc_sha256 = info.icc_profile.as_deref().map(sha256_hex);
    while reader.next_row().map_err(|_| Error::InvalidPng)?.is_some() {}
    reader.finish().map_err(|_| Error::InvalidPng)?;
    if cursor.position() != png.len() as u64 {
        return Err(Error::InvalidPng);
    }
    Ok((
        width,
        height,
        alpha,
        ColorInfo {
            model,
            bits,
            icc_sha256,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exchange_manifest::{capability_digest, ColorInfo};

    fn png(width: u32, value: u8) -> Vec<u8> {
        let mut buf = Vec::new();
        let mut encoder = png::Encoder::new(&mut buf, width, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&vec![value; 4 * width as usize])
            .unwrap();
        buf
    }

    fn request() -> ExchangeManifest {
        ExchangeManifest {
            task: "paint-7".into(),
            width_px: 2,
            height_px: 1,
            alpha: Alpha::Straight,
            color: ColorInfo {
                model: ColorModel::Rgb,
                bits: 8,
                icc_sha256: None,
            },
            capability_digest: capability_digest("{}").unwrap(),
            image_sha256: sha256_hex(&png(2, 8)),
        }
    }

    fn send(exchange: &mut MockExchange) -> TemporaryPng {
        exchange
            .send(&request().to_json().unwrap(), &png(2, 8), 100, |_| {
                Some(png(1, 9))
            })
            .unwrap()
    }

    #[test]
    fn temporary_png_and_result_manifest_match_without_replacing_source() {
        let mut exchange = MockExchange::default();
        let input = png(2, 8);
        let result = exchange
            .send(&request().to_json().unwrap(), &input, 100, |source| {
                assert_eq!(source, input);
                Some(png(1, 9))
            })
            .unwrap();
        let manifest = ExchangeManifest::parse(&result.manifest).unwrap();
        assert_eq!((manifest.width_px, manifest.height_px), (1, 1));
        manifest
            .check("paint-7", &request().capability_digest, &result.png)
            .unwrap();
        assert_eq!(
            exchange
                .receive(result, 99, &request().capability_digest)
                .unwrap(),
            png(1, 9)
        );
        assert_eq!(input, png(2, 8));
    }

    #[test]
    fn reused_task_id_cannot_revive_an_old_reply_or_consume_the_new_one() {
        let mut exchange = MockExchange::default();
        let old = send(&mut exchange);
        let current = send(&mut exchange);
        let digest = &request().capability_digest;
        assert_eq!(exchange.receive(old, 50, digest), Err(Error::Stale));
        let duplicate = current.clone();
        assert!(exchange.receive(current, 51, digest).is_ok());
        assert_eq!(exchange.receive(duplicate, 52, digest), Err(Error::Stale));
    }

    #[test]
    fn deadline_and_changed_capabilities_invalidate_the_reply() {
        let mut exchange = MockExchange::default();
        let expired = send(&mut exchange);
        assert_eq!(
            exchange.receive(expired, 100, &request().capability_digest),
            Err(Error::Expired)
        );
        let changed = send(&mut exchange);
        assert_eq!(
            exchange.receive(changed, 1, &sha256_hex(b"changed")),
            Err(Error::Manifest(ManifestError::CapabilityChanged))
        );
    }

    #[test]
    fn reject_a_wrong_task_corruption_and_substituted_manifest() {
        let mut exchange = MockExchange::default();
        let digest = &request().capability_digest;
        let mut wrong = send(&mut exchange);
        wrong.manifest = wrong.manifest.replace("paint-7", "older");
        assert_eq!(
            exchange.receive(wrong, 1, digest),
            Err(Error::Manifest(ManifestError::WrongTask))
        );
        let mut corrupt = send(&mut exchange);
        corrupt.png.pop();
        assert_eq!(
            exchange.receive(corrupt, 1, digest),
            Err(Error::Manifest(ManifestError::ChecksumMismatch))
        );
        let mut swapped = send(&mut exchange);
        swapped.manifest = request().to_json().unwrap();
        swapped.png = png(2, 8);
        assert_eq!(exchange.receive(swapped, 1, digest), Err(Error::Stale));
    }

    #[test]
    fn check_actual_png_before_dispatch_even_when_hash_matches() {
        let mut exchange = MockExchange::default();
        let reject = |_: &[u8]| panic!("sent invalid bitmap");
        let mut source = request();
        let png = png(2, 8);
        source.width_px = 3;
        assert_eq!(
            exchange
                .send(&source.to_json().unwrap(), &png, 10, reject)
                .unwrap_err(),
            Error::Metadata
        );
        source.width_px = 2;
        source.alpha = Alpha::None;
        assert_eq!(
            exchange
                .send(&source.to_json().unwrap(), &png, 10, reject)
                .unwrap_err(),
            Error::Metadata
        );
        let truncated = &png[..png.len() - 12];
        source = request();
        source.image_sha256 = sha256_hex(truncated);
        assert_eq!(
            exchange
                .send(&source.to_json().unwrap(), truncated, 10, reject)
                .unwrap_err(),
            Error::InvalidPng
        );
    }

    #[test]
    fn a_second_png_after_the_end_marker_is_not_part_of_the_image() {
        let bytes = [png(2, 8), png(2, 9)].concat();
        let mut source = request();
        source.image_sha256 = sha256_hex(&bytes);
        let error = MockExchange::default()
            .send(&source.to_json().unwrap(), &bytes, 10, |_| panic!("sent"))
            .unwrap_err();
        assert_eq!(error, Error::InvalidPng);
    }

    #[test]
    fn bad_input_missing_output_and_corrupt_result_leave_no_pending_image() {
        let mut exchange = MockExchange::default();
        let old = send(&mut exchange);
        let source = request().to_json().unwrap();
        let input = png(2, 8);
        assert_eq!(
            exchange
                .send(&source, &png(2, 9), 10, |_| panic!("sent"))
                .unwrap_err(),
            Error::Manifest(ManifestError::ChecksumMismatch)
        );
        assert_eq!(
            exchange.receive(old, 1, &request().capability_digest),
            Err(Error::Stale)
        );
        assert_eq!(
            exchange.send(&source, &input, 10, |_| None).unwrap_err(),
            Error::HostFailed
        );
        assert_eq!(
            exchange
                .send(&source, &input, 10, |_| Some(vec![0; 24]))
                .unwrap_err(),
            Error::InvalidPng
        );
        assert_eq!(
            exchange
                .send("{", &input, 10, |_| panic!("sent"))
                .unwrap_err(),
            Error::Manifest(ManifestError::Json)
        );
    }
}
