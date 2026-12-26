//! The candidate picture pool of AI Generate (E10).
//!
//! The pictures an image service answers with are kept here before they
//! go into the drawing (Q09 and Q10). A candidate holds the picture's
//! bytes, the width and height it has, where it came from (base64 in the
//! answer, a `data:` address, or a link downloaded over HTTPS) and the
//! parameters it was made with (the model, the prompt, the aspect ratio,
//! the style and the palette).
//!
//! The pool is pure logic: it holds the candidates and hands them back,
//! it never touches the drawing. Putting a candidate into the drawing is
//! [`crate::app::App::ai_place_candidate`], which builds a command and
//! runs it through the engine, so the drawing changes through the usual
//! history and one Ctrl+Z takes the picture out again.
//!
//! Nothing partial is ever kept: an answer is read whole or not at all
//! ([`crate::ai_image_result::ingest_result`] fails the whole answer at
//! the first picture that cannot be taken in), and a candidate enters the
//! pool only when its bytes carry a picture signature and its size is
//! known. So a refused redirect or a broken answer leaves the pool as it
//! was, with no half-made object left behind.

use crate::ai_image_result::{
    ImageFormat, ImageSource, IngestError, IngestErrorKind, IngestedImage,
};

/// The most candidates the pool keeps.
pub const MAX_CANDIDATES: usize = 32;

/// The longest a message for the user may be, in characters.
const MAX_MESSAGE_CHARS: usize = 200;

/// The parameters a picture was made with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CandidateParams {
    /// The model that made the picture.
    pub model: String,
    /// The prompt it was asked for.
    pub prompt: String,
    /// The aspect ratio it was asked for.
    pub aspect: String,
    /// The style it was asked for.
    pub style: Option<String>,
    /// The palette it was asked for.
    pub palette: Option<String>,
}

impl CandidateParams {
    /// A one-line summary of the parameters, for a tip or a status line.
    pub fn summary(&self) -> String {
        let mut parts: Vec<&str> = Vec::new();
        for part in [
            Some(self.model.as_str()),
            Some(self.aspect.as_str()),
            self.style.as_deref(),
            self.palette.as_deref(),
        ] {
            let Some(text) = part else {
                continue;
            };
            let text = text.trim();
            if !text.is_empty() {
                parts.push(text);
            }
        }
        parts.join(" / ")
    }
}

/// One picture waiting to go into the drawing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// The picture's bytes, as the service sent them.
    pub bytes: Vec<u8>,
    /// The picture's bytes as the PNG a bitmap object keeps.
    pub png: Vec<u8>,
    /// The picture's width in pixels.
    pub width: u32,
    /// The picture's height in pixels.
    pub height: u32,
    /// The format the bytes carry, by signature.
    pub format: ImageFormat,
    /// Where the picture came from.
    pub source: ImageSource,
    /// The parameters it was made with.
    pub params: CandidateParams,
}

impl Candidate {
    /// The picture's PNG, the encoding a bitmap object keeps, with the
    /// size it has.
    pub fn encoded(&self) -> (&[u8], u32, u32) {
        (self.png.as_slice(), self.width, self.height)
    }
}

/// The candidates waiting to go into the drawing, newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CandidatePool {
    candidates: Vec<Candidate>,
    /// The candidate picked in the pool, counting from the newest.
    pub selected: usize,
}

impl CandidatePool {
    /// An empty pool.
    pub fn new() -> CandidatePool {
        CandidatePool {
            candidates: Vec::new(),
        }
    }

    /// The candidates, newest first.
    pub fn candidates(&self) -> &[Candidate] {
        &self.candidates
    }

    /// How many candidates the pool holds.
    pub fn len(&self) -> usize {
        self.candidates.len()
    }

    /// Whether the pool holds no candidate.
    pub fn is_empty(&self) -> bool {
        self.candidates.is_empty()
    }

    /// The candidate at `index`, counting from the newest.
    pub fn get(&self, index: usize) -> Option<&Candidate> {
        self.candidates.get(index)
    }

    /// Take every candidate out of the pool.
    pub fn clear(&mut self) {
        self.candidates.clear();
        self.selected = 0;
    }

    /// Put a candidate in the pool, newest first. The pool keeps at most
    /// [`MAX_CANDIDATES`]; the oldest go out first.
    ///
    /// The picked candidate follows the new one, so the picture the user
    /// picked stays the picked one.
    pub fn push(&mut self, candidate: Candidate) {
        self.candidates.insert(0, candidate);
        self.candidates.truncate(MAX_CANDIDATES);
        self.selected = self.selected.saturating_add(1).min(self.candidates.len().saturating_sub(1));
    }

    /// Whether the pool holds a picture with these bytes already.
    pub fn holds_png(&self, png: &[u8]) -> bool {
        self.candidates.iter().any(|c| c.png == png)
    }

    /// Put an ingested picture in the pool, with the parameters it was
    /// made with.
    ///
    /// A picture whose width or height is not known, or whose bytes carry
    /// no picture signature, is refused: nothing half-made goes in. The
    /// picture is read once here, into the PNG a bitmap object keeps.
    pub fn push_ingested(
        &mut self,
        image: &IngestedImage,
        png: Vec<u8>,
        width: u32,
        height: u32,
        params: CandidateParams,
    ) -> Result<(), IngestError> {
        if width == 0 || height == 0 {
            return Err(IngestError::UnsupportedFormat);
        }
        if ImageFormat::detect(&image.bytes).is_none() {
            return Err(IngestError::UnsupportedFormat);
        }
        self.push(Candidate {
            bytes: image.bytes.clone(),
            png,
            width,
            height,
            format: image.format,
            source: image.source,
            params,
        });
        Ok(())
    }

    /// Put a picture that was made into the pool, with the parameters it
    /// was made with.
    ///
    /// A picture the pool holds already is not put in twice.
    pub fn push_made(
        &mut self,
        image: &crate::ai_image::GenImage,
        source: ImageSource,
        params: CandidateParams,
    ) {
        if image.width == 0 || image.height == 0 || image.png.is_empty() {
            return;
        }
        if self.holds_png(&image.png) {
            return;
        }
        self.push(Candidate {
            bytes: image.png.clone(),
            png: image.png.clone(),
            width: image.width,
            height: image.height,
            format: ImageFormat::Png,
            source,
            params,
        });
    }
}

/// The pictures of an answer of the image service.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq)]
pub enum AnswerPictures {
    /// The answer carries pictures the pool took in.
    Taken(Vec<crate::ai_image::GenImage>),
    /// The answer is of another shape (the Gemini one, whose pictures
    /// sit in the reply's parts): the usual reader takes it.
    Other,
    /// The answer was refused. The message says why, without the link,
    /// the key or the picture.
    Refused(String),
}

/// Whether the answer carries a picture link rather than the picture
/// itself.
///
/// An answer of the OpenAI shape holds a `data` list whose entries may
/// carry a `url`: such an answer is downloaded, with every hop of the
/// link checked before it is asked for (Q09). An answer that carries the
/// picture itself (base64, a `data:` address) needs no request.
pub fn answer_has_link(body: &str) -> bool {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(body) else {
        return false;
    };
    let Some(items) = root.get("data").and_then(serde_json::Value::as_array) else {
        return false;
    };
    items.iter().any(|item| {
        let inline = item
            .get("b64_json")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        let link = item
            .get("url")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        link && !inline
    })
}

/// Where the pictures of an answer came from.
///
/// A picture in a `data:` address is [`ImageSource::DataUrl`], a plain
/// base64 string is [`ImageSource::Base64`]. None when the answer holds
/// no picture of either kind.
pub fn answer_source(body: &str) -> Option<ImageSource> {
    let root: serde_json::Value = serde_json::from_str(body).ok()?;
    let mut source = None;
    if let Some(items) = root.get("data").and_then(serde_json::Value::as_array) {
        for item in items {
            let Some(text) = item
                .get("b64_json")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            source = Some(if text.to_ascii_lowercase().starts_with("data:") {
                ImageSource::DataUrl
            } else {
                ImageSource::Base64
            });
        }
    }
    if source.is_none() {
        if let Some(choices) = root.get("choices").and_then(serde_json::Value::as_array) {
            for choice in choices {
                let images = choice
                    .pointer("/message/images")
                    .and_then(serde_json::Value::as_array);
                for image in images.into_iter().flatten() {
                    if image
                        .pointer("/image_url/url")
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|u| u.starts_with("data:"))
                    {
                        source = Some(ImageSource::DataUrl);
                    }
                }
            }
        }
    }
    source
}

/// Read an answer of the image service into the pool.
///
/// The answer is read by [`crate::ai_image_result::ingest_result`], so a
/// base64 picture needs no request and a link is downloaded only after
/// every hop of it has been checked. The first picture that fails fails
/// the whole answer, so the pool keeps what it had and no half-made
/// object is left behind.
///
/// The fetcher is a parameter, so the tests answer from a prepared list
/// without touching the network. The running program reads a link on its
/// own thread (`App::ai_image_start_link`) and takes the pictures in
/// when they arrive.
#[cfg(test)]
pub fn answer_pictures<F: crate::ai_image_result::ImageFetcher>(
    fetcher: &F,
    body: &str,
    params: &CandidateParams,
    pool: &mut CandidatePool,
) -> AnswerPictures {
    let images = match crate::ai_image_result::ingest_result(fetcher, body) {
        Ok(images) => images,
        // An answer of another shape has no data list: the usual reader
        // takes it.
        Err(IngestError::NoImage) | Err(IngestError::UnreadableReply) => {
            return AnswerPictures::Other
        }
        Err(e) => return AnswerPictures::Refused(ingest_message(&e)),
    };
    let mut pictures = Vec::new();
    for image in &images {
        let Some((png, width, height)) = crate::ai_image::to_png(&image.bytes) else {
            continue;
        };
        if pool
            .push_ingested(image, png.clone(), width, height, params.clone())
            .is_ok()
        {
            pictures.push(crate::ai_image::GenImage {
                png,
                width,
                height,
            });
        }
    }
    AnswerPictures::Taken(pictures)
}

/// Read an answer of the image service into the pool, and say how many
/// pictures came in.
///
/// The fetcher is a parameter, so the tests answer from a prepared list
/// without touching the network.
#[cfg(test)]
pub fn ingest_into_pool<F: crate::ai_image_result::ImageFetcher>(
    fetcher: &F,
    body: &str,
    params: &CandidateParams,
    pool: &mut CandidatePool,
) -> Result<usize, IngestError> {
    let images = crate::ai_image_result::ingest_result(fetcher, body)?;
    let mut kept = 0usize;
    for image in &images {
        let Some((png, width, height)) = crate::ai_image::to_png(&image.bytes) else {
            continue;
        };
        if pool
            .push_ingested(image, png, width, height, params.clone())
            .is_ok()
        {
            kept += 1;
        }
    }
    Ok(kept)
}

/// Put pictures that were made into the pool, with the parameters they
/// were made with.
///
/// A picture that cannot be read is refused: nothing half-made goes in.
/// The pictures come in the order they were made, oldest first.
pub fn pictures_into_pool(
    files: &[Vec<u8>],
    params: &CandidateParams,
    pool: &mut CandidatePool,
    source: ImageSource,
) -> Vec<crate::ai_image::GenImage> {
    let mut pictures = Vec::new();
    for bytes in files {
        let Some((png, width, height)) = crate::ai_image::to_png(bytes) else {
            continue;
        };
        let image = IngestedImage {
            bytes: bytes.clone(),
            format: ImageFormat::detect(bytes).unwrap_or(ImageFormat::Png),
            source,
        };
        if pool
            .push_ingested(&image, png.clone(), width, height, params.clone())
            .is_ok()
        {
            pictures.push(crate::ai_image::GenImage {
                png,
                width,
                height,
            });
        }
    }
    pictures
}

/// Take the secret parts out of a message for the user.
///
/// A link may carry a signed path, a key may sit in the query, and the
/// answer itself holds the picture as base64: none of that belongs in a
/// message the user reads. So a link becomes `…`, a key or a token
/// becomes `***`, and a long run of base64 text is taken away. What is
/// left says what happened, not what was secret.
pub fn redact_message(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let mut words: Vec<String> = Vec::new();
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
        } else {
            word.push(ch);
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    for word in words {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&redact_word(&word));
    }
    if out.chars().count() > MAX_MESSAGE_CHARS {
        let cut: String = out.chars().take(MAX_MESSAGE_CHARS).collect();
        let mut cut = cut.trim_end().to_string();
        cut.push('…');
        return cut;
    }
    out
}

/// One word of a message, with the secret parts taken out.
fn redact_word(word: &str) -> String {
    let lower = word.to_ascii_lowercase();
    if lower.contains("://") {
        return "…".to_string();
    }
    if let Some((key, _)) = word.split_once('=') {
        let key_lower = key.to_ascii_lowercase();
        if key_lower.contains("key")
            || key_lower.contains("token")
            || key_lower.contains("secret")
            || key_lower.contains("signature")
            || key_lower.contains("password")
        {
            return format!("{key}=***");
        }
    }
    // A long run of base64 text is the picture itself: it is not shown.
    if word.len() >= 40 && word.chars().all(|c| c.is_ascii_alphanumeric() || "+/=" == c) {
        return "***".to_string();
    }
    word.to_string()
}

/// The message for an ingest failure, with the parts that could carry a
/// secret taken out.
///
/// A fetch failure carries the text of the network error, which may hold
/// the link that was asked for: only the kind of failure is kept, so the
/// message names the trouble and never the link, the key or the picture.
pub fn ingest_message(error: &IngestError) -> String {
    match error.kind() {
        IngestErrorKind::Http => {
            let IngestError::Http(status) = error else {
                return crate::i18n::tr("aigen.cand_error_unreadable");
            };
            crate::i18n::trf("aigen.cand_error_http", &[("s", &status.to_string())])
        }
        IngestErrorKind::UnreadableReply => crate::i18n::tr("aigen.cand_error_unreadable"),
        IngestErrorKind::NoImage => crate::i18n::tr("aigen.cand_error_no_image"),
        IngestErrorKind::TooManyImages => crate::i18n::tr("aigen.cand_error_too_many"),
        IngestErrorKind::TooLarge => crate::i18n::tr("aigen.cand_error_too_large"),
        IngestErrorKind::BadDataUrl => crate::i18n::tr("aigen.cand_error_bad_data"),
        IngestErrorKind::BadBase64 => crate::i18n::tr("aigen.cand_error_bad_base64"),
        IngestErrorKind::UnsupportedFormat => crate::i18n::tr("aigen.cand_error_format"),
        IngestErrorKind::BadUrl => crate::i18n::tr("aigen.cand_error_bad_url"),
        IngestErrorKind::BlockedHost => crate::i18n::tr("aigen.cand_error_blocked_host"),
        IngestErrorKind::BlockedRedirect => crate::i18n::tr("aigen.cand_error_blocked_redirect"),
        IngestErrorKind::TooManyRedirects => {
            crate::i18n::tr("aigen.cand_error_too_many_redirects")
        }
        IngestErrorKind::BadRedirect => crate::i18n::tr("aigen.cand_error_bad_redirect"),
        IngestErrorKind::BadContentType => crate::i18n::tr("aigen.cand_error_bad_type"),
        IngestErrorKind::Fetch => crate::i18n::tr("aigen.cand_error_fetch"),
    }
}

/// The parameters of the picture the session is asking for now.
pub fn current_params(app: &crate::app::App) -> CandidateParams {
    let mut params = CandidateParams {
        model: app.ai_image_prefs().map(|p| p.model()).unwrap_or_default(),
        prompt: app.ai_image.prompt.trim().to_string(),
        aspect: app.ai_image.aspect.ratio().to_string(),
        style: None,
        palette: None,
    };
    if let Some(index) = app.ai_image.style {
        if let Some((key, _)) = crate::ai_image::STYLES.get(index) {
            params.style = Some(crate::i18n::tr(key));
        }
    }
    if let Some(index) = app.ai_image.palette {
        if let Some((key, _, _)) = crate::ai_image::PALETTES.get(index) {
            params.palette = Some(crate::i18n::tr(key));
        }
    }
    params
}

impl crate::app::App {
    /// Put a candidate of the pool into the drawing.
    ///
    /// The picture goes in as a bitmap object through the usual command,
    /// so the drawing changes through its history and one Ctrl+Z takes it
    /// out again. The candidate stays in the pool, so it can be placed
    /// again.
    pub fn ai_place_candidate(&mut self, index: usize) -> Option<tracedraw_core::ShapeId> {
        let candidate = self.ai_candidates.get(index)?.clone();
        let (png, width, height) = candidate.encoded();
        self.place_png_at(
            png.to_vec(),
            width,
            height,
            Some(crate::i18n::tr("aiimg.object_name")),
            None,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_image_result::{FetchReply, ImageFetcher};
    use base64::Engine as _;
    use std::cell::RefCell;
    use std::collections::VecDeque;

    /// A fetcher that answers from a list of prepared replies and records
    /// the links it was asked for. No network is touched.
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

    /// A picture the program can read: a real PNG of a few pixels.
    fn picture(w: u32, h: u32) -> Vec<u8> {
        let mut img = image::RgbaImage::new(w, h);
        for pixel in img.pixels_mut() {
            pixel.0 = [20, 90, 200, 255];
        }
        crate::bitmap_fx::encode(&img).expect("a png")
    }

    fn b64(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    fn answer_with_base64() -> String {
        format!("{{\"data\":[{{\"b64_json\":\"{}\"}}]}}", b64(&picture(4, 3)))
    }

    fn answer_with_url(link: &str) -> String {
        format!("{{\"data\":[{{\"url\":\"{link}\"}}]}}")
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

    fn params() -> CandidateParams {
        CandidateParams {
            model: "image-model".to_string(),
            prompt: "a red bicycle".to_string(),
            aspect: "1:1".to_string(),
            style: None,
            palette: None,
        }
    }

    /// How many objects the drawing holds.
    fn shape_count(app: &crate::app::App) -> usize {
        app.doc().all_layers().map(|layer| layer.shapes.len()).sum()
    }

    #[test]
    fn a_base64_answer_fills_the_pool_with_one_candidate() {
        let fetcher = FakeFetcher::new(Vec::new());
        let mut pool = CandidatePool::new();
        let kept = ingest_into_pool(&fetcher, &answer_with_base64(), &params(), &mut pool)
            .expect("ingested");
        assert_eq!(kept, 1);
        assert_eq!(pool.len(), 1);
        let candidate = pool.get(0).expect("a candidate");
        assert_eq!((candidate.width, candidate.height), (4, 3));
        assert_eq!(candidate.source, ImageSource::Base64);
        assert_eq!(candidate.format, ImageFormat::Png);
        assert_eq!(candidate.params.prompt, "a red bicycle");
        // A base64 answer needs no request at all.
        assert!(fetcher.asked().is_empty());
    }

    #[test]
    fn a_link_answer_fills_the_pool_after_the_link_is_fetched() {
        let fetcher = FakeFetcher::new(vec![reply(200, Some("image/png"), None, picture(8, 6))
            .expect("a reply")]);
        let mut pool = CandidatePool::new();
        let kept = ingest_into_pool(
            &fetcher,
            &answer_with_url("https://images.example.com/a.png"),
            &params(),
            &mut pool,
        )
        .expect("ingested");
        assert_eq!(kept, 1);
        assert_eq!(pool.get(0).expect("a candidate").source, ImageSource::Url);
        assert_eq!(
            fetcher.asked(),
            vec!["https://images.example.com/a.png".to_string()]
        );
    }

    #[test]
    fn a_refused_redirect_leaves_the_pool_as_it_was() {
        let fetcher = FakeFetcher::new(vec![redirect("http://images.example.com/a.png")
            .expect("a reply")]);
        let mut pool = CandidatePool::new();
        let result = ingest_into_pool(
            &fetcher,
            &answer_with_url("https://images.example.com/a.png"),
            &params(),
            &mut pool,
        );
        assert_eq!(result.err(), Some(IngestError::BlockedRedirect));
        // Nothing half-made is left behind: the pool never grew.
        assert!(pool.is_empty());
        assert!(pool.candidates().is_empty());
    }

    #[test]
    fn a_refused_redirect_keeps_the_candidates_the_pool_already_had() {
        let fetcher = FakeFetcher::new(vec![redirect("https://127.0.0.1/a.png")
            .expect("a reply")]);
        let mut pool = CandidatePool::new();
        pool.push(Candidate {
            bytes: picture(2, 2),
            png: picture(2, 2),
            width: 2,
            height: 2,
            format: ImageFormat::Png,
            source: ImageSource::Base64,
            params: params(),
        });
        let result = ingest_into_pool(
            &fetcher,
            &answer_with_url("https://images.example.com/a.png"),
            &params(),
            &mut pool,
        );
        assert!(result.is_err());
        assert_eq!(pool.len(), 1);
    }

    #[test]
    fn a_private_address_is_refused_before_any_request_is_made() {
        let fetcher = FakeFetcher::new(vec![reply(200, Some("image/png"), None, picture(4, 4))
            .expect("a reply")]);
        let mut pool = CandidatePool::new();
        let result = ingest_into_pool(
            &fetcher,
            &answer_with_url("https://127.0.0.1/a.png"),
            &params(),
            &mut pool,
        );
        assert_eq!(result.err(), Some(IngestError::BlockedHost));
        assert!(fetcher.asked().is_empty());
        assert!(pool.is_empty());
    }

    #[test]
    fn a_refused_answer_says_why_without_the_link() {
        let fetcher = FakeFetcher::new(vec![redirect("http://images.example.com/a.png")
            .expect("a reply")]);
        let mut pool = CandidatePool::new();
        let answer = answer_pictures(
            &fetcher,
            &answer_with_url("https://images.example.com/a.png"),
            &params(),
            &mut pool,
        );
        match answer {
            AnswerPictures::Refused(message) => {
                assert!(!message.contains("images.example.com"));
                assert!(!message.contains("http"));
            }
            other => panic!("the answer was refused, not {:?}", other),
        }
        assert!(pool.is_empty());
    }

    #[test]
    fn an_answer_of_another_shape_is_left_to_the_usual_reader() {
        let fetcher = FakeFetcher::new(Vec::new());
        let mut pool = CandidatePool::new();
        let answer = answer_pictures(
            &fetcher,
            "{\"candidates\":[{\"content\":{\"parts\":[]}}]}",
            &params(),
            &mut pool,
        );
        assert_eq!(answer, AnswerPictures::Other);
        assert!(pool.is_empty());
    }

    #[test]
    fn an_answer_with_a_link_is_told_from_one_with_the_picture() {
        assert!(answer_has_link(
            "{\"data\":[{\"url\":\"https://images.example.com/a.png\"}]}"
        ));
        assert!(!answer_has_link(&answer_with_base64()));
        // A service that sends an empty base64 beside the link: the link
        // is the answer.
        assert!(answer_has_link(
            "{\"data\":[{\"b64_json\":\"\",\"url\":\"https://images.example.com/a.png\"}]}"
        ));
        // An answer of another shape carries no link.
        assert!(!answer_has_link("{\"candidates\":[]}"));
        assert!(!answer_has_link("not json at all"));
    }

    #[test]
    fn an_answer_says_where_its_pictures_came_from() {
        assert_eq!(answer_source(&answer_with_base64()), Some(ImageSource::Base64));
        assert_eq!(
            answer_source("{\"data\":[{\"b64_json\":\"data:image/png;base64,AAAA\"}]}"),
            Some(ImageSource::DataUrl)
        );
        assert_eq!(answer_source("{\"candidates\":[]}"), None);
    }

    #[test]
    fn pictures_that_came_from_a_link_go_into_the_pool() {
        let mut pool = CandidatePool::new();
        let pictures = pictures_into_pool(
            &[picture(6, 4)],
            &params(),
            &mut pool,
            ImageSource::Url,
        );
        assert_eq!(pictures.len(), 1);
        assert_eq!(pool.len(), 1);
        assert_eq!(pool.get(0).expect("a candidate").source, ImageSource::Url);
        assert_eq!(
            pool.get(0).expect("a candidate").params.prompt,
            "a red bicycle"
        );
    }

    #[test]
    fn a_picture_that_cannot_be_read_goes_nowhere() {
        let mut pool = CandidatePool::new();
        let pictures = pictures_into_pool(
            &[b"not a picture".to_vec()],
            &params(),
            &mut pool,
            ImageSource::Url,
        );
        assert!(pictures.is_empty());
        assert!(pool.is_empty());
    }

    #[test]
    fn a_picture_with_no_size_is_refused_by_the_pool() {
        let mut pool = CandidatePool::new();
        let image = IngestedImage {
            bytes: picture(2, 2),
            format: ImageFormat::Png,
            source: ImageSource::Base64,
        };
        assert_eq!(
            pool.push_ingested(&image, picture(2, 2), 0, 2, params()).err(),
            Some(IngestError::UnsupportedFormat)
        );
        assert!(pool.is_empty());
    }

    #[test]
    fn a_picture_with_no_signature_is_refused_by_the_pool() {
        let mut pool = CandidatePool::new();
        let image = IngestedImage {
            bytes: b"not a picture".to_vec(),
            format: ImageFormat::Png,
            source: ImageSource::Base64,
        };
        assert_eq!(
            pool.push_ingested(&image, picture(4, 4), 4, 4, params()).err(),
            Some(IngestError::UnsupportedFormat)
        );
        assert!(pool.is_empty());
    }

    #[test]
    fn the_pool_keeps_the_newest_candidate_first_and_drops_the_oldest() {
        let mut pool = CandidatePool::new();
        for n in 0..(MAX_CANDIDATES + 4) {
            let mut bytes = picture(1, 1);
            bytes.push(n as u8);
            pool.push(Candidate {
                png: picture(1, 1),
                bytes,
                width: 1,
                height: 1,
                format: ImageFormat::Png,
                source: ImageSource::Base64,
                params: params(),
            });
        }
        assert_eq!(pool.len(), MAX_CANDIDATES);
        let first = pool.get(0).expect("the newest");
        assert_eq!(*first.bytes.last().unwrap_or(&0), (MAX_CANDIDATES + 3) as u8);
        let last = pool.get(MAX_CANDIDATES - 1).expect("the oldest kept");
        assert_eq!(*last.bytes.last().unwrap_or(&0), 4);
    }

    #[test]
    fn a_picture_the_pool_holds_already_is_not_put_in_twice() {
        let mut pool = CandidatePool::new();
        let image = crate::ai_image::GenImage {
            png: picture(4, 4),
            width: 4,
            height: 4,
        };
        pool.push_made(&image, ImageSource::Base64, params());
        pool.push_made(&image, ImageSource::Base64, params());
        assert_eq!(pool.len(), 1);
    }

    #[test]
    fn the_picked_candidate_stays_picked_when_a_new_one_comes() {
        let mut pool = CandidatePool::new();
        for n in 0..3 {
            pool.push(Candidate {
                png: picture(1, 1),
                bytes: picture(1, 1),
                width: 1,
                height: 1,
                format: ImageFormat::Png,
                source: ImageSource::Base64,
                params: params(),
            });
            let _ = n;
        }
        pool.selected = 2;
        pool.push(Candidate {
            png: picture(1, 1),
            bytes: picture(1, 1),
            width: 1,
            height: 1,
            format: ImageFormat::Png,
            source: ImageSource::Base64,
            params: params(),
        });
        assert_eq!(pool.selected, 3);
        assert!(pool.get(pool.selected).is_some());
    }

    #[test]
    fn a_message_for_the_user_carries_no_link_and_no_key() {
        let message = ingest_message(&IngestError::Fetch(
            "failed to GET https://images.example.com/a.png?key=SECRET".to_string(),
        ));
        assert!(!message.contains("SECRET"));
        assert!(!message.contains("images.example.com"));
        let message = ingest_message(&IngestError::BlockedRedirect);
        assert!(!message.contains("http"));
    }

    #[test]
    fn a_link_and_a_key_are_taken_out_of_a_message() {
        let message = redact_message(
            "failed to GET https://images.example.com/a.png?key=SECRETVALUE for pictures",
        );
        assert!(!message.contains("images.example.com"));
        assert!(!message.contains("SECRETVALUE"));
        assert!(message.contains("pictures"));
    }

    #[test]
    fn a_base64_body_is_taken_out_of_a_message() {
        let body = b64(&picture(4, 4));
        let message = redact_message(&format!("the answer held {body}"));
        assert!(!message.contains(&body));
    }

    #[test]
    fn a_long_message_is_cut_short() {
        let text = "word ".repeat(200);
        let cut = redact_message(&text);
        assert!(cut.chars().count() <= MAX_MESSAGE_CHARS + 1);
    }

    #[test]
    fn the_parameters_say_what_the_picture_was_made_with() {
        let mut p = params();
        p.style = Some("Watercolour".to_string());
        assert_eq!(p.summary(), "image-model / 1:1 / Watercolour");
        assert_eq!(CandidateParams::default().summary(), "");
    }

    #[test]
    fn a_candidate_put_into_the_drawing_is_taken_out_by_one_undo() {
        let mut app = crate::app::App::headless();
        let fetcher = FakeFetcher::new(Vec::new());
        let mut pool = CandidatePool::new();
        let kept = ingest_into_pool(&fetcher, &answer_with_base64(), &params(), &mut pool)
            .expect("ingested");
        assert_eq!(kept, 1);
        app.ai_candidates = pool;
        let before = shape_count(&app);
        let id = app.ai_place_candidate(0).expect("a picture");
        assert!(
            app.doc().find_shape(id).is_some(),
            "the picture is in the drawing"
        );
        assert_eq!(shape_count(&app), before + 1);
        app.undo();
        assert!(
            app.doc().find_shape(id).is_none(),
            "one undo takes the picture out again"
        );
        assert_eq!(shape_count(&app), before);
    }

    #[test]
    fn a_candidate_stays_in_the_pool_after_it_was_put_in() {
        let mut app = crate::app::App::headless();
        let fetcher = FakeFetcher::new(Vec::new());
        let mut pool = CandidatePool::new();
        ingest_into_pool(&fetcher, &answer_with_base64(), &params(), &mut pool)
            .expect("ingested");
        app.ai_candidates = pool;
        app.ai_place_candidate(0).expect("a picture");
        assert_eq!(app.ai_candidates.len(), 1);
        // And it can be put in a second time.
        app.ai_place_candidate(0).expect("a second picture");
        assert_eq!(app.ai_candidates.len(), 1);
    }

    #[test]
    fn a_link_answer_put_into_the_drawing_is_taken_out_by_one_undo() {
        let mut app = crate::app::App::headless();
        let fetcher = FakeFetcher::new(vec![reply(200, Some("image/png"), None, picture(8, 6))
            .expect("a reply")]);
        let mut pool = CandidatePool::new();
        let kept = ingest_into_pool(
            &fetcher,
            &answer_with_url("https://images.example.com/a.png"),
            &params(),
            &mut pool,
        )
        .expect("ingested");
        assert_eq!(kept, 1);
        app.ai_candidates = pool;
        let before = shape_count(&app);
        let id = app.ai_place_candidate(0).expect("a picture");
        assert_eq!(shape_count(&app), before + 1);
        app.undo();
        assert!(app.doc().find_shape(id).is_none());
        assert_eq!(shape_count(&app), before);
    }

    #[test]
    fn a_refused_link_leaves_the_drawing_as_it_was() {
        let mut app = crate::app::App::headless();
        let fetcher = FakeFetcher::new(vec![redirect("http://images.example.com/a.png")
            .expect("a reply")]);
        let mut pool = CandidatePool::new();
        let result = ingest_into_pool(
            &fetcher,
            &answer_with_url("https://images.example.com/a.png"),
            &params(),
            &mut pool,
        );
        assert!(result.is_err());
        app.ai_candidates = pool;
        let before = shape_count(&app);
        assert!(app.ai_place_candidate(0).is_none());
        assert_eq!(shape_count(&app), before);
    }

    /// A picture made into the pool, for the tests below.
    fn made_picture() -> crate::ai_image::GenImage {
        crate::ai_image::GenImage {
            png: picture(4, 3),
            width: 4,
            height: 3,
        }
    }

    #[test]
    fn a_new_generation_empties_the_pool_of_the_pictures_before_it() {
        let mut app = crate::app::App::headless();
        app.settings.ai_enabled = true;
        app.settings.ai.mock = true;
        app.ai_candidates.push_made(
            &made_picture(),
            ImageSource::Base64,
            params(),
        );
        assert_eq!(app.ai_candidates.len(), 1, "the picture is in the pool");

        // The offline mock makes a picture of its own, and the pictures
        // of the run before it are gone: the pool holds one run only.
        app.ai_image.prompt = "a cat".into();
        app.ai_create(false);
        assert!(
            !app.ai_candidates.holds_png(&picture(4, 3)),
            "the picture of the run before is gone"
        );
    }

    #[test]
    fn a_new_remix_empties_the_pool_of_the_pictures_before_it() {
        let mut app = crate::app::App::headless();
        app.settings.ai_enabled = true;
        app.settings.ai.mock = true;
        app.ai_image.source = Some(crate::ai_image::SourceImage {
            png: picture(8, 8),
            width: 8,
            height: 8,
            shape: None,
        });
        app.ai_candidates.push_made(
            &made_picture(),
            ImageSource::Base64,
            params(),
        );
        assert_eq!(app.ai_candidates.len(), 1, "the picture is in the pool");

        app.ai_image.remix_prompt = "a cat".into();
        app.ai_remix();
        assert!(
            !app.ai_candidates.holds_png(&picture(4, 3)),
            "the picture of the run before is gone"
        );
    }
}
