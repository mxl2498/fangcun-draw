//! Image generation result ingestion (Q09).
//!
//! Image services answer with a picture in one of two ways (spec: 图片结果
//! 入库 Base64 与 URL 两类响应均能解码，恶意重定向被拒):
//! - inline base64 (`data[].b64_json`): plain base64 or a `data:image/...;base64,`
//!   address, decoded to the picture bytes;
//! - a link (`data[].url`): downloaded over HTTPS, with every redirect
//!   hop checked before it is requested. A hop to plain HTTP, another
//!   scheme, a loopback, private, link-local or numeric host, or a single
//!   label internal name is refused as [`IngestError::BlockedRedirect`];
//!   the loop never sends a request it has not checked first.
//!
//! Parameters: [`MAX_RESULT_IMAGES`] pictures per answer; [`MAX_IMAGE_BYTES`]
//! per picture; at most [`MAX_REDIRECTS`] redirects. The reply must carry
//! a picture signature (PNG, JPEG, GIF, WebP or BMP); a link answer whose
//! content type is not `image/*` is refused. No key travels with the
//! link request and no signed link is kept in the result: an
//! [`IngestedImage`] carries only bytes, format and where it came from
//! ([`ImageSource`]).
//!
//! The network boundary is [`ImageFetcher`]: the desktop build provides
//! [`NetFetcher`] (one GET per hop, redirects not followed by the agent),
//! and tests use an offline fake that records the URLs it was asked for.

use base64::Engine as _;
use serde_json::Value;

/// The most bytes one picture may have.
pub const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;
/// The most pictures one answer may hold.
pub const MAX_RESULT_IMAGES: usize = 8;
/// The most redirects followed for one picture link.
pub const MAX_REDIRECTS: usize = 3;
/// The longest accepted picture link, in characters.
pub const MAX_URL_CHARS: usize = 2048;

/// The picture formats an answer may carry, recognised by signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpeg,
    Gif,
    WebP,
    Bmp,
}

impl ImageFormat {
    /// The format's short name.
    pub fn name(self) -> &'static str {
        match self {
            ImageFormat::Png => "PNG",
            ImageFormat::Jpeg => "JPEG",
            ImageFormat::Gif => "GIF",
            ImageFormat::WebP => "WebP",
            ImageFormat::Bmp => "BMP",
        }
    }

    /// The format of `bytes` from its signature, when it is one we take.
    pub fn detect(bytes: &[u8]) -> Option<ImageFormat> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(ImageFormat::Png)
        } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            Some(ImageFormat::Jpeg)
        } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            Some(ImageFormat::Gif)
        } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            Some(ImageFormat::WebP)
        } else if bytes.starts_with(b"BM") {
            Some(ImageFormat::Bmp)
        } else {
            None
        }
    }
}

/// Where an ingested picture came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageSource {
    /// A plain base64 string in the answer.
    Base64,
    /// A `data:image/...;base64,...` address in the answer.
    DataUrl,
    /// A link downloaded over HTTPS.
    Url,
}

/// One picture that was decoded and checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestedImage {
    pub bytes: Vec<u8>,
    pub format: ImageFormat,
    pub source: ImageSource,
}

/// Why an answer could not be ingested.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IngestError {
    /// The service answered with a non-success status.
    Http(u16),
    /// The answer is not JSON, or has no usable data list.
    UnreadableReply,
    /// The answer holds no picture and no link.
    NoImage,
    /// The answer holds more than [`MAX_RESULT_IMAGES`] pictures.
    TooManyImages,
    /// A picture or its downloaded body is larger than [`MAX_IMAGE_BYTES`].
    TooLarge,
    /// A `data:` address is not `data:image/...;base64,...`.
    BadDataUrl,
    /// The base64 text could not be decoded.
    BadBase64,
    /// The bytes carry no supported picture signature.
    UnsupportedFormat,
    /// A link is not an HTTPS address or is malformed.
    BadUrl,
    /// A link names a loopback, private, link-local or numeric host, or a
    /// single-label internal name.
    BlockedHost,
    /// A redirect points to a refused place (plain HTTP, another scheme,
    /// or a blocked host).
    BlockedRedirect,
    /// More than [`MAX_REDIRECTS`] redirects were asked for.
    TooManyRedirects,
    /// A redirect had no Location, or one that could not be resolved.
    BadRedirect,
    /// A link answered with a content type that is not `image/*`.
    BadContentType,
    /// The link could not be fetched at all.
    Fetch(String),
}

impl IngestError {
    /// What kind of failure this is, without anything secret in it.
    ///
    /// The text of a [`IngestError::Fetch`] failure is the text of the
    /// network error, and that text may hold the link that was asked for,
    /// a key or a signed path. So the kind is named and the text is left
    /// out: a message for the user says what went wrong, never what was
    /// asked for.
    pub fn kind(&self) -> IngestErrorKind {
        match self {
            IngestError::Http(_) => IngestErrorKind::Http,
            IngestError::UnreadableReply => IngestErrorKind::UnreadableReply,
            IngestError::NoImage => IngestErrorKind::NoImage,
            IngestError::TooManyImages => IngestErrorKind::TooManyImages,
            IngestError::TooLarge => IngestErrorKind::TooLarge,
            IngestError::BadDataUrl => IngestErrorKind::BadDataUrl,
            IngestError::BadBase64 => IngestErrorKind::BadBase64,
            IngestError::UnsupportedFormat => IngestErrorKind::UnsupportedFormat,
            IngestError::BadUrl => IngestErrorKind::BadUrl,
            IngestError::BlockedHost => IngestErrorKind::BlockedHost,
            IngestError::BlockedRedirect => IngestErrorKind::BlockedRedirect,
            IngestError::TooManyRedirects => IngestErrorKind::TooManyRedirects,
            IngestError::BadRedirect => IngestErrorKind::BadRedirect,
            IngestError::BadContentType => IngestErrorKind::BadContentType,
            IngestError::Fetch(_) => IngestErrorKind::Fetch,
        }
    }
}

/// The kind of an [`IngestError`], with no text of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestErrorKind {
    /// The service answered with a non-success status.
    Http,
    /// The answer is not JSON, or has no usable data list.
    UnreadableReply,
    /// The answer holds no picture and no link.
    NoImage,
    /// The answer holds more than [`MAX_RESULT_IMAGES`] pictures.
    TooManyImages,
    /// A picture or its downloaded body is larger than [`MAX_IMAGE_BYTES`].
    TooLarge,
    /// A `data:` address is not `data:image/...;base64,...`.
    BadDataUrl,
    /// The base64 text could not be decoded.
    BadBase64,
    /// The bytes carry no supported picture signature.
    UnsupportedFormat,
    /// A link is not an HTTPS address or is malformed.
    BadUrl,
    /// A link names a refused host.
    BlockedHost,
    /// A redirect points to a refused place.
    BlockedRedirect,
    /// More than [`MAX_REDIRECTS`] redirects were asked for.
    TooManyRedirects,
    /// A redirect had no Location, or one that could not be resolved.
    BadRedirect,
    /// A link answered with a content type that is not `image/*`.
    BadContentType,
    /// The link could not be fetched at all.
    Fetch,
}

/// One answer to a GET made while following a picture link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchReply {
    pub status: u16,
    /// The `Location` header of a redirect, when present.
    pub location: Option<String>,
    /// The `Content-Type` header, when present.
    pub content_type: Option<String>,
    /// The body; a real fetcher stops at [`MAX_IMAGE_BYTES`] + 1 bytes.
    pub body: Vec<u8>,
}

/// The network boundary of link ingestion: one GET, redirects not
/// followed by the implementation.
pub trait ImageFetcher {
    fn get(&self, url: &str) -> Result<FetchReply, String>;
}

/// Decode an image generation answer (OpenAI-compatible `data` entries
/// with `b64_json` or `url`) into pictures, in order.
///
/// Inline base64 needs no network. Links are fetched after their URL is
/// checked, and each redirect is checked before the next request. The
/// first failing picture fails the whole answer: nothing partial is
/// returned as if it were complete.
pub fn ingest_result<F: ImageFetcher>(
    fetcher: &F,
    body: &str,
) -> Result<Vec<IngestedImage>, IngestError> {
    enum Raw<'a> {
        Inline(&'a str),
        Url(&'a str),
    }
    let root: Value = serde_json::from_str(body).map_err(|_| IngestError::UnreadableReply)?;
    let items = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(IngestError::NoImage)?;
    let mut entries: Vec<Raw> = Vec::new();
    for item in items {
        let Some(object) = item.as_object() else {
            continue;
        };
        let inline = object
            .get("b64_json")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let url = object
            .get("url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(text) = inline {
            entries.push(Raw::Inline(text));
        } else if let Some(link) = url {
            entries.push(Raw::Url(link));
        }
    }
    if entries.is_empty() {
        return Err(IngestError::NoImage);
    }
    if entries.len() > MAX_RESULT_IMAGES {
        return Err(IngestError::TooManyImages);
    }
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        match entry {
            Raw::Inline(text) => out.push(decode_inline(text)?),
            Raw::Url(link) => out.push(fetch_picture(fetcher, link)?),
        }
    }
    Ok(out)
}

/// Decode inline base64 or a `data:` address and check the picture it
/// carries.
fn decode_inline(text: &str) -> Result<IngestedImage, IngestError> {
    let (payload, source) = if let Some(rest) = text.strip_prefix("data:") {
        let (meta, data) = rest.split_once(',').ok_or(IngestError::BadDataUrl)?;
        let meta = meta.to_ascii_lowercase();
        if !meta.starts_with("image/") || !meta.contains(";base64") {
            return Err(IngestError::BadDataUrl);
        }
        (data, ImageSource::DataUrl)
    } else {
        (text, ImageSource::Base64)
    };
    let bytes = decode_base64(payload)?;
    finish(bytes, source)
}

/// Decode base64 in any of the usual alphabets, ignoring whitespace, and
/// refuse a payload that could exceed the byte limit before decoding.
fn decode_base64(text: &str) -> Result<Vec<u8>, IngestError> {
    use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
    let cleaned: String = text.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if cleaned.is_empty() {
        return Err(IngestError::BadBase64);
    }
    if cleaned.len() > MAX_IMAGE_BYTES / 3 * 4 + 16 {
        return Err(IngestError::TooLarge);
    }
    let bytes = [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD]
        .iter()
        .find_map(|engine| engine.decode(&cleaned).ok())
        .ok_or(IngestError::BadBase64)?;
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(IngestError::TooLarge);
    }
    Ok(bytes)
}

fn finish(bytes: Vec<u8>, source: ImageSource) -> Result<IngestedImage, IngestError> {
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(IngestError::TooLarge);
    }
    let format = ImageFormat::detect(&bytes).ok_or(IngestError::UnsupportedFormat)?;
    Ok(IngestedImage {
        bytes,
        format,
        source,
    })
}

/// Download one link, checking its URL and every redirect before sending
/// the request for it.
fn fetch_picture<F: ImageFetcher>(fetcher: &F, url: &str) -> Result<IngestedImage, IngestError> {
    validate_public_url(url)?;
    let mut current = url.trim().to_string();
    for hop in 0..=MAX_REDIRECTS {
        let reply = fetcher.get(&current).map_err(IngestError::Fetch)?;
        if (300..400).contains(&reply.status) {
            if hop == MAX_REDIRECTS {
                return Err(IngestError::TooManyRedirects);
            }
            let location = reply.location.as_deref().ok_or(IngestError::BadRedirect)?;
            let next = resolve_location(&current, location)?;
            validate_public_url(&next).map_err(|_| IngestError::BlockedRedirect)?;
            current = next;
            continue;
        }
        if !(200..300).contains(&reply.status) {
            return Err(IngestError::Http(reply.status));
        }
        if let Some(content_type) = &reply.content_type {
            let mime = content_type
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if !mime.starts_with("image/") {
                return Err(IngestError::BadContentType);
            }
        }
        if reply.body.len() > MAX_IMAGE_BYTES {
            return Err(IngestError::TooLarge);
        }
        let format = ImageFormat::detect(&reply.body).ok_or(IngestError::UnsupportedFormat)?;
        return Ok(IngestedImage {
            bytes: reply.body,
            format,
            source: ImageSource::Url,
        });
    }
    Err(IngestError::TooManyRedirects)
}

/// Resolve a `Location` against `base`, refusing a non-HTTPS scheme as a
/// redirect to a refused place.
fn resolve_location(base: &str, location: &str) -> Result<String, IngestError> {
    let loc = location.trim();
    if loc.is_empty() || loc.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(IngestError::BadRedirect);
    }
    if let Some((scheme, _)) = loc.split_once("://") {
        if scheme.eq_ignore_ascii_case("https") {
            return Ok(loc.to_string());
        }
        return Err(IngestError::BlockedRedirect);
    }
    let Some((_, rest)) = base.split_once("://") else {
        return Err(IngestError::BadRedirect);
    };
    let authority = match rest.find(|c| c == '/' || c == '?' || c == '#') {
        Some(index) => &rest[..index],
        None => rest,
    };
    if authority.is_empty() {
        return Err(IngestError::BadRedirect);
    }
    if let Some(host_rest) = loc.strip_prefix("//") {
        return Ok(format!("https://{host_rest}"));
    }
    if loc.starts_with('/') {
        return Ok(format!("https://{authority}{loc}"));
    }
    let scheme_end = base.find("://").map(|i| i + 3).ok_or(IngestError::BadRedirect)?;
    let base_no_query = base
        .split(|c| c == '?' || c == '#')
        .next()
        .unwrap_or(base);
    let after_scheme = &base_no_query[scheme_end..];
    match after_scheme.rfind('/') {
        Some(index) => {
            let prefix = &base_no_query[..scheme_end + index + 1];
            Ok(format!("{prefix}{loc}"))
        }
        None => Ok(format!("{base_no_query}/{loc}")),
    }
}

/// Check a picture link: HTTPS only, no user info, no control text, a
/// public host (no loopback, private, link-local, multicast or numeric
/// address forms) and a bounded length.
fn validate_public_url(url: &str) -> Result<(), IngestError> {
    let url = url.trim();
    if url.is_empty() || url.chars().count() > MAX_URL_CHARS {
        return Err(IngestError::BadUrl);
    }
    if url
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return Err(IngestError::BadUrl);
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return Err(IngestError::BadUrl);
    };
    if !scheme.eq_ignore_ascii_case("https") {
        return Err(IngestError::BadUrl);
    }
    let rest = rest.split('#').next().unwrap_or(rest);
    let authority = match rest.find(|c| c == '/' || c == '?') {
        Some(index) => &rest[..index],
        None => rest,
    };
    if authority.is_empty() || authority.contains('@') {
        return Err(IngestError::BadUrl);
    }
    let (host, port_text, bracketed) = if let Some(after) = authority.strip_prefix('[') {
        let Some(close) = after.find(']') else {
            return Err(IngestError::BadUrl);
        };
        let host = &after[..close];
        let tail = &after[close + 1..];
        let port = if tail.is_empty() {
            None
        } else if let Some(port) = tail.strip_prefix(':') {
            Some(port)
        } else {
            return Err(IngestError::BadUrl);
        };
        (host, port, true)
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port), false),
            None => (authority, None, false),
        }
    };
    if let Some(port) = port_text {
        if port.is_empty() || !port.chars().all(|c| c.is_ascii_digit()) {
            return Err(IngestError::BadUrl);
        }
        match port.parse::<u16>() {
            Ok(1..=65535) => {}
            _ => return Err(IngestError::BadUrl),
        }
    }
    if host.is_empty() {
        return Err(IngestError::BadUrl);
    }
    if bracketed {
        let address = host
            .parse::<std::net::Ipv6Addr>()
            .map_err(|_| IngestError::BadUrl)?;
        if blocked_ipv6(address) {
            return Err(IngestError::BlockedHost);
        }
        return Ok(());
    }
    if !host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return Err(IngestError::BadUrl);
    }
    let host = host.to_ascii_lowercase();
    let host = host.trim_end_matches('.');
    if host.is_empty() {
        return Err(IngestError::BadUrl);
    }
    if host == "localhost"
        || host.ends_with(".localhost")
        || host == "ip6-localhost"
        || host == "ip6-loopback"
        || host.ends_with(".local")
    {
        return Err(IngestError::BlockedHost);
    }
    let last = host.rsplit('.').next().unwrap_or(host);
    if last.chars().all(|c| c.is_ascii_digit()) {
        // Numeric host names are ambiguous addresses (127.1, 0x7f000001,
        // 2130706433, 10.0.0.1): only a plain dotted-decimal public IPv4
        // address is taken.
        let address = host
            .parse::<std::net::Ipv4Addr>()
            .map_err(|_| IngestError::BlockedHost)?;
        if blocked_ipv4(address) {
            return Err(IngestError::BlockedHost);
        }
    } else if host.starts_with("0x") || last.starts_with("0x") {
        return Err(IngestError::BlockedHost);
    }
    if !host.contains('.') {
        // A single-label name is an internal host, not a public service.
        return Err(IngestError::BlockedHost);
    }
    Ok(())
}

fn blocked_ipv4(address: std::net::Ipv4Addr) -> bool {
    let o = address.octets();
    address.is_loopback()
        || address.is_private()
        || address.is_link_local()
        || address.is_multicast()
        || address.is_unspecified()
        || o[0] == 0
        || (o[0] == 100 && (o[1] & 0xc0) == 64)
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        || (o[0] == 198 && (o[1] & 0xfe) == 18)
        || o[0] >= 240
}

fn blocked_ipv6(address: std::net::Ipv6Addr) -> bool {
    let o = address.octets();
    if address.is_loopback() || address.is_unspecified() || address.is_multicast() {
        return true;
    }
    // Unique local fc00::/7, link-local fe80::/10 and site-local fec0::/10.
    if (o[0] & 0xfe) == 0xfc {
        return true;
    }
    if o[0] == 0xfe && (o[1] & 0xc0) == 0x80 {
        return true;
    }
    if o[0] == 0xfe && (o[1] & 0xc0) == 0xc0 {
        return true;
    }
    // IPv4-mapped ::ffff:a.b.c.d and IPv4-compatible ::a.b.c.d.
    if o[0..10].iter().all(|b| *b == 0)
        && ((o[10] == 0xff && o[11] == 0xff) || (o[10] == 0 && o[11] == 0))
    {
        let mapped = std::net::Ipv4Addr::new(o[12], o[13], o[14], o[15]);
        if blocked_ipv4(mapped) {
            return true;
        }
    }
    false
}

/// The real fetcher on desktop: one GET per hop, redirects not followed
/// by the agent so each `Location` is checked here, reading at most
/// [`MAX_IMAGE_BYTES`] + 1 bytes.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, Default)]
pub struct NetFetcher;

#[cfg(not(target_arch = "wasm32"))]
impl ImageFetcher for NetFetcher {
    fn get(&self, url: &str) -> Result<FetchReply, String> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(60)))
            .tls_config(crate::net::tls_config())
            .build()
            .into();
        let resp = agent
            .get(url)
            .config()
            .max_redirects(0)
            .http_status_as_error(false)
            .build()
            .header(
                "User-Agent",
                concat!("FangcunDraw/", env!("CARGO_PKG_VERSION")),
            )
            .header("Accept", "image/*")
            .call()
            .map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        let location = resp
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let content_type = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let body = resp
            .into_body()
            .with_config()
            .limit(MAX_IMAGE_BYTES as u64 + 1)
            .read_to_vec()
            .map_err(|e| e.to_string())?;
        Ok(FetchReply {
            status,
            location,
            content_type,
            body,
        })
    }
}

/// The browser build has no synchronous fetcher; link results cannot be
/// downloaded there yet.
#[cfg(target_arch = "wasm32")]
#[derive(Debug, Clone, Copy, Default)]
pub struct NetFetcher;

#[cfg(target_arch = "wasm32")]
impl ImageFetcher for NetFetcher {
    fn get(&self, _url: &str) -> Result<FetchReply, String> {
        Err("the browser build has no synchronous image fetcher".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;
    use std::cell::RefCell;
    use std::collections::VecDeque;

    struct FakeFetcher {
        replies: RefCell<VecDeque<Result<FetchReply, String>>>,
        asked: RefCell<Vec<String>>,
    }

    impl FakeFetcher {
        fn new(replies: Vec<Result<FetchReply, String>>) -> FakeFetcher {
            FakeFetcher {
                replies: RefCell::new(replies.into()),
                asked: RefCell::new(Vec::new()),
            }
        }

        fn asked(&self) -> Vec<String> {
            self.asked.borrow().clone()
        }
    }

    impl ImageFetcher for FakeFetcher {
        fn get(&self, url: &str) -> Result<FetchReply, String> {
            self.asked.borrow_mut().push(url.to_string());
            self.replies
                .borrow_mut()
                .pop_front()
                .unwrap_or_else(|| Err("no more replies".to_string()))
        }
    }

    fn png() -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend_from_slice(b"png-body");
        bytes
    }

    fn jpeg() -> Vec<u8> {
        let mut bytes = vec![0xFF, 0xD8, 0xFF];
        bytes.extend_from_slice(b"jpeg-body");
        bytes
    }

    fn webp() -> Vec<u8> {
        let mut bytes = b"RIFF".to_vec();
        bytes.extend_from_slice(&[0, 0, 0, 0]);
        bytes.extend_from_slice(b"WEBP");
        bytes.extend_from_slice(b"webp-body");
        bytes
    }

    fn b64(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    fn reply(
        status: u16,
        content_type: Option<&str>,
        location: Option<&str>,
        body: Vec<u8>,
    ) -> Result<FetchReply, String> {
        Ok(FetchReply {
            status,
            location: location.map(str::to_string),
            content_type: content_type.map(str::to_string),
            body,
        })
    }

    fn redirect(location: &str) -> Result<FetchReply, String> {
        reply(302, None, Some(location), Vec::new())
    }

    fn result_with(field: &str, value: &str) -> String {
        format!(r#"{{"data":[{{"{field}":"{value}"}}]}}"#)
    }

    /// Base64, data-URL, URL-alphabet and whitespace-padded pictures all
    /// decode, with no network for inline ones.
    #[test]
    fn base64_and_data_url_results_are_decoded() {
        let data_url = format!("data:image/png;base64,{}", b64(&jpeg()));
        let body = format!(
            r#"{{"data":[{{"b64_json":"{}"}},{{"b64_json":"{}"}},{{"b64_json":"{}"}}]}}"#,
            b64(&png()),
            data_url,
            b64(&webp())
        );
        let fetcher = FakeFetcher::new(Vec::new());
        let images = ingest_result(&fetcher, &body).expect("three pictures");
        assert_eq!(images.len(), 3);
        assert_eq!(images[0].format, ImageFormat::Png);
        assert_eq!(images[0].source, ImageSource::Base64);
        assert_eq!(images[1].format, ImageFormat::Jpeg);
        assert_eq!(images[1].source, ImageSource::DataUrl);
        assert_eq!(images[2].format, ImageFormat::WebP);
        assert_eq!(images[2].source, ImageSource::Base64);
        assert!(fetcher.asked().is_empty(), "no request for inline pictures");

        // URL-safe alphabet without padding and with line breaks.
        let url_safe = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(png());
        let wrapped = format!("{}\n\n{}", &url_safe[..4], &url_safe[4..]);
        let body = serde_json::json!({"data": [{"b64_json": wrapped}]}).to_string();
        let image = ingest_result(&fetcher, &body).expect("url-safe base64");
        assert_eq!(image[0].format, ImageFormat::Png);
    }

    /// A URL result is downloaded with a GET carrying nothing secret and
    /// decoded into a picture.
    #[test]
    fn a_url_result_is_downloaded_and_decoded() {
        let fetcher = FakeFetcher::new(vec![reply(200, Some("image/png"), None, png())]);
        let body = result_with("url", "https://images.example.com/out/1.png");
        let images = ingest_result(&fetcher, &body).expect("a picture");
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].format, ImageFormat::Png);
        assert_eq!(images[0].source, ImageSource::Url);
        assert_eq!(images[0].bytes, png());
        assert_eq!(fetcher.asked(), vec!["https://images.example.com/out/1.png"]);
    }

    /// A redirect on the same public host is followed after resolving it.
    #[test]
    fn redirects_are_followed_after_each_target_is_checked() {
        let fetcher = FakeFetcher::new(vec![
            redirect("/cdn/2.png"),
            redirect("https://img.example.com/final.png"),
            reply(200, Some("image/jpeg; charset=binary"), None, jpeg()),
        ]);
        let body = result_with("url", "https://images.example.com/a/1.png");
        let images = ingest_result(&fetcher, &body).expect("a picture after redirects");
        assert_eq!(images[0].format, ImageFormat::Jpeg);
        assert_eq!(
            fetcher.asked(),
            vec![
                "https://images.example.com/a/1.png",
                "https://images.example.com/cdn/2.png",
                "https://img.example.com/final.png",
            ]
        );
    }

    /// Redirects to plain HTTP, other schemes or blocked hosts are refused
    /// before a second request is sent.
    #[test]
    fn malicious_redirects_are_refused() {
        for location in [
            "http://images.example.com/x.png",
            "http://127.0.0.1/x.png",
            "https://127.0.0.1/x.png",
            "https://localhost/x.png",
            "https://10.0.0.8/x.png",
            "https://172.16.5.4/x.png",
            "https://192.168.1.5/x.png",
            "https://[::1]/x.png",
            "https://[fe80::1]/x.png",
            "//192.168.1.5/x.png",
            "file:///C:/secret.png",
            "gopher://127.0.0.1:70/x",
        ] {
            let fetcher = FakeFetcher::new(vec![redirect(location)]);
            let body = result_with("url", "https://images.example.com/start.png");
            let error = ingest_result(&fetcher, &body).expect_err(location);
            assert_eq!(error, IngestError::BlockedRedirect, "{location}");
            assert_eq!(fetcher.asked().len(), 1, "{location}: no request to {location}");
        }
    }

    /// A redirect without a location, or more than the allowed hops, is
    /// refused.
    #[test]
    fn a_bad_redirect_or_too_many_redirects_is_refused() {
        let fetcher = FakeFetcher::new(vec![reply(302, None, None, Vec::new())]);
        let body = result_with("url", "https://images.example.com/a.png");
        assert_eq!(
            ingest_result(&fetcher, &body),
            Err(IngestError::BadRedirect)
        );

        let fetcher = FakeFetcher::new(vec![
            redirect("/1.png"),
            redirect("/2.png"),
            redirect("/3.png"),
            redirect("/4.png"),
            reply(200, Some("image/png"), None, png()),
        ]);
        assert_eq!(
            ingest_result(&fetcher, &body),
            Err(IngestError::TooManyRedirects)
        );
        assert_eq!(fetcher.asked().len(), MAX_REDIRECTS + 1);
    }

    /// A link to a private, loopback, numeric or internal host, or a
    /// non-HTTPS link, is refused before any request.
    #[test]
    fn private_or_insecure_links_are_refused_before_a_request() {
        for (url, expected) in [
            ("http://images.example.com/a.png", IngestError::BadUrl),
            ("https://user:pass@images.example.com/a.png", IngestError::BadUrl),
            ("https://images.example.com:0/a.png", IngestError::BadUrl),
            ("https://images.example.com:abc/a.png", IngestError::BadUrl),
            ("https://localhost/a.png", IngestError::BlockedHost),
            ("https://app.localhost/a.png", IngestError::BlockedHost),
            ("https://printer.local/a.png", IngestError::BlockedHost),
            ("https://intranet/a.png", IngestError::BlockedHost),
            ("https://10.1.2.3/a.png", IngestError::BlockedHost),
            ("https://127.0.0.1/a.png", IngestError::BlockedHost),
            ("https://127.1/a.png", IngestError::BlockedHost),
            ("https://2130706433/a.png", IngestError::BlockedHost),
            ("https://169.254.169.254/latest/meta-data", IngestError::BlockedHost),
            ("https://100.64.0.1/a.png", IngestError::BlockedHost),
            ("https://[::1]/a.png", IngestError::BlockedHost),
            ("https://[::ffff:127.0.0.1]/a.png", IngestError::BlockedHost),
            ("https://[fd00::1]/a.png", IngestError::BlockedHost),
        ] {
            let fetcher = FakeFetcher::new(Vec::new());
            let body = result_with("url", url);
            assert_eq!(ingest_result(&fetcher, &body), Err(expected), "{url}");
            assert!(fetcher.asked().is_empty(), "{url}");
        }
    }

    /// Non-image content types, bodies without a picture signature, HTTP
    /// errors and oversized bodies are refused.
    #[test]
    fn non_image_or_oversized_bodies_are_refused() {
        let body = result_with("url", "https://images.example.com/a.png");

        let fetcher = FakeFetcher::new(vec![reply(200, Some("text/html"), None, png())]);
        assert_eq!(
            ingest_result(&fetcher, &body),
            Err(IngestError::BadContentType)
        );

        let fetcher = FakeFetcher::new(vec![reply(200, Some("image/png"), None, b"<html>".to_vec())]);
        assert_eq!(
            ingest_result(&fetcher, &body),
            Err(IngestError::UnsupportedFormat)
        );

        let fetcher = FakeFetcher::new(vec![reply(404, Some("text/plain"), None, Vec::new())]);
        assert_eq!(ingest_result(&fetcher, &body), Err(IngestError::Http(404)));

        let big = vec![0u8; MAX_IMAGE_BYTES + 1];
        let fetcher = FakeFetcher::new(vec![reply(200, Some("image/png"), None, big)]);
        assert_eq!(ingest_result(&fetcher, &body), Err(IngestError::TooLarge));

        let fetcher = FakeFetcher::new(vec![reply(200, None, None, png())]);
        assert!(ingest_result(&fetcher, &body).is_ok(), "missing type sniffs bytes");

        let fetcher = FakeFetcher::new(vec![Err("the connection was refused".to_string())]);
        assert_eq!(
            ingest_result(&fetcher, &body),
            Err(IngestError::Fetch("the connection was refused".to_string()))
        );
    }

    /// Broken base64, bad data addresses, unknown signatures, missing
    /// pictures and too many pictures are refused with their own error.
    #[test]
    fn bad_inline_pictures_and_bad_answers_are_refused() {
        let fetcher = FakeFetcher::new(Vec::new());
        for text in [
            "not base64!",
            "data:image/png;base64",
            "data:text/plain;base64,AAAA",
            "data:image/png,AAAA",
        ] {
            let body = result_with("b64_json", text);
            let error = ingest_result(&fetcher, &body).expect_err(text);
            assert!(
                matches!(error, IngestError::BadBase64 | IngestError::BadDataUrl),
                "{text}: {error:?}"
            );
        }
        let body = result_with("b64_json", &b64(b"<html>not a picture"));
        assert_eq!(
            ingest_result(&fetcher, &body),
            Err(IngestError::UnsupportedFormat)
        );
        assert_eq!(
            ingest_result(&fetcher, "not json"),
            Err(IngestError::UnreadableReply)
        );
        assert_eq!(ingest_result(&fetcher, r#"{"data":[]}"#), Err(IngestError::NoImage));
        assert_eq!(
            ingest_result(&fetcher, r#"{"data":[{"b64_json":""}]}"#),
            Err(IngestError::NoImage)
        );
        let many: Vec<Value> = (0..=MAX_RESULT_IMAGES)
            .map(|_| serde_json::json!({"b64_json": b64(&png())}))
            .collect();
        let body = serde_json::json!({"data": many}).to_string();
        assert_eq!(
            ingest_result(&fetcher, &body),
            Err(IngestError::TooManyImages)
        );
    }

    fn gif() -> Vec<u8> {
        let mut bytes = b"GIF89a".to_vec();
        bytes.extend_from_slice(b"gif-body");
        bytes
    }

    /// Signature detection boundaries for every supported format.
    #[test]
    fn image_format_detection_handles_signature_boundaries() {
        assert_eq!(
            ImageFormat::detect(b"\x89PNG\r\n\x1a\n"),
            Some(ImageFormat::Png)
        );
        assert_eq!(ImageFormat::detect(b"\x89PNG\r\n\x1a"), None);
        assert_eq!(ImageFormat::detect(&[0xFF, 0xD8]), None);
        assert_eq!(ImageFormat::detect(&[0xFF, 0xD8, 0xFF]), Some(ImageFormat::Jpeg));
        assert_eq!(ImageFormat::detect(b"GIF87a"), Some(ImageFormat::Gif));
        assert_eq!(ImageFormat::detect(b"GIF89a"), Some(ImageFormat::Gif));
        assert_eq!(ImageFormat::detect(b"GIF88a"), None);
        assert_eq!(ImageFormat::detect(b"GIF8"), None);
        assert_eq!(ImageFormat::detect(b"RIFF\x00\x00\x00\x00WEB"), None);
        assert_eq!(
            ImageFormat::detect(b"RIFF\x00\x00\x00\x00WEBP"),
            Some(ImageFormat::WebP)
        );
        assert_eq!(ImageFormat::detect(b"RIFF\x00\x00\x00\x00WEBQ"), None);
        assert_eq!(ImageFormat::detect(b"RIFF"), None);
        assert_eq!(ImageFormat::detect(b"BM"), Some(ImageFormat::Bmp));
        assert_eq!(ImageFormat::detect(b"B"), None);
        assert_eq!(ImageFormat::detect(b""), None);
        assert_eq!(ImageFormat::detect(b"<html>"), None);
        assert_eq!(ImageFormat::Png.name(), "PNG");
        assert_eq!(ImageFormat::Jpeg.name(), "JPEG");
        assert_eq!(ImageFormat::Gif.name(), "GIF");
        assert_eq!(ImageFormat::WebP.name(), "WebP");
        assert_eq!(ImageFormat::Bmp.name(), "BMP");
    }

    /// Data addresses accept upper-case media types and parameters around
    /// `;base64`, while a missing comma or a non-image type is refused.
    #[test]
    fn data_urls_accept_case_and_parameter_variants() {
        let fetcher = FakeFetcher::new(Vec::new());
        let upper = format!("data:IMAGE/PNG;BASE64,{}", b64(&png()));
        let body = result_with("b64_json", &upper);
        let images = ingest_result(&fetcher, &body).expect("an upper-case data address");
        assert_eq!(images[0].format, ImageFormat::Png);
        assert_eq!(images[0].source, ImageSource::DataUrl);

        let parameterized = format!("data:image/jpeg;charset=binary;base64,{}", b64(&jpeg()));
        let body = result_with("b64_json", &parameterized);
        let images = ingest_result(&fetcher, &body).expect("a data address with parameters");
        assert_eq!(images[0].format, ImageFormat::Jpeg);
        assert_eq!(images[0].source, ImageSource::DataUrl);

        let after_base64 = format!("data:image/webp;base64;charset=utf-8,{}", b64(&webp()));
        let body = result_with("b64_json", &after_base64);
        let images = ingest_result(&fetcher, &body).expect("a base64 marker before parameters");
        assert_eq!(images[0].format, ImageFormat::WebP);
        assert_eq!(images[0].source, ImageSource::DataUrl);

        let raw = b64(&png());
        let wrapped = format!(
            "data:image/png;base64,{}\r\n{}\t{}",
            &raw[..4],
            &raw[4..8],
            &raw[8..]
        );
        let body = serde_json::json!({"data": [{"b64_json": &wrapped}]}).to_string();
        let images = ingest_result(&fetcher, &body).expect("wrapped data payload");
        assert_eq!(images[0].format, ImageFormat::Png);
        assert_eq!(images[0].source, ImageSource::DataUrl);
        assert!(fetcher.asked().is_empty(), "no request for data addresses");

        for (text, expected) in [
            ("data:image/png;base64,", IngestError::BadBase64),
            ("data:image/png;base64,!!!!", IngestError::BadBase64),
            ("data:image;base64,AAAA", IngestError::BadDataUrl),
            ("data:image/png;charset=utf-8,AAAA", IngestError::BadDataUrl),
            ("data:text/plain;base64,AAAA", IngestError::BadDataUrl),
            ("data:image/png;base64", IngestError::BadDataUrl),
            ("data:IMAGE/PNG;BASE64", IngestError::BadDataUrl),
            ("data:,AAAA", IngestError::BadDataUrl),
        ] {
            let body = result_with("b64_json", text);
            assert_eq!(ingest_result(&fetcher, &body), Err(expected), "{text}");
        }
    }

    /// Base64 payloads may carry tabs, CRLF and spaces, but a stray
    /// non-alphabet character or bad padding is refused.
    #[test]
    fn base64_whitespace_is_ignored_and_bad_characters_are_refused() {
        let fetcher = FakeFetcher::new(Vec::new());
        let raw = b64(&jpeg());
        let wrapped = format!(" {}\r\n \t{} \r\n", &raw[..6], &raw[6..]);
        let body = serde_json::json!({"data": [{"b64_json": &wrapped}]}).to_string();
        let images = ingest_result(&fetcher, &body).expect("wrapped base64");
        assert_eq!(images[0].format, ImageFormat::Jpeg);
        assert_eq!(images[0].bytes, jpeg());
        assert_eq!(images[0].source, ImageSource::Base64);

        let good = b64(&png());
        for bad in [
            format!("{good}!!!!"),
            format!("{good}*"),
            format!("{good}\u{00e9}"),
            "AAAAA".to_string(),
            "A".to_string(),
            "AA=A".to_string(),
        ] {
            let body = serde_json::json!({"data": [{"b64_json": &bad}]}).to_string();
            assert_eq!(
                ingest_result(&fetcher, &body),
                Err(IngestError::BadBase64),
                "{bad}"
            );
        }
    }

    /// Public HTTPS links accept mixed-case hosts, trailing dots, ports,
    /// bracketed public IPv6 addresses and the exact maximum length.
    #[test]
    fn accepted_public_https_links_are_bounded_at_the_edges() {
        for url in [
            "https://IMAGES.EXAMPLE.COM/Out.PNG",
            "https://images.example.com./a.png",
            "https://img_1.example.com/a.png",
            "https://images.example.com:1/a.png",
            "https://images.example.com:65535/a.png",
            "https://images.example.com?a=1",
            "https://images.example.com/a%20b.png",
            "https://[2001:db8::1]/a.png",
            "https://[2001:db8::1]:8443/a.png",
            "https://[::ffff:8.8.8.8]/a.png",
            "https://[2606:4700:4700::1111]/a.png",
            "https://1.1.1.1/a.png",
            "https://100.63.255.255/a.png",
            "https://100.128.0.1/a.png",
            "https://172.15.255.255/a.png",
            "https://172.32.0.1/a.png",
            "https://192.0.1.1/a.png",
            "https://198.17.255.255/a.png",
            "https://198.20.0.1/a.png",
            "https://223.255.255.255/a.png",
        ] {
            let fetcher = FakeFetcher::new(vec![reply(200, Some("image/png"), None, png())]);
            let body = result_with("url", url);
            let images = ingest_result(&fetcher, &body).expect(url);
            assert_eq!(images.len(), 1, "{url}");
            assert_eq!(images[0].format, ImageFormat::Png, "{url}");
            assert_eq!(images[0].source, ImageSource::Url, "{url}");
            assert_eq!(fetcher.asked(), vec![url.to_string()], "{url}");
        }

        // Surrounding whitespace on a link is trimmed before validation
        // and before the request.
        let fetcher = FakeFetcher::new(vec![reply(200, Some("image/png"), None, png())]);
        let body = serde_json::json!({"data": [{"url": "  https://images.example.com/a.png \n"}]})
            .to_string();
        let images = ingest_result(&fetcher, &body).expect("a trimmed link");
        assert_eq!(images[0].source, ImageSource::Url);
        assert_eq!(fetcher.asked(), vec!["https://images.example.com/a.png"]);

        let prefix = "https://images.example.com/";
        let exact = format!("{}{}", prefix, "a".repeat(MAX_URL_CHARS - prefix.len()));
        assert_eq!(exact.chars().count(), MAX_URL_CHARS);
        let fetcher = FakeFetcher::new(vec![reply(200, Some("image/png"), None, png())]);
        let body = result_with("url", &exact);
        let images = ingest_result(&fetcher, &body).expect("the maximum link length");
        assert_eq!(images[0].source, ImageSource::Url);
        assert_eq!(fetcher.asked(), vec![exact.clone()]);
        let too_long = format!("{exact}a");
        let fetcher = FakeFetcher::new(Vec::new());
        let body = result_with("url", &too_long);
        assert_eq!(ingest_result(&fetcher, &body), Err(IngestError::BadUrl));
        assert!(fetcher.asked().is_empty());
    }

    /// Malformed or non-HTTPS links are refused as `BadUrl` before a
    /// request is sent.
    #[test]
    fn malformed_or_plain_links_are_refused_before_a_request() {
        for bad in [
            "ftp://images.example.com/a.png",
            "http://images.example.com/a.png",
            "//images.example.com/a.png",
            "images.example.com/a.png",
            "https:/images.example.com/a.png",
            "https://",
            "https:///a.png",
            "https://user@images.example.com/a.png",
            "https://user:pass@images.example.com/a.png",
            "https://images.example.com\\a.png",
            "https://images.example.com/a b.png",
            "https://images.example.com/a\u{0001}.png",
            "https://images.example.com:0/a.png",
            "https://images.example.com:65536/a.png",
            "https://images.example.com:/a.png",
            "https://images.example.com:44a/a.png",
            "https://images.example.com:443:80/a.png",
            "https://:443/a.png",
            "https://./a.png",
            "https://exa*mple.com/a.png",
            "https://\u{4f8b}\u{5b50}.example.com/a.png",
            "https://[::1/a.png",
            "https://[::1]x/a.png",
            "https://[]/a.png",
            "https://[gg::1]/a.png",
            "https://[::1]:/a.png",
        ] {
            let fetcher = FakeFetcher::new(Vec::new());
            let body = serde_json::json!({"data": [{"url": bad}]}).to_string();
            assert_eq!(ingest_result(&fetcher, &body), Err(IngestError::BadUrl), "{bad}");
            assert!(fetcher.asked().is_empty(), "{bad}");
        }
    }

    /// Local, private, link-local, multicast, reserved and ambiguous
    /// numeric or IPv6-mapped hosts are refused as `BlockedHost`.
    #[test]
    fn blocked_host_variants_are_refused_before_a_request() {
        for url in [
            "https://localhost/a.png",
            "https://LOCALHOST/a.png",
            "https://localhost./a.png",
            "https://App.LocalHost/a.png",
            "https://localhost.:443/a.png",
            "https://ip6-localhost/a.png",
            "https://ip6-loopback/a.png",
            "https://printer.local/a.png",
            "https://router.LOCAL./a.png",
            "https://a.b.local/a.png",
            "https://intranet/a.png",
            "https://intranet./a.png",
            "https://myserver:8443/a.png",
            "https://0x7f000001/a.png",
            "https://example.0x10/a.png",
            "https://127.1/a.png",
            "https://127.0.0.1./a.png",
            "https://2130706433/a.png",
            "https://1.2.3.4.5/a.png",
            "https://256.0.0.1/a.png",
            "https://1.2.3.256/a.png",
            "https://0.0.0.0/a.png",
            "https://0.1.2.3/a.png",
            "https://10.0.0.1/a.png",
            "https://10.255.255.255/a.png",
            "https://100.64.0.1/a.png",
            "https://100.127.255.255/a.png",
            "https://127.0.0.1/a.png",
            "https://169.254.0.1/a.png",
            "https://172.16.0.1/a.png",
            "https://172.31.255.255/a.png",
            "https://192.0.0.1/a.png",
            "https://192.0.0.8/a.png",
            "https://192.168.0.1/a.png",
            "https://198.18.0.1/a.png",
            "https://198.19.255.255/a.png",
            "https://224.0.0.1/a.png",
            "https://239.255.255.255/a.png",
            "https://240.0.0.1/a.png",
            "https://255.255.255.255/a.png",
            "https://[::]/a.png",
            "https://[::1]/a.png",
            "https://[0:0:0:0:0:0:0:1]/a.png",
            "https://[fc00::1]/a.png",
            "https://[fdff::1]/a.png",
            "https://[fe80::1]/a.png",
            "https://[febf::1]/a.png",
            "https://[fec0::1]/a.png",
            "https://[feff::1]/a.png",
            "https://[ff02::1]/a.png",
            "https://[::ffff:127.0.0.1]/a.png",
            "https://[::ffff:10.0.0.1]/a.png",
            "https://[::ffff:192.168.1.1]/a.png",
            "https://[::ffff:7f00:1]/a.png",
            "https://[::127.0.0.1]/a.png",
            "https://[::10.0.0.1]/a.png",
        ] {
            let fetcher = FakeFetcher::new(Vec::new());
            let body = serde_json::json!({"data": [{"url": url}]}).to_string();
            assert_eq!(
                ingest_result(&fetcher, &body),
                Err(IngestError::BlockedHost),
                "{url}"
            );
            assert!(fetcher.asked().is_empty(), "{url}");
        }
    }

    /// Relative redirects resolve against the current hop, and exactly
    /// `MAX_REDIRECTS` redirects followed by a 200 succeeds.
    #[test]
    fn relative_redirects_resolve_against_the_current_hop() {
        let fetcher = FakeFetcher::new(vec![
            redirect("/root.png"),
            reply(200, Some("image/png"), None, png()),
        ]);
        let body = result_with("url", "https://images.example.com/a/start.png?token=abc");
        let images = ingest_result(&fetcher, &body).expect("root relative redirect");
        assert_eq!(images[0].source, ImageSource::Url);
        assert_eq!(
            fetcher.asked(),
            vec![
                "https://images.example.com/a/start.png?token=abc",
                "https://images.example.com/root.png",
            ]
        );

        // Three redirects are the limit and still succeed; a bare file
        // name stays in the directory of the current hop.
        let fetcher = FakeFetcher::new(vec![
            redirect("/a/b/1.png"),
            redirect("2.png"),
            redirect("sub/3.png"),
            reply(200, Some("image/png"), None, png()),
        ]);
        let body = result_with("url", "https://images.example.com/start.png");
        let images = ingest_result(&fetcher, &body).expect("three redirects");
        assert_eq!(images[0].format, ImageFormat::Png);
        assert_eq!(
            fetcher.asked(),
            vec![
                "https://images.example.com/start.png",
                "https://images.example.com/a/b/1.png",
                "https://images.example.com/a/b/2.png",
                "https://images.example.com/a/b/sub/3.png",
            ]
        );

        // A base without any path gets a slash before the relative target;
        // a protocol-relative target is upgraded to HTTPS.
        let fetcher = FakeFetcher::new(vec![
            redirect("first.png"),
            redirect("//cdn.example.com/second.png"),
            reply(200, Some("image/png"), None, png()),
        ]);
        let body = result_with("url", "https://images.example.com");
        assert!(ingest_result(&fetcher, &body).is_ok());
        assert_eq!(
            fetcher.asked(),
            vec![
                "https://images.example.com",
                "https://images.example.com/first.png",
                "https://cdn.example.com/second.png",
            ]
        );
    }

    /// HTTP status boundaries: 200 and 299 are success, 300 to 399 need a
    /// Location and are followed when present, other statuses are errors.
    #[test]
    fn http_status_boundaries_are_classified() {
        let body = result_with("url", "https://images.example.com/a.png");
        for status in [200u16, 201, 299] {
            let fetcher = FakeFetcher::new(vec![reply(status, Some("image/png"), None, png())]);
            let images = ingest_result(&fetcher, &body).expect("a success status");
            assert_eq!(images[0].format, ImageFormat::Png, "{status}");
        }
        for status in [100u16, 199, 400, 418, 500, 503] {
            let fetcher = FakeFetcher::new(vec![reply(status, Some("image/png"), None, png())]);
            assert_eq!(
                ingest_result(&fetcher, &body),
                Err(IngestError::Http(status)),
                "{status}"
            );
            assert_eq!(fetcher.asked().len(), 1, "{status}");
        }
        for status in [300u16, 307, 308, 399] {
            let fetcher = FakeFetcher::new(vec![
                reply(status, None, Some("/next.png"), Vec::new()),
                reply(200, Some("image/png"), None, png()),
            ]);
            let images = ingest_result(&fetcher, &body).expect("a redirect status");
            assert_eq!(images[0].format, ImageFormat::Png, "{status}");
            assert_eq!(fetcher.asked().len(), 2, "{status}");
        }
        for status in [300u16, 304, 399] {
            let fetcher = FakeFetcher::new(vec![reply(status, None, None, Vec::new())]);
            assert_eq!(
                ingest_result(&fetcher, &body),
                Err(IngestError::BadRedirect),
                "{status}"
            );
            assert_eq!(fetcher.asked().len(), 1, "{status}");
        }
    }

    /// Content-Type matching is case-insensitive, ignores parameters and
    /// surrounding spaces, and treats an empty or non-image type as an
    /// error; the format comes from the picture signature.
    #[test]
    fn content_type_parameters_and_case_are_handled() {
        let body = result_with("url", "https://images.example.com/a.png");
        for (content_type, bytes, format) in [
            ("IMAGE/PNG", png(), ImageFormat::Png),
            (" image/jpeg ; charset=utf-8 ", jpeg(), ImageFormat::Jpeg),
            ("image/webp;charset=binary", webp(), ImageFormat::WebP),
            ("image/gif;", gif(), ImageFormat::Gif),
            ("image/bmp", b"BMbmp-body".to_vec(), ImageFormat::Bmp),
        ] {
            let fetcher = FakeFetcher::new(vec![reply(200, Some(content_type), None, bytes)]);
            let images = ingest_result(&fetcher, &body).expect(content_type);
            assert_eq!(images[0].format, format, "{content_type}");
        }
        for content_type in [
            "",
            "   ",
            "; charset=binary",
            "image",
            "imagex/png",
            "text/html; charset=utf-8",
            "application/octet-stream",
        ] {
            let fetcher = FakeFetcher::new(vec![reply(200, Some(content_type), None, png())]);
            assert_eq!(
                ingest_result(&fetcher, &body),
                Err(IngestError::BadContentType),
                "{content_type}"
            );
        }
    }

    /// Inline pictures and links keep the answer order, an inline picture
    /// wins over a link in the same entry, and a blank inline field falls
    /// back to the link.
    #[test]
    fn mixed_results_keep_order_and_prefer_inline_data() {
        let fetcher = FakeFetcher::new(vec![reply(200, Some("image/jpeg"), None, jpeg())]);
        let gif_data_url = format!("data:image/gif;base64,{}", b64(&gif()));
        let body = serde_json::json!({"data": [
            {"b64_json": b64(&png())},
            {"url": "https://images.example.com/2.jpg"},
            {"b64_json": &gif_data_url},
        ]})
        .to_string();
        let images = ingest_result(&fetcher, &body).expect("three mixed pictures");
        assert_eq!(images.len(), 3);
        assert_eq!(images[0].format, ImageFormat::Png);
        assert_eq!(images[0].source, ImageSource::Base64);
        assert_eq!(images[1].format, ImageFormat::Jpeg);
        assert_eq!(images[1].source, ImageSource::Url);
        assert_eq!(images[1].bytes, jpeg());
        assert_eq!(images[2].format, ImageFormat::Gif);
        assert_eq!(images[2].source, ImageSource::DataUrl);
        assert_eq!(fetcher.asked(), vec!["https://images.example.com/2.jpg"]);

        let fetcher = FakeFetcher::new(Vec::new());
        let body = serde_json::json!({"data": [
            {
                "b64_json": b64(&png()),
                "url": "https://images.example.com/should-not-fetch.png",
            },
        ]})
        .to_string();
        let images = ingest_result(&fetcher, &body).expect("inline wins");
        assert_eq!(images[0].source, ImageSource::Base64);
        assert!(fetcher.asked().is_empty(), "the link is not fetched");

        let fetcher = FakeFetcher::new(vec![reply(200, Some("image/png"), None, png())]);
        let body = serde_json::json!({"data": [
            {"b64_json": "  ", "url": " https://images.example.com/fallback.png "},
        ]})
        .to_string();
        let images = ingest_result(&fetcher, &body).expect("link fallback");
        assert_eq!(images[0].source, ImageSource::Url);
        assert_eq!(
            fetcher.asked(),
            vec!["https://images.example.com/fallback.png"]
        );
    }

    /// A failing picture fails the whole answer: no partial list is
    /// returned and no request is made for a refused or invalid entry.
    #[test]
    fn a_failing_picture_fails_the_whole_answer_without_partial_output() {
        let fetcher = FakeFetcher::new(Vec::new());
        let body = serde_json::json!({"data": [
            {"b64_json": b64(&png())},
            {"b64_json": b64(b"<html>not a picture")},
        ]})
        .to_string();
        assert_eq!(
            ingest_result(&fetcher, &body),
            Err(IngestError::UnsupportedFormat)
        );
        assert!(fetcher.asked().is_empty());

        let body = serde_json::json!({"data": [
            {"url": "https://images.example.com/1.png"},
            {"url": "https://127.0.0.1/2.png"},
        ]})
        .to_string();
        let fetcher = FakeFetcher::new(vec![reply(200, Some("image/png"), None, png())]);
        assert_eq!(
            ingest_result(&fetcher, &body),
            Err(IngestError::BlockedHost)
        );
        assert_eq!(fetcher.asked(), vec!["https://images.example.com/1.png"]);

        let body = serde_json::json!({"data": [
            {"url": "https://images.example.com/1.png"},
            {"url": "https://images.example.com/2.png"},
        ]})
        .to_string();
        let fetcher = FakeFetcher::new(vec![
            reply(200, Some("image/png"), None, png()),
            reply(404, Some("text/plain"), None, Vec::new()),
        ]);
        assert_eq!(ingest_result(&fetcher, &body), Err(IngestError::Http(404)));
        assert_eq!(fetcher.asked().len(), 2);
    }

    /// Exactly the maximum number of pictures is accepted; one more is
    /// refused before any picture is decoded or any link requested.
    #[test]
    fn the_image_count_limit_is_checked_before_any_work() {
        let fetcher = FakeFetcher::new(Vec::new());
        let entries: Vec<Value> = (0..MAX_RESULT_IMAGES)
            .map(|_| serde_json::json!({"b64_json": b64(&png())}))
            .collect();
        let body = serde_json::json!({"data": entries}).to_string();
        let images = ingest_result(&fetcher, &body).expect("exactly the limit");
        assert_eq!(images.len(), MAX_RESULT_IMAGES);
        assert!(fetcher.asked().is_empty());

        let entries: Vec<Value> = (0..=MAX_RESULT_IMAGES)
            .map(|n| {
                if n == 0 {
                    serde_json::json!({"b64_json": "not base64!"})
                } else {
                    serde_json::json!({"url": format!("https://images.example.com/{n}.png")})
                }
            })
            .collect();
        let body = serde_json::json!({"data": entries}).to_string();
        let fetcher = FakeFetcher::new(Vec::new());
        assert_eq!(
            ingest_result(&fetcher, &body),
            Err(IngestError::TooManyImages)
        );
        assert!(
            fetcher.asked().is_empty(),
            "the count is refused before any fetch"
        );
    }

    /// Unreadable answers, missing data lists, blank fields, non-object
    /// entries and non-string values yield their own errors; non-object
    /// entries are skipped when a picture is present.
    #[test]
    fn unreadable_and_empty_answers_are_classified() {
        let fetcher = FakeFetcher::new(Vec::new());
        for body in [
            "null",
            "42",
            "\"text\"",
            "[]",
            "{\"data\":null}",
            "{\"data\":{}}",
            "{\"data\":\"x\"}",
            "{\"data\":[1,null,\"x\",[]]}",
            "{\"data\":[{\"b64_json\":\"   \"}]}",
            "{\"data\":[{\"url\":\" \\n\\t \"}]}",
            "{\"data\":[{\"b64_json\":42}]}",
            "{\"data\":[{\"b64_json\":{},\"url\":false}]}",
            "{\"data\":[{\"prompt\":\"a poster\"}]}",
        ] {
            assert_eq!(ingest_result(&fetcher, body), Err(IngestError::NoImage), "{body}");
        }
        for body in ["", "   ", "not json", "{", "{\"data\":[}", "{'data':[]}"] {
            assert_eq!(
                ingest_result(&fetcher, body),
                Err(IngestError::UnreadableReply),
                "{body}"
            );
        }
        let body =
            serde_json::json!({"data": [null, 7, "x", {"b64_json": b64(&png())}]}).to_string();
        let images = ingest_result(&fetcher, &body).expect("skips non-objects");
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].format, ImageFormat::Png);
        assert!(fetcher.asked().is_empty());
    }

    /// Redirect hops that error, carry whitespace in the target or point
    /// at a host the URL check refuses are refused before the next
    /// request; a padded Location and an upper-case HTTPS scheme are
    /// accepted.
    #[test]
    fn redirect_location_edge_cases_are_refused_or_trimmed() {
        let body = result_with("url", "https://images.example.com/start.png");
        for location in ["", "   ", "/a b.png", "/a\tb.png", "/a\u{0001}.png"] {
            let fetcher = FakeFetcher::new(vec![redirect(location)]);
            assert_eq!(
                ingest_result(&fetcher, &body),
                Err(IngestError::BadRedirect),
                "{location:?}"
            );
            assert_eq!(fetcher.asked().len(), 1, "{location:?}");
        }
        let fetcher = FakeFetcher::new(vec![
            redirect("  /cdn/x.png  "),
            redirect("  HTTPS://img.example.com/y.png  "),
            reply(200, Some("image/png"), None, png()),
        ]);
        assert!(ingest_result(&fetcher, &body).is_ok());
        assert_eq!(
            fetcher.asked(),
            vec![
                "https://images.example.com/start.png",
                "https://images.example.com/cdn/x.png",
                "HTTPS://img.example.com/y.png",
            ]
        );

        let fetcher = FakeFetcher::new(vec![
            redirect("/next.png"),
            Err("the connection was reset".to_string()),
        ]);
        assert_eq!(
            ingest_result(&fetcher, &body),
            Err(IngestError::Fetch("the connection was reset".to_string()))
        );
        assert_eq!(fetcher.asked().len(), 2);
    }

    /// Any URL check failure on a redirect target becomes `BlockedRedirect`
    /// and sends no further request.
    #[test]
    fn redirect_targets_with_invalid_or_blocked_urls_are_blocked_redirects() {
        for location in [
            "https://user:pass@images.example.com/x.png",
            "https://images.example.com:0/x.png",
            "https://images.example.com:70000/x.png",
            "https://exa*mple.com/x.png",
            "https://",
            "https://[::1/x.png",
            "https://[::1]x/x.png",
            "https://LOCALHOST./x.png",
            "//localhost/x.png",
            "https://[::ffff:7f00:1]/x.png",
            "https://100.127.255.255/x.png",
            "https://images.example.com\\x.png",
        ] {
            let fetcher = FakeFetcher::new(vec![redirect(location)]);
            let body = result_with("url", "https://images.example.com/start.png");
            assert_eq!(
                ingest_result(&fetcher, &body),
                Err(IngestError::BlockedRedirect),
                "{location}"
            );
            assert_eq!(fetcher.asked().len(), 1, "{location}");
        }
    }

    /// The kind of a failure names what went wrong and holds nothing
    /// secret: the text of a fetch failure may carry the link that was
    /// asked for, and the kind leaves it out.
    #[test]
    fn the_kind_of_a_failure_carries_no_text_of_its_own() {
        let cases = [
            (IngestError::Http(500), IngestErrorKind::Http),
            (
                IngestError::UnreadableReply,
                IngestErrorKind::UnreadableReply,
            ),
            (IngestError::NoImage, IngestErrorKind::NoImage),
            (
                IngestError::TooManyImages,
                IngestErrorKind::TooManyImages,
            ),
            (IngestError::TooLarge, IngestErrorKind::TooLarge),
            (IngestError::BadDataUrl, IngestErrorKind::BadDataUrl),
            (IngestError::BadBase64, IngestErrorKind::BadBase64),
            (
                IngestError::UnsupportedFormat,
                IngestErrorKind::UnsupportedFormat,
            ),
            (IngestError::BadUrl, IngestErrorKind::BadUrl),
            (IngestError::BlockedHost, IngestErrorKind::BlockedHost),
            (
                IngestError::BlockedRedirect,
                IngestErrorKind::BlockedRedirect,
            ),
            (
                IngestError::TooManyRedirects,
                IngestErrorKind::TooManyRedirects,
            ),
            (IngestError::BadRedirect, IngestErrorKind::BadRedirect),
            (
                IngestError::BadContentType,
                IngestErrorKind::BadContentType,
            ),
            (
                IngestError::Fetch("failed to GET https://images.example.com/a.png?key=SECRET".to_string()),
                IngestErrorKind::Fetch,
            ),
        ];
        for (error, kind) in cases {
            assert_eq!(error.kind(), kind);
        }
    }
}
