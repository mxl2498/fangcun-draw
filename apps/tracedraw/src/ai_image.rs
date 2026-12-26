//! AI images: pictures made, remixed or cut out by the AI service the
//! user sets up with their own key (Tools > Options > AI > Service), when
//! that service can make pictures. TraceDraw has no AI of its own;
//! nothing is sent until the user asks.
//!
//! Two kinds of image API are spoken to: Google's Gemini API
//! (`generateContent` with an image model) and the OpenAI Images API
//! (`images/generations` and `images/edits`), which other services and
//! local servers also offer at an address of the user's. Which one, and
//! where, follows from the one service (`AiPrefs::image_prefs`). Replies carry
//! the pictures as base64; they become bitmap objects on the page. See
//! docs/behavior/ai-generate.md.

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::app::App;
use crate::i18n::{tr, trf};
use crate::net::{HttpRequest, HttpResponse, HttpResult};
use tracedraw_core::document::{Shape, ShapeKind};
use tracedraw_core::{Command, Rect, ShapeId};

/// The kinds of image service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageProvider {
    /// Google's Gemini API.
    #[default]
    Gemini,
    /// The OpenAI Images API (also offered by other services).
    OpenAi,
    /// OpenRouter: pictures come from its chat address, asked for with
    /// the image output (#4296), from the image models of many makers.
    OpenRouter,
}

impl ImageProvider {
    pub fn key(self) -> &'static str {
        match self {
            ImageProvider::Gemini => "aiimg.provider_gemini",
            ImageProvider::OpenAi => "aiimg.provider_openai",
            ImageProvider::OpenRouter => "aiimg.provider_openrouter",
        }
    }

    /// The service's base address when none is set.
    pub fn default_endpoint(self) -> &'static str {
        match self {
            ImageProvider::Gemini => "https://generativelanguage.googleapis.com/v1beta",
            ImageProvider::OpenAi => "https://api.openai.com/v1",
            ImageProvider::OpenRouter => OPENROUTER_BASE,
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            ImageProvider::Gemini => "gemini-2.5-flash-image",
            ImageProvider::OpenAi => "gpt-image-1",
            ImageProvider::OpenRouter => "google/gemini-2.5-flash-image",
        }
    }

    /// Models offered before the service's own list is fetched.
    pub fn preset_models(self) -> &'static [&'static str] {
        match self {
            ImageProvider::Gemini => &["gemini-2.5-flash-image", "gemini-3-pro-image-preview"],
            ImageProvider::OpenAi => &["gpt-image-1", "gpt-image-1-mini", "dall-e-3"],
            ImageProvider::OpenRouter => &[
                "google/gemini-2.5-flash-image",
                "openai/gpt-5-image",
                "openai/gpt-5-image-mini",
            ],
        }
    }
}

/// OpenRouter's API base (#4296).
pub const OPENROUTER_BASE: &str = "https://openrouter.ai/api/v1";

/// An image service: derived from the one AI service
/// (`AiPrefs::image_prefs`, with no key: the service's key goes with each
/// request), and the shape of the separate image service older versions
/// saved (read once and folded into the one service, see
/// `settings::migrate_ai`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ImagePrefs {
    pub provider: ImageProvider,
    /// Empty: the provider's usual address.
    pub endpoint: String,
    /// Empty: the provider's usual model.
    pub model: String,
    pub key: String,
    pub remember_key: bool,
}

impl ImagePrefs {
    pub fn endpoint(&self) -> String {
        let e = self.endpoint.trim().trim_end_matches('/');
        if e.is_empty() {
            self.provider.default_endpoint().to_string()
        } else {
            e.to_string()
        }
    }

    pub fn model(&self) -> String {
        let m = self.model.trim();
        if m.is_empty() {
            self.provider.default_model().to_string()
        } else {
            m.to_string()
        }
    }

    /// A service at an address of the user's may take no key.
    pub fn needs_key(&self) -> bool {
        self.endpoint.trim().is_empty()
    }
}

/// The picture's shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Aspect {
    #[default]
    Square,
    Landscape43,
    Landscape32,
    Wide169,
    Portrait34,
    Portrait23,
    Tall916,
    Landscape54,
    Portrait45,
    Ultrawide219,
    /// The reference image's own shape.
    MatchSource,
}

impl Aspect {
    pub const ALL: [Aspect; 10] = [
        Aspect::Square,
        Aspect::Landscape54,
        Aspect::Landscape43,
        Aspect::Landscape32,
        Aspect::Wide169,
        Aspect::Ultrawide219,
        Aspect::Portrait45,
        Aspect::Portrait34,
        Aspect::Portrait23,
        Aspect::Tall916,
    ];

    /// The ratio nearest to a `w` by `h` picture.
    pub fn nearest(w: u32, h: u32) -> Aspect {
        let r = (w.max(1) as f64 / h.max(1) as f64).ln();
        Aspect::ALL
            .into_iter()
            .min_by(|a, b| {
                let d = |x: Aspect| (x.value().ln() - r).abs();
                d(*a).total_cmp(&d(*b))
            })
            .unwrap_or_default()
    }

    /// Width over height.
    fn value(self) -> f64 {
        let (w, h) = self.ratio().split_once(':').unwrap_or(("1", "1"));
        w.parse::<f64>().unwrap_or(1.0) / h.parse::<f64>().unwrap_or(1.0).max(1e-9)
    }

    pub fn key(self) -> &'static str {
        match self {
            Aspect::Square => "aiimg.aspect_square",
            Aspect::Landscape43 => "aiimg.aspect_43",
            Aspect::Landscape32 => "aiimg.aspect_32",
            Aspect::Wide169 => "aiimg.aspect_169",
            Aspect::Portrait34 => "aiimg.aspect_34",
            Aspect::Portrait23 => "aiimg.aspect_23",
            Aspect::Tall916 => "aiimg.aspect_916",
            Aspect::Landscape54 => "aiimg.aspect_54",
            Aspect::Portrait45 => "aiimg.aspect_45",
            Aspect::Ultrawide219 => "aiimg.aspect_219",
            Aspect::MatchSource => "aiimg.aspect_match",
        }
    }

    /// The ratio as the Gemini API names it.
    pub fn ratio(self) -> &'static str {
        match self {
            Aspect::Square => "1:1",
            Aspect::Landscape43 => "4:3",
            Aspect::Landscape32 => "3:2",
            Aspect::Wide169 => "16:9",
            Aspect::Portrait34 => "3:4",
            Aspect::Portrait23 => "2:3",
            Aspect::Tall916 => "9:16",
            Aspect::Landscape54 => "5:4",
            Aspect::Portrait45 => "4:5",
            Aspect::Ultrawide219 => "21:9",
            Aspect::MatchSource => "1:1",
        }
    }

    fn landscape(self) -> Option<bool> {
        match self {
            Aspect::Square | Aspect::MatchSource => None,
            Aspect::Landscape43
            | Aspect::Landscape32
            | Aspect::Wide169
            | Aspect::Landscape54
            | Aspect::Ultrawide219 => Some(true),
            _ => Some(false),
        }
    }

    /// The nearest size the OpenAI Images API offers for `model`.
    pub fn openai_size(self, model: &str) -> &'static str {
        let dalle3 = model.starts_with("dall-e-3");
        if model.starts_with("dall-e-2") {
            return "1024x1024";
        }
        match (self.landscape(), dalle3) {
            (None, _) => "1024x1024",
            (Some(true), false) => "1536x1024",
            (Some(false), false) => "1024x1536",
            (Some(true), true) => "1792x1024",
            (Some(false), true) => "1024x1792",
        }
    }
}

/// Style presets: the i18n key of the name and the words added to the
/// prompt.
pub const STYLES: [(&str, &str); 6] = [
    (
        "aiimg.style_photo",
        "Photorealistic, natural light, sharp detail.",
    ),
    (
        "aiimg.style_line_art",
        "Black line art on white, clean even lines, no shading.",
    ),
    (
        "aiimg.style_watercolor",
        "Watercolour painting on textured paper, soft washes.",
    ),
    (
        "aiimg.style_illustration",
        "Flat editorial illustration, bold shapes.",
    ),
    (
        "aiimg.style_3d",
        "3D render, soft studio lighting, smooth materials.",
    ),
    (
        "aiimg.style_pop_art",
        "Pop art, bold outlines, halftone dots, saturated colours.",
    ),
];

/// Styles of Create vectors: the i18n key of the name and the words
/// added to the prompt.
pub const VECTOR_STYLES: [(&str, &str); 6] = [
    (
        "aiimg.vstyle_flat",
        "Flat illustration with clean geometric shapes.",
    ),
    (
        "aiimg.vstyle_line",
        "Line art: even black strokes, no fills.",
    ),
    (
        "aiimg.vstyle_comic",
        "Comic book style: bold black outlines, flat cel colours.",
    ),
    (
        "aiimg.vstyle_icon",
        "A simple icon: few shapes, thick strokes, centred.",
    ),
    (
        "aiimg.vstyle_hand",
        "Hand drawn: slightly irregular organic lines and shapes.",
    ),
    (
        "aiimg.vstyle_kawaii",
        "Kawaii poster: cute rounded characters, pastel colours, playful shapes.",
    ),
];

/// Ready-made remix requests (the workflows remixing is good at): the
/// i18n key of the name and the prompt it fills in.
/// Image > AI Art Styles: the picture repainted in a style, keeping
/// what it shows (i18n key, request).
pub const ART_STYLES: [(&str, &str); 8] = [
    ("aiimg.art_oil", "Repaint this picture as an oil painting with thick, visible brush strokes and rich colour. Keep its subject and composition exactly."),
    ("aiimg.art_watercolor", "Repaint this picture as a loose watercolour painting on textured paper, with soft washes and bleeding edges. Keep its subject and composition exactly."),
    ("aiimg.art_pencil", "Redraw this picture as a detailed graphite pencil sketch with shading and cross-hatching on white paper. Keep its subject and composition exactly."),
    ("aiimg.art_ink", "Redraw this picture as a black ink drawing with bold outlines and hatching. Keep its subject and composition exactly."),
    ("aiimg.art_pastel", "Repaint this picture as a soft chalk pastel drawing on toned paper. Keep its subject and composition exactly."),
    ("aiimg.art_pop", "Repaint this picture as pop art with flat bright colours, thick outlines and halftone dots. Keep its subject and composition exactly."),
    ("aiimg.art_woodcut", "Redraw this picture as a woodcut print with carved lines in two colours. Keep its subject and composition exactly."),
    ("aiimg.art_mosaic", "Recreate this picture as a stained glass mosaic with lead lines between coloured pieces. Keep its subject and composition exactly."),
];

pub const REMIX_IDEAS: [(&str, &str); 6] = [
    ("aiimg.remix_mockup", "Use this design to decorate a photorealistic mockup of a mug, a notebook and a folded standing menu on a cafe table."),
    ("aiimg.remix_restore", "Restore this old photo as if it was taken today with a high-resolution camera: repair scratches and tears, fill in missing areas, clean and sharpen it, keep the faces unchanged."),
    ("aiimg.remix_colorize", "Colorize this sketch as a natural watercolour painting, complete the unfinished parts and add a soft summer landscape background."),
    ("aiimg.remix_background", "Replace the background with a peaceful sunlit forest, keep the subject exactly as it is."),
    ("aiimg.remix_season", "Turn this scene into winter: snow on the ground, cold light, winter clothing, keep the composition."),
    ("aiimg.remix_recolor", "Recolour the design with a light beige background, yellow and red accents and deep blue details, keep every shape."),
];

/// Quick presets under the prompt (Create image): the i18n key of the
/// name and the prompt template a click puts into the prompt box. They
/// only fill the prompt; nothing is sent until Generate is pressed.
pub const QUICK_PRESETS: [(&str, &str); 6] = [
    (
        "aigen.preset_landscape_portrait",
        "Change this landscape image to a portrait composition: keep the subject and style, recompose the scene for a vertical frame, and extend or remove the background as needed.",
    ),
    (
        "aigen.preset_text_fix",
        "Fix the text in this image: correct misspelled or garbled characters, keep the intended wording, and match the original font style, size and placement.",
    ),
    (
        "aigen.preset_old_photo",
        "Restore this old photo as if it was taken today with a high-resolution camera: repair scratches and tears, fill in missing areas, clean and sharpen it, keep the faces unchanged.",
    ),
    (
        "aigen.preset_cutout_redraw",
        "Cut out the main subject from the background and redraw it as a clean, high-resolution image on a plain white background, keeping its shape and colours.",
    ),
    (
        "aigen.preset_blur_hd",
        "Restore this blurry image to high definition: sharpen the edges, recover fine details and textures, remove noise and blur, keep the original composition and colours.",
    ),
    (
        "aigen.preset_web_to_design",
        "Redraw this web image as a clean, professional design: simplify the details, use crisp shapes and a harmonious modern colour palette, and keep the main subject.",
    ),
];

/// Prompts Inspire Me picks from.
pub const IDEAS: [&str; 12] = [
    "A lighthouse on a rocky coast at dawn, seagulls, calm sea",
    "A cosy reading corner with plants and warm lamp light",
    "A fox in a snowy forest, looking over its shoulder",
    "A retro bicycle with a basket of flowers against a pastel wall",
    "A mountain cabin under a starry sky with the northern lights",
    "A bowl of ramen seen from above on a wooden table",
    "A hot air balloon flying above layered mountains and forested hills, soft clouds",
    "A friendly robot watering plants in a greenhouse",
    "A cheerful yeti caricature dancing in the Himalayas, big glasses, red t-shirt",
    "An astronaut woman with a striking helmet visor on a purple planet",
    "Folk art heart of flowers, cats and birds in bright colours",
    "A futuristic treehouse in a redwood forest, glass walls, morning mist",
];

/// The instructions of Create vectors with the drawing service: the
/// reply is an SVG document.
pub const SVG_PROMPT: &str = "You are a vector illustrator. Reply with one complete, valid SVG document and nothing else: an <svg> element with xmlns=\"http://www.w3.org/2000/svg\" and a viewBox, made only of path, rect, circle, ellipse, polygon, polyline, line and g elements with solid fill and stroke colours (linear and radial gradients allowed). No text, no images, no scripts, no external references, no CSS classes. Use clean, closed shapes in a pleasing composition and keep it under 400 elements.";

/// Colour palette presets: the i18n key of the name, the words added to
/// the prompt and the colours of its swatch.
pub const PALETTES: [(&str, &str, [u32; 3]); 8] = [
    (
        "aiimg.palette_full",
        "Use the full colour spectrum.",
        [0xE53935, 0x43A047, 0x1E88E5],
    ),
    (
        "aiimg.palette_gray",
        "Only shades of grey.",
        [0x111111, 0x888888, 0xEEEEEE],
    ),
    (
        "aiimg.palette_warm",
        "A warm palette of reds, oranges and yellows.",
        [0xC62828, 0xEF6C00, 0xFDD835],
    ),
    (
        "aiimg.palette_cool",
        "A cool palette of blues, teals and violets.",
        [0x1A237E, 0x00897B, 0x7E57C2],
    ),
    (
        "aiimg.palette_pastel",
        "Soft pastel colours.",
        [0xF8BBD0, 0xB3E5FC, 0xC8E6C9],
    ),
    (
        "aiimg.palette_neon",
        "Vivid neon colours on dark tones.",
        [0xFF00E5, 0x00E5FF, 0x76FF03],
    ),
    (
        "aiimg.palette_earth",
        "Earthy browns, olives and sand.",
        [0x5D4037, 0x827717, 0xD7CCC8],
    ),
    (
        "aiimg.palette_mono_blue",
        "Shades of a single blue.",
        [0x0D47A1, 0x42A5F5, 0xBBDEFB],
    ),
];

/// The words that make a picture fit for tracing into vectors.
const VECTOR_PROMPT: &str = "Flat vector illustration: clean simple shapes, a few solid colours, no gradients, no textures, no shadows, on a plain white background.";
/// Remove Background, for services that can answer with transparency.
const CUTOUT_PROMPT: &str = "Remove the background completely and keep only the main subject, unchanged, at the same size and position, on a transparent background.";
/// Remove Background, for services that cannot: a flat key colour is
/// asked for and keyed out here.
const CHROMA_PROMPT: &str = "Keep the main subject exactly as it is, at the same size and position, and replace everything else with a flat, even, pure green background (#00FF00) with no shadows or gradients.";
/// Offline mock: the fixed sample drawing for a vector request. Its shapes
/// and colours are original and its output never varies.
const MOCK_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="240" viewBox="0 0 320 240"><rect x="20" y="20" width="280" height="200" fill="#2f6fd0"/><circle cx="120" cy="110" r="55" fill="#f2b632"/><rect x="170" y="120" width="110" height="70" fill="#48a86b"/></svg>"##;

/// The longest prompt sent, in characters.
pub const MAX_PROMPT: usize = 4000;
/// Pictures asked for at a time.
pub const MAX_COUNT: u8 = 4;
/// Results kept in the docker.
const MAX_RESULTS: usize = 12;
/// Largest reply taken, in bytes (pictures come as base64).
const MAX_REPLY: u64 = 64 * 1024 * 1024;
/// The undo steps.
const LABEL_GENERATE: &str = "AI Generate";
const LABEL_CUTOUT: &str = "Remove Background";

/// The full prompt: the user's words, then the style and palette.
pub fn compose_prompt(
    prompt: &str,
    style: Option<usize>,
    palette: Option<usize>,
    vector: bool,
) -> String {
    let mut out = String::new();
    if vector {
        out.push_str(VECTOR_PROMPT);
        out.push(' ');
    }
    out.push_str(prompt.trim());
    if let Some((_, words)) = style.and_then(|i| STYLES.get(i)) {
        if !vector {
            out.push_str("\n\nStyle: ");
            out.push_str(words);
        }
    }
    if let Some((_, words, _)) = palette.and_then(|i| PALETTES.get(i)) {
        out.push_str("\n\nColours: ");
        out.push_str(words);
    }
    out.chars().take(MAX_PROMPT).collect()
}

/// Puts a quick preset's template into `prompt`: fills an empty prompt,
/// else adds it as a new paragraph unless the prompt already holds it.
/// The result is cut at [`MAX_PROMPT`] characters. Only the prompt is
/// changed; no request is sent.
pub fn apply_prompt_preset(prompt: &mut String, template: &str) {
    let template = template.trim();
    if template.is_empty() {
        return;
    }
    let kept = prompt.trim_end();
    if kept.contains(template) {
        return;
    }
    let mut out = String::new();
    if !kept.is_empty() {
        out.push_str(kept);
        out.push_str("\n\n");
    }
    out.push_str(template);
    *prompt = out.chars().take(MAX_PROMPT).collect();
}

fn headers(prefs: &ImagePrefs, key: &str, json: bool) -> Vec<(String, String)> {
    let key = key.trim();
    let mut h = Vec::new();
    if json {
        h.push(("content-type".to_string(), "application/json".to_string()));
    }
    if !key.is_empty() {
        match prefs.provider {
            ImageProvider::Gemini => h.push(("x-goog-api-key".to_string(), key.to_string())),
            ImageProvider::OpenAi | ImageProvider::OpenRouter => {
                h.push(("authorization".to_string(), format!("Bearer {key}")))
            }
        }
    }
    h
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// The request for a new picture (Gemini makes one per request; the
/// OpenAI API `count`).
pub fn build_generate(
    prefs: &ImagePrefs,
    key: &str,
    prompt: &str,
    aspect: Aspect,
    count: u8,
) -> HttpRequest {
    match prefs.provider {
        ImageProvider::Gemini => gemini_request(prefs, key, prompt, None, Some(aspect)),
        ImageProvider::OpenRouter => openrouter_request(prefs, key, prompt, None, Some(aspect)),
        ImageProvider::OpenAi => {
            let model = prefs.model();
            let mut body = json!({
                "model": model,
                "prompt": prompt,
                "n": count.clamp(1, MAX_COUNT),
                "size": aspect.openai_size(&model),
            });
            if model.starts_with("dall-e") {
                body["response_format"] = json!("b64_json");
            }
            HttpRequest {
                method: "POST",
                url: format!("{}/images/generations", prefs.endpoint()),
                headers: headers(prefs, key, true),
                body: body.to_string(),
                bytes: Vec::new(),
            }
        }
    }
}

/// The request for a changed picture: `png` with `prompt`; `cutout` asks
/// for a transparent background where the service can give one.
pub fn build_edit(
    prefs: &ImagePrefs,
    key: &str,
    prompt: &str,
    png: &[u8],
    cutout: bool,
) -> HttpRequest {
    match prefs.provider {
        ImageProvider::Gemini => gemini_request(prefs, key, prompt, Some(png), None),
        ImageProvider::OpenRouter => openrouter_request(prefs, key, prompt, Some(png), None),
        ImageProvider::OpenAi => {
            let boundary = "tracedraw-ai-image-boundary-7f3a9c";
            let mut fields = vec![
                ("model", prefs.model()),
                ("prompt", prompt.to_string()),
                ("n", "1".to_string()),
            ];
            if cutout {
                fields.push(("background", "transparent".to_string()));
                fields.push(("output_format", "png".to_string()));
            }
            let mut body = Vec::new();
            for (name, value) in fields {
                body.extend_from_slice(
                    format!(
                        "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
                    )
                    .as_bytes(),
                );
            }
            body.extend_from_slice(
                format!(
                    "--{boundary}\r\nContent-Disposition: form-data; name=\"image\"; filename=\"image.png\"\r\nContent-Type: image/png\r\n\r\n"
                )
                .as_bytes(),
            );
            body.extend_from_slice(png);
            body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
            let mut h = headers(prefs, key, false);
            h.push((
                "content-type".to_string(),
                format!("multipart/form-data; boundary={boundary}"),
            ));
            HttpRequest {
                method: "POST",
                url: format!("{}/images/edits", prefs.endpoint()),
                headers: h,
                body: String::new(),
                bytes: body,
            }
        }
    }
}

/// A picture asked of OpenRouter's chat address (#4296): the prompt, with
/// `png` to change or follow, and the image output asked for.
fn openrouter_request(
    prefs: &ImagePrefs,
    key: &str,
    prompt: &str,
    png: Option<&[u8]>,
    aspect: Option<Aspect>,
) -> HttpRequest {
    let mut content = vec![json!({"type": "text", "text": prompt})];
    if let Some(png) = png {
        content.push(json!({
            "type": "image_url",
            "image_url": {"url": format!("data:image/png;base64,{}", b64(png))},
        }));
    }
    let mut body = json!({
        "model": prefs.model(),
        "messages": [{"role": "user", "content": content}],
        "modalities": ["image", "text"],
    });
    if let Some(a) = aspect {
        body["image_config"] = json!({"aspect_ratio": a.ratio()});
    }
    HttpRequest {
        method: "POST",
        url: format!("{}/chat/completions", prefs.endpoint()),
        headers: headers(prefs, key, true),
        body: body.to_string(),
        bytes: Vec::new(),
    }
}

fn gemini_request(
    prefs: &ImagePrefs,
    key: &str,
    prompt: &str,
    png: Option<&[u8]>,
    aspect: Option<Aspect>,
) -> HttpRequest {
    let mut parts = Vec::new();
    if let Some(png) = png {
        parts.push(json!({"inline_data": {"mime_type": "image/png", "data": b64(png)}}));
    }
    parts.push(json!({"text": prompt}));
    let mut config = json!({"responseModalities": ["TEXT", "IMAGE"]});
    if let Some(a) = aspect {
        config["imageConfig"] = json!({"aspectRatio": a.ratio()});
    }
    let body = json!({
        "contents": [{"role": "user", "parts": parts}],
        "generationConfig": config,
    });
    HttpRequest {
        method: "POST",
        url: format!(
            "{}/models/{}:generateContent",
            prefs.endpoint(),
            prefs.model()
        ),
        headers: headers(prefs, key, true),
        body: body.to_string(),
        bytes: Vec::new(),
    }
}

/// The request for new pictures that follow a reference picture: Gemini
/// takes it with the prompt; the OpenAI API edits it.
pub fn build_reference(
    prefs: &ImagePrefs,
    key: &str,
    prompt: &str,
    png: &[u8],
    aspect: Aspect,
) -> HttpRequest {
    match prefs.provider {
        ImageProvider::Gemini => gemini_request(prefs, key, prompt, Some(png), Some(aspect)),
        ImageProvider::OpenRouter => openrouter_request(prefs, key, prompt, Some(png), Some(aspect)),
        ImageProvider::OpenAi => build_edit(prefs, key, prompt, png, false),
    }
}

/// The SVG document in a reply: an ```svg block, else the first
/// `<svg ...>...</svg>`.
pub fn extract_svg(reply: &str) -> Option<String> {
    let start = reply.find("<svg")?;
    let end = reply[start..].rfind("</svg>")? + start + "</svg>".len();
    let svg = reply.get(start..end)?.trim().to_string();
    (svg.len() <= 2 * 1024 * 1024).then_some(svg)
}

/// The request for the service's models.
pub fn build_models(prefs: &ImagePrefs, key: &str) -> HttpRequest {
    // The Gemini API lists 50 models a page unless asked for more: its
    // image models past the first page never showed.
    let url = match prefs.provider {
        ImageProvider::Gemini => format!("{}/models?pageSize=1000", prefs.endpoint()),
        ImageProvider::OpenAi | ImageProvider::OpenRouter => format!("{}/models", prefs.endpoint()),
    };
    HttpRequest {
        method: "GET",
        url,
        headers: headers(prefs, key, false),
        body: String::new(),
        bytes: Vec::new(),
    }
}

/// An error reply said plainly, as for drawings ([`crate::ai::http_error`]).
fn http_error(r: &HttpResponse, v: Option<&Value>) -> String {
    crate::ai::http_error(r, v)
}

/// True when `words` (lower case) hold "limit: 0" as a whole number: a
/// quota of nothing, not one of 0.5 or 05.
fn names_a_zero_limit(words: &str) -> bool {
    const MARK: &str = "limit: 0";
    words.match_indices(MARK).any(|(at, _)| {
        !words[at + MARK.len()..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit() || c == '.')
    })
}

/// Why the image model cannot be used, said plainly with what to do
/// (#2042), for the two error replies that say so; `None` for any other
/// reply, which keeps its usual message ([`crate::ai::http_error`]).
///
/// - 429 whose message names a limit of 0: the plan of the key gives the
///   model no quota at all, which is how Google's free keys answer for
///   the image models. The usual message for 429 ("wait a little and try
///   again") sent the user round in circles.
/// - 400 or 404 whose message says the model does not make pictures (it
///   takes no image output, or does not answer `generateContent`).
///
/// The service's own words follow, as in the other messages.
pub fn image_model_error(model: &str, r: &HttpResponse) -> Option<String> {
    if (200..300).contains(&r.status) {
        return None;
    }
    let v: Option<Value> = serde_json::from_str(&r.body).ok();
    let said = crate::ai::service_words(r, v.as_ref());
    let lower = said.to_ascii_lowercase();
    let key = match r.status {
        429 if names_a_zero_limit(&lower) => "aiimg.error_no_quota",
        400 | 404
            if lower.contains("modalit")
                || lower.contains("not supported for generatecontent")
                || lower.contains("only supports text")
                || lower.contains("does not support image") =>
        {
            "aiimg.error_not_image_model"
        }
        _ => return None,
    };
    let mut out = trf(key, &[("model", model), ("status", &r.status.to_string())]);
    if !said.is_empty() {
        out.push(' ');
        out.push_str(&trf("ai.error_said", &[("message", &said)]));
    }
    Some(out)
}

/// The image models a service lists.
pub fn parse_models(provider: ImageProvider, r: &HttpResponse) -> Result<Vec<String>, String> {
    let v: Option<Value> = serde_json::from_str(&r.body).ok();
    if !(200..300).contains(&r.status) {
        return Err(http_error(r, v.as_ref()));
    }
    let v = v.ok_or_else(|| tr("ai.unreadable_reply"))?;
    let all: Vec<String> = match provider {
        ImageProvider::Gemini => v
            .get("models")
            .and_then(|m| m.as_array())
            .map(|l| {
                l.iter()
                    // Pictures are asked for with `generateContent`: a
                    // model the service says does not answer it (the
                    // Imagen models, which take `predict`) only fails
                    // when picked (#2039).
                    .filter(|m| {
                        match m
                            .get("supportedGenerationMethods")
                            .and_then(|s| s.as_array())
                        {
                            Some(methods) => methods
                                .iter()
                                .any(|x| x.as_str() == Some("generateContent")),
                            None => true,
                        }
                    })
                    .filter_map(|m| m.get("name").and_then(|n| n.as_str()))
                    .map(|n| n.trim_start_matches("models/").to_string())
                    .collect()
            })
            .unwrap_or_default(),
        ImageProvider::OpenAi => v
            .get("data")
            .and_then(|d| d.as_array())
            .map(|l| {
                l.iter()
                    .filter_map(|m| m.get("id").and_then(|i| i.as_str()))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        // OpenRouter says which models give pictures (#4296).
        ImageProvider::OpenRouter => v
            .get("data")
            .and_then(|d| d.as_array())
            .map(|l| {
                l.iter()
                    .filter(|m| {
                        m.pointer("/architecture/output_modalities")
                            .and_then(|o| o.as_array())
                            .is_some_and(|o| o.iter().any(|x| x.as_str() == Some("image")))
                    })
                    .filter_map(|m| m.get("id").and_then(|i| i.as_str()))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
    };
    // The image models among them, told by their names; a service whose
    // image models have other names (a server of the user's) offers them
    // all, rather than none.
    let images: Vec<String> = all
        .iter()
        .filter(|i| i.contains("image") || i.starts_with("dall-e"))
        .cloned()
        .collect();
    let ids = if images.is_empty() { all } else { images };
    if ids.is_empty() {
        return Err(tr("ai.no_models"));
    }
    Ok(ids)
}

/// The pictures of a reply (as the bytes of their files), or why there
/// are none.
pub fn parse_images(provider: ImageProvider, r: &HttpResponse) -> Result<Vec<Vec<u8>>, String> {
    let v: Option<Value> = serde_json::from_str(&r.body).ok();
    if !(200..300).contains(&r.status) {
        return Err(http_error(r, v.as_ref()));
    }
    let v = v.ok_or_else(|| tr("ai.unreadable_reply"))?;
    let mut encoded: Vec<&str> = Vec::new();
    // Pictures the model made while thinking, oldest first.
    let mut drafts: Vec<&str> = Vec::new();
    let mut said = String::new();
    match provider {
        ImageProvider::Gemini => {
            if let Some(reason) = v
                .pointer("/promptFeedback/blockReason")
                .and_then(|b| b.as_str())
            {
                return Err(trf("aiimg.refused", &[("why", reason)]));
            }
            for c in v
                .get("candidates")
                .and_then(|c| c.as_array())
                .into_iter()
                .flatten()
            {
                for p in c
                    .pointer("/content/parts")
                    .and_then(|p| p.as_array())
                    .into_iter()
                    .flatten()
                {
                    // What a thinking model made on its way (parts marked
                    // `thought`: its notes and the drafts of the picture)
                    // is not the answer: the Gemini Pro image model sends
                    // them before the final picture, and they were placed
                    // and traced like it (#2042).
                    let thought = p.get("thought").and_then(|t| t.as_bool()) == Some(true);
                    let data = p
                        .get("inlineData")
                        .or_else(|| p.get("inline_data"))
                        .and_then(|d| d.get("data"))
                        .and_then(|d| d.as_str());
                    if let Some(d) = data {
                        if thought {
                            drafts.push(d);
                        } else {
                            encoded.push(d);
                        }
                    } else if let Some(t) = p.get("text").and_then(|t| t.as_str()) {
                        if !thought {
                            said.push_str(t);
                        }
                    }
                }
            }
            // A reply with drafts only: the last one is the picture.
            if encoded.is_empty() {
                encoded.extend(drafts.last());
            }
        }
        ImageProvider::OpenAi => {
            for d in v
                .get("data")
                .and_then(|d| d.as_array())
                .into_iter()
                .flatten()
            {
                // Services that copy this API send an empty `b64_json`
                // beside a link (#4973): read as no picture, not as one
                // that cannot be read.
                if let Some(s) = d
                    .get("b64_json")
                    .and_then(|s| s.as_str())
                    .filter(|s| !s.trim().is_empty())
                {
                    encoded.push(s);
                } else if d.get("url").and_then(|u| u.as_str()).is_some_and(|u| !u.is_empty()) {
                    return Err(tr("aiimg.url_reply"));
                }
            }
        }
        // The pictures of the chat reply, as `data:` addresses (#4296).
        ImageProvider::OpenRouter => {
            for c in v
                .get("choices")
                .and_then(|c| c.as_array())
                .into_iter()
                .flatten()
            {
                let Some(m) = c.get("message") else {
                    continue;
                };
                for i in m.get("images").and_then(|i| i.as_array()).into_iter().flatten() {
                    if let Some(u) = i.pointer("/image_url/url").and_then(|u| u.as_str()) {
                        if u.starts_with("http") {
                            return Err(tr("aiimg.url_reply"));
                        }
                        encoded.push(u);
                    }
                }
                if let Some(t) = m.get("content").and_then(|t| t.as_str()) {
                    said.push_str(t);
                }
            }
        }
    }
    let images: Vec<Vec<u8>> = encoded.into_iter().filter_map(decode_picture).collect();
    if images.is_empty() {
        let said = said.trim();
        return Err(if said.is_empty() {
            tr("aiimg.no_image")
        } else {
            trf(
                "aiimg.no_image_said",
                &[("text", &said.chars().take(300).collect::<String>())],
            )
        });
    }
    Ok(images)
}

/// The bytes of a picture sent as text: plain base64, or the way other
/// services send it (#4973): as a `data:` address, with line breaks, in
/// the URL alphabet or without the closing `=`.
fn decode_picture(s: &str) -> Option<Vec<u8>> {
    use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
    let s = s.trim();
    let s = match s.strip_prefix("data:") {
        Some(rest) => rest.split_once(',').map_or(rest, |(_, data)| data),
        None => s,
    };
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if s.is_empty() {
        return None;
    }
    [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD]
        .iter()
        .find_map(|e| e.decode(&s).ok())
        .filter(|b| !b.is_empty())
}

/// Why the picture file `bytes` cannot be read, naming its kind when it
/// is one TraceDraw does not read (#4973).
pub fn unreadable_picture(bytes: &[u8]) -> String {
    let kind = if bytes.len() > 12 && &bytes[4..8] == b"ftyp" {
        match &bytes[8..12] {
            b"avif" | b"avis" => Some("AVIF"),
            b"heic" | b"heix" | b"mif1" | b"msf1" => Some("HEIC"),
            _ => None,
        }
    } else if bytes.starts_with(&[0xFF, 0x0A]) || bytes.starts_with(b"\0\0\0\x0CJXL ") {
        Some("JPEG XL")
    } else {
        None
    };
    match kind {
        Some(k) => trf("aiimg.unreadable_kind", &[("kind", k)]),
        None => tr("aiimg.unreadable_image"),
    }
}

/// A picture file (PNG, JPEG or WebP) as PNG with its size.
pub fn to_png(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    Some((crate::bitmap_fx::encode(&img)?, w, h))
}

/// Make the pure green a service painted behind the subject transparent:
/// full green goes, colours far from it stay, and edges in between keep
/// part of their opacity with the green taken out of them.
pub fn chroma_key(img: &mut image::RgbaImage) {
    const LOW: f32 = 40.0;
    const HIGH: f32 = 120.0;
    for p in img.pixels_mut() {
        let [r, g, b, a] = p.0;
        let others = r.max(b) as f32;
        let green = g as f32 - others;
        if green <= LOW {
            continue;
        }
        let keep = ((HIGH - green) / (HIGH - LOW)).clamp(0.0, 1.0);
        // Take the green spill out of what stays.
        let g2 = (g as f32).min(others).round() as u8;
        p.0 = [r, g2, b, (a as f32 * keep).round() as u8];
    }
}

/// The picture already has see-through parts.
pub(crate) fn has_transparency(img: &image::RgbaImage) -> bool {
    img.pixels().any(|p| p.0[3] < 250)
}

/// A picture the service made.
#[derive(Debug, Clone, PartialEq)]
pub struct GenImage {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// A reference picture: the source of Remix, an example for Create.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceImage {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// The bitmap it came from, for a remix to go over it.
    pub shape: Option<ShapeId>,
}

/// How Create vectors makes its curves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VectorEngine {
    /// A flat picture from the image service, traced into curves.
    #[default]
    Trace,
    /// An SVG drawing written by the drawing service.
    Svg,
}

/// What the docker makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Create,
    Remix,
    Vector,
    /// Draw and change the drawing's objects from a request in words,
    /// through the drawing service (see `ai.rs`).
    Draw,
}

/// The most reference pictures the new panel takes.
pub const MAX_REFERENCES: usize = 4;

/// The resolution asked for in the new panel (a hint for services that
/// take one; the classic providers size by aspect alone).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImageResolution {
    K1,
    K2,
    #[default]
    K4,
}

impl ImageResolution {
    pub const ALL: [ImageResolution; 3] = [
        ImageResolution::K1,
        ImageResolution::K2,
        ImageResolution::K4,
    ];

    pub fn key(self) -> &'static str {
        match self {
            ImageResolution::K1 => "aigen.res_1k",
            ImageResolution::K2 => "aigen.res_2k",
            ImageResolution::K4 => "aigen.res_4k",
        }
    }
}

/// How the pictures of one order are sent: all at once or round by round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImageGenMode {
    #[default]
    Concurrent,
    Sequential,
}

impl ImageGenMode {
    pub const ALL: [ImageGenMode; 2] = [ImageGenMode::Concurrent, ImageGenMode::Sequential];

    pub fn key(self) -> &'static str {
        match self {
            ImageGenMode::Concurrent => "aigen.mode_concurrent",
            ImageGenMode::Sequential => "aigen.mode_sequential",
        }
    }
}

/// Where the requests stand.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum ImageStatus {
    #[default]
    Idle,
    /// `done` of `total` answers are in.
    Waiting {
        done: usize,
        total: usize,
    },
    /// This many pictures were made.
    Done(usize),
    Listed(usize),
    Failed(String),
}

pub(crate) enum Job {
    Generate { vector: bool },
    Svg,
    Remix { source: Option<ShapeId> },
    Cutout { shape: ShapeId, chroma: bool },
    Models,
    /// Turn Object in 3D (`ai_photo.rs`).
    Turn { source: ShapeId, transparent: bool },
    /// Depth Map (`ai_photo.rs`).
    Depth { shape: ShapeId, place: bool },
    /// Sketch to Curves (`ai_photo.rs`).
    Sketch { source: ShapeId },
    /// Remove Object (`ai_photo.rs`).
    RemoveObject { shape: ShapeId },
    /// Edit Selection with AI (`ai_photo.rs`, #4171): the part sent, the
    /// picture's size and the selection.
    EditArea {
        shape: ShapeId,
        area: [u32; 4],
        size: (u32, u32),
        sel: Box<image::GrayImage>,
    },
}

/// A request on its way, with its further tries while the service is
/// busy (`ai_retry.rs`).
struct Pending {
    call: crate::ai_retry::Call,
    job: Job,
}

/// A picture link of an answer, being downloaded (E10).
///
/// The download runs on its own thread, so the window keeps answering
/// while the picture comes. The job the picture belongs to travels with
/// it, so the picture that comes is placed as the job asks.
struct PendingLink {
    params: crate::ai_candidates::CandidateParams,
    job: LinkJob,
    rx: std::sync::mpsc::Receiver<Result<Vec<Vec<u8>>, String>>,
}

/// What to do with a picture that came from a link.
///
/// The link answer of a Generate or a Remix goes into the drawing as the
/// picture itself does; any other job keeps the picture in the results.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinkJob {
    Generate { vector: bool },
    Remix { source: Option<ShapeId> },
    Other,
}

impl LinkJob {
    /// The job a picture link belongs to.
    fn of(job: &Job) -> LinkJob {
        match job {
            Job::Generate { vector } => LinkJob::Generate { vector: *vector },
            Job::Remix { source } => LinkJob::Remix { source: *source },
            _ => LinkJob::Other,
        }
    }
}

/// The image service's state for the session.
pub struct ImageSession {
    pub mode: Mode,
    pub prompt: String,
    pub remix_prompt: String,
    pub aspect: Aspect,
    pub style: Option<usize>,
    pub palette: Option<usize>,
    pub vector_style: Option<usize>,
    pub vector_engine: VectorEngine,
    pub count: u8,
    /// Reference pictures of Create (up to [`MAX_REFERENCES`]).
    pub references: Vec<SourceImage>,
    /// Resolution and batching chosen in the new panel.
    pub resolution: ImageResolution,
    pub gen_mode: ImageGenMode,
    pub per_round: u8,
    /// A picked file is on its way into `references`.
    reference_pending: bool,
    /// The reference picture (Remix needs one; Create may use one).
    pub source: Option<SourceImage>,
    /// Pictures go into the drawing as they come (else only to Results).
    pub auto_place: bool,
    /// The settings are folded away to show the results.
    pub folded: bool,
    /// The information page shows instead of the settings.
    pub info: bool,
    pub status: ImageStatus,
    /// Newest first.
    pub results: Vec<GenImage>,
    /// The candidate previewed in Results. Previewing never changes the drawing.
    pub result_index: usize,
    /// The last replacement and its persistent identity, so switching candidates
    /// can reuse it without hiding another original or touching another drawing.
    replacement: Option<(ShapeId, tracedraw_core::document::Uid)>,
    pub models: Vec<String>,
    /// Turn Object in 3D's last settings (`ai_photo.rs`).
    pub turn: crate::ai_photo::TurnState,
    /// Sketch to Curves' last request.
    pub sketch: crate::ai_photo::SketchState,
    /// The last depth map that came, for its bitmap (255 nearest), until
    /// the photo editor takes it (`App::ai_take_depth`).
    pub depth: Option<(ShapeId, image::GrayImage)>,
    pending: Vec<Pending>,
    /// The picture links being downloaded, each on its own thread.
    pending_links: Vec<PendingLink>,
    total: usize,
    pub(crate) made: usize,
    pub(crate) errors: Vec<String>,
    /// Tests: answers requests at once instead of the network.
    pub fake: Option<fn(&HttpRequest) -> HttpResult>,
    /// Tests: the requests sent, newest last.
    pub sent: Vec<HttpRequest>,
    /// Tests: the wait before a request is sent again, in place of the
    /// real waits (none: every try at once).
    pub fake_wait: std::time::Duration,
}

impl Default for ImageSession {
    fn default() -> Self {
        ImageSession {
            mode: Mode::default(),
            prompt: String::new(),
            remix_prompt: String::new(),
            aspect: Aspect::default(),
            style: None,
            palette: None,
            vector_style: None,
            vector_engine: VectorEngine::Trace,
            count: 1,
            references: Vec::new(),
            resolution: ImageResolution::default(),
            gen_mode: ImageGenMode::default(),
            per_round: 1,
            reference_pending: false,
            source: None,
            auto_place: true,
            folded: false,
            info: false,
            status: ImageStatus::default(),
            results: Vec::new(),
            result_index: 0,
            replacement: None,
            models: Vec::new(),
            turn: Default::default(),
            sketch: Default::default(),
            depth: None,
            pending: Vec::new(),
            pending_links: Vec::new(),
            total: 0,
            made: 0,
            errors: Vec::new(),
            fake: None,
            sent: Vec::new(),
            fake_wait: std::time::Duration::ZERO,
        }
    }
}

impl ImageSession {
    pub fn busy(&self) -> bool {
        !self.pending.is_empty() || !self.pending_links.is_empty()
    }

    /// The note to show while a request waits to be sent again because
    /// the service was busy (#2037); none while every request is out.
    pub fn retry_note(&self) -> Option<String> {
        self.pending
            .iter()
            .find_map(|p| p.call.retrying())
            .map(crate::ai_retry::note)
    }

    /// Keep `sent` to its newest eight.
    fn remember_sent(&mut self, http: HttpRequest) {
        self.sent.push(http);
        if self.sent.len() > 8 {
            self.sent.remove(0);
        }
    }
}

impl App {
    /// Download the picture link of an answer on its own thread, so the
    /// window keeps answering while the picture comes.
    ///
    /// The download is made by [`crate::ai_image_result::ingest_result`]
    /// with the real fetcher, so every hop of the link is checked before
    /// it is asked for and a hop to a refused place stops the download.
    pub fn ai_image_start_link(
        &mut self,
        body: String,
        params: crate::ai_candidates::CandidateParams,
        job: Job,
    ) {
        let (tx, rx) = std::sync::mpsc::channel();
        #[cfg(not(target_arch = "wasm32"))]
        {
            std::thread::spawn(move || {
                let fetcher = crate::ai_image_result::NetFetcher;
                let result = crate::ai_image_result::ingest_result(&fetcher, &body)
                    .map(|images| {
                        images
                            .into_iter()
                            .map(|image| image.bytes)
                            .collect::<Vec<Vec<u8>>>()
                    })
                    .map_err(|e| crate::ai_candidates::redact_message(&crate::ai_candidates::ingest_message(&e)));
                let _ = tx.send(result);
            });
        }
        // The browser build has no synchronous fetcher: a link cannot be
        // downloaded there.
        #[cfg(target_arch = "wasm32")]
        {
            let _ = body;
            let _ = tx.send(Err(crate::i18n::tr("aigen.cand_error_fetch")));
        }
        self.ai_image.pending_links.push(PendingLink {
            params,
            job: LinkJob::of(&job),
            rx,
        });
    }

    /// Take in the picture links that came. True while some are still on
    /// their way.
    pub fn ai_image_poll_links(&mut self) -> bool {
        let mut index = 0;
        let mut came = false;
        while index < self.ai_image.pending_links.len() {
            let done = match self.ai_image.pending_links[index].rx.try_recv() {
                Ok(result) => Some(result),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    Some(Err(crate::i18n::tr("aigen.cand_error_fetch")))
                }
            };
            let Some(result) = done else {
                index += 1;
                continue;
            };
            let link = self.ai_image.pending_links.remove(index);
            came = true;
            match result {
                Ok(files) => {
                    // The pictures go into the candidate pool (E10) and
                    // into the results, and are placed as they come.
                    let pictures = crate::ai_candidates::pictures_into_pool(
                        &files,
                        &link.params,
                        &mut self.ai_candidates,
                        crate::ai_image_result::ImageSource::Url,
                    );
                    if pictures.is_empty() {
                        self.ai_image
                            .errors
                            .push(crate::i18n::tr("aiimg.unreadable_image"));
                    } else {
                        for picture in pictures {
                            self.ai_place_linked_picture(picture, link.job.clone());
                        }
                    }
                }
                Err(message) => self
                    .ai_image
                    .errors
                    .push(crate::ai_candidates::redact_message(&message)),
            }
        }
        if came {
            // The pictures that came are in the drawing now: the status
            // says how many were made.
            let done = self.ai_image.total - self.ai_image.pending.len();
            self.ai_image_finish(done);
        }
        !self.ai_image.pending_links.is_empty()
    }

    /// Put a picture that came from a link into the drawing, as a picture
    /// that came in the answer itself is put in.
    fn ai_place_linked_picture(&mut self, img: GenImage, job: LinkJob) {
        match job {
            LinkJob::Generate { vector } => {
                if self.ai_image.auto_place || vector {
                    self.ai_place_image(&img, None, vector);
                } else {
                    self.ai_image.made += 1;
                }
                self.ai_keep_result(img);
            }
            LinkJob::Remix { source } => {
                if self.ai_image.auto_place {
                    self.ai_place_image(&img, source, false);
                } else {
                    self.ai_image.made += 1;
                }
                self.ai_keep_result(img);
            }
            LinkJob::Other => {
                self.ai_image.made += 1;
                self.ai_keep_result(img);
            }
        }
    }

    /// AI features are on (Tools > Options > AI).
    pub fn ai_features_on(&self) -> bool {
        self.settings.ai_enabled
    }

    /// The image calls of the AI service, when it can make pictures.
    pub fn ai_image_prefs(&self) -> Option<ImagePrefs> {
        self.settings.ai.image_prefs()
    }

    /// The image models to choose from: the service's image models once
    /// fetched, else the usual ones, with the image model set up first
    /// when it is in neither (see [`crate::ai::model_choices`]). None when
    /// the service makes no pictures.
    pub fn ai_image_model_choices(&self) -> Vec<String> {
        let Some(prefs) = self.ai_image_prefs() else {
            return Vec::new();
        };
        crate::ai::model_choices(
            &[prefs.model()],
            &self.ai_image.models,
            prefs.provider.preset_models(),
        )
    }

    /// The AI service makes pictures (it can, has a model and its key
    /// where one is needed) and AI features are on. The offline mock needs
    /// no service, model or key; AI features being on is enough.
    pub fn ai_image_ready(&self) -> bool {
        if self.settings.ai.mock {
            return self.ai_features_on();
        }
        let Some(p) = self.ai_image_prefs() else {
            return false;
        };
        self.ai_features_on()
            && !p.model().is_empty()
            && (!p.needs_key() || !self.ai.key.trim().is_empty())
    }

    /// Why the picture commands are greyed, for their hover tips: AI
    /// turned off, a service that makes drawings only, or one not set up.
    /// None when they can run.
    pub fn ai_image_tip(&self) -> Option<String> {
        if !self.ai_features_on() {
            Some(tr("aiimg.off"))
        } else if self.settings.ai.mock {
            None
        } else if !self.settings.ai.can_make_pictures() {
            Some(tr("aiui.drawings_only_tip"))
        } else if !self.ai_image_ready() {
            Some(tr("aiui.set_up_tip"))
        } else {
            None
        }
    }

    /// The drawing service (AI Drawing) is set up and AI features are on.
    pub fn ai_drawing_ready(&self) -> bool {
        self.ai_features_on() && self.ai_ready()
    }

    /// The one bitmap selected, for Remix and Remove Background.
    pub fn ai_source_bitmap(&self) -> Option<(ShapeId, tracedraw_core::SharedBytes)> {
        let sel = self.selected_shapes();
        let [s] = sel.as_slice() else {
            return None;
        };
        match &s.kind {
            ShapeKind::Bitmap { png, .. } => Some((s.id, png.clone())),
            _ => None,
        }
    }

    pub(crate) fn ai_image_problem(&self) -> Option<String> {
        if !self.ai_features_on() {
            Some(tr("aiimg.off"))
        } else if self.settings.ai.mock {
            // Offline mock: no service, key or model needed; a document is.
            if self.has_document() {
                None
            } else {
                Some(tr("ai.need_document"))
            }
        } else if !self.settings.ai.can_make_pictures() {
            Some(tr("aiui.drawings_only_tip"))
        } else if !self.ai_image_ready() {
            Some(tr("aiimg.not_set_up"))
        } else if !self.has_document() {
            Some(tr("ai.need_document"))
        } else {
            None
        }
    }

    /// Send `http` for `job`. A service that is busy for the moment is
    /// asked again by itself, a few times (`ai_retry.rs`, #2037).
    pub(crate) fn ai_image_send(&mut self, http: HttpRequest, job: Job) {
        if !self.ai_features_on() {
            self.ai_image.status = ImageStatus::Failed(tr("aiimg.off"));
            return;
        }
        // Offline mock: fixed-seed sample pictures, no network, no key, nothing sent.
        if self.settings.ai.mock {
            self.ai_image_mock(job);
            return;
        }
        self.ai_image.remember_sent(http.clone());
        let call = crate::ai_retry::Call::start(http, MAX_REPLY, self.ai_image.fake);
        self.ai_image.pending.push(Pending { call, job });
    }

    /// A request nothing is sent for: the offline mock reads only the job.
    fn mock_request() -> HttpRequest {
        HttpRequest {
            method: "POST",
            url: String::new(),
            headers: Vec::new(),
            body: String::new(),
            bytes: Vec::new(),
        }
    }

    /// Offline mock: fixed-seed sample pictures, no network, no key, nothing
    /// sent. Generate and Remix make a deterministic sample PNG; vector
    /// drawings a fixed sample SVG; every other job fails with a message
    /// saying the mock cannot do it.
    fn ai_image_mock(&mut self, job: Job) {
        match job {
            Job::Generate { vector } => {
                let Some(img) = self.mock_picture(0xF00D_CAFE) else {
                    return;
                };
                if self.ai_image.auto_place || vector {
                    self.ai_place_image(&img, None, vector);
                } else {
                    self.ai_image.made += 1;
                }
                self.ai_keep_result(img);
            }
            Job::Remix { source } => {
                let Some(img) = self.mock_picture(0xC0FF_EE) else {
                    return;
                };
                if self.ai_image.auto_place {
                    self.ai_place_image(&img, source, false);
                } else {
                    self.ai_image.made += 1;
                }
                self.ai_keep_result(img);
            }
            Job::Svg => {
                self.ai_place_svg(MOCK_SVG);
            }
            _ => {
                self.ai_image.errors.push(tr("aigen.mock_unsupported"));
                self.ai_image.status = ImageStatus::Failed(tr("aigen.mock_unsupported"));
                return;
            }
        }
        // A placement that failed made nothing and left its reason in `errors`.
        if self.ai_image.made == 0 {
            if let Some(e) = self.ai_image.errors.first().cloned() {
                self.ai_image.status = ImageStatus::Failed(e);
                return;
            }
        }
        self.ai_image.status = ImageStatus::Done(self.ai_image.made);
    }

    /// The sample picture for `seed`, or records why none was made.
    fn mock_picture(&mut self, seed: u64) -> Option<GenImage> {
        match Self::mock_png(seed) {
            Some(img) => Some(img),
            None => {
                self.ai_image.errors.push(tr("aiimg.no_image"));
                self.ai_image.status = ImageStatus::Failed(tr("aiimg.no_image"));
                None
            }
        }
    }

    /// A fixed-seed sample PNG: a coloured grid whose pixels depend only on
    /// `seed` and the coordinates, so every run gives the same bytes.
    fn mock_png(seed: u64) -> Option<GenImage> {
        let width = 512u32;
        let height = 384u32;
        let mut px = Vec::with_capacity((width * height * 4) as usize);
        let mut s = seed;
        for y in 0..height {
            for x in 0..width {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1);
                let v = (s >> 33) as u8;
                let r = v.wrapping_add(x as u8).wrapping_mul(3);
                let g = v.wrapping_add(y as u8).wrapping_mul(5);
                let b = v.wrapping_mul(7);
                px.extend_from_slice(&[r, g, b, 255]);
            }
        }
        let img = image::RgbaImage::from_raw(width, height, px)?;
        let png = crate::bitmap_fx::encode(&img)?;
        Some(GenImage { png, width, height })
    }

    pub(crate) fn ai_image_begin(&mut self, total: usize) {
        self.ai_image.result_index = 0;
        self.ai_image.total = total;
        self.ai_image.made = 0;
        self.ai_image.errors.clear();
        self.ai_image.status = ImageStatus::Waiting { done: 0, total };
    }

    /// The docker's Generate, for its mode.
    pub fn ai_generate(&mut self) {
        match self.ai_image.mode {
            Mode::Create => self.ai_create(false),
            Mode::Vector => self.ai_create(true),
            Mode::Remix => self.ai_remix(),
            Mode::Draw => self.ai_draw(),
        }
    }

    /// The reference picture from the selection: the selected bitmap as
    /// it is, or the selected objects drawn as a picture.
    pub fn ai_source_from_selection(&mut self) {
        if let Some((id, png)) = self.ai_source_bitmap() {
            if let Some(img) = crate::bitmap_fx::decode(&png) {
                self.ai_image.source = Some(SourceImage {
                    png: png.to_vec(),
                    width: img.width(),
                    height: img.height(),
                    shape: Some(id),
                });
                return;
            }
        }
        // Objects of any kind: drawn at a size the services take.
        let Some(b) = self.selection_bounds() else {
            self.ai_image.status = ImageStatus::Failed(tr("aiimg.need_selection"));
            return;
        };
        let longer_in = b.width().max(b.height()).max(0.1) / 25.4;
        let dpi = (1024.0 / longer_in).clamp(10.0, 1200.0);
        match self.render_selection_png(dpi, false) {
            Some((png, w, h, _)) => {
                self.ai_image.source = Some(SourceImage {
                    png,
                    width: w,
                    height: h,
                    shape: None,
                })
            }
            None => self.ai_image.status = ImageStatus::Failed(tr("aiimg.need_selection")),
        }
    }

    /// The reference picture from a file's bytes.
    pub fn ai_source_from_bytes(&mut self, bytes: &[u8]) {
        match to_png(bytes) {
            Some((png, width, height)) => {
                let img = SourceImage {
                    png,
                    width,
                    height,
                    shape: None,
                };
                if std::mem::take(&mut self.ai_image.reference_pending)
                    && self.ai_image.references.len() < MAX_REFERENCES
                {
                    self.ai_image.references.push(img);
                    self.ai_image.source = self.ai_image.references.first().cloned();
                } else {
                    self.ai_image.source = Some(img);
                }
            }
            None => {
                self.ai_image.reference_pending = false;
                self.ai_image.status = ImageStatus::Failed(tr("aiimg.unreadable_image"));
            }
        }
    }

    /// Pick a picture file as the reference picture.
    pub fn ai_source_from_file(&mut self) {
        crate::files::Dialog::new()
            .add_filter(
                tr("aiimg.picture_files"),
                &["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff"],
            )
            .pick_file(self, |app, path| match crate::files::read(&path) {
                Ok(bytes) => app.ai_source_from_bytes(&bytes),
                Err(e) => app.ai_image.status = ImageStatus::Failed(e.to_string()),
            });
    }

    /// Switch the picture service from the new panel's provider list:
    /// the shared AI endpoint and its picture model go with it.
    pub fn ai_image_set_provider(&mut self, provider: ImageProvider) {
        use crate::ai::Provider as ChatProvider;
        self.settings.ai.provider = ChatProvider::OpenAiCompatible;
        self.settings.ai.endpoint = match provider {
            ImageProvider::OpenAi => "https://api.openai.com/v1/chat/completions".to_string(),
            ImageProvider::Gemini => {
                "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
                    .to_string()
            }
            ImageProvider::OpenRouter => format!("{OPENROUTER_BASE}/chat/completions"),
        };
        self.settings.ai.image_model = provider.default_model().to_string();
        self.ai_image.models.clear();
    }

    /// Add the selected picture (or the selection drawn as one) to the
    /// new panel's reference list, up to [`MAX_REFERENCES`].
    pub fn ai_reference_from_selection(&mut self) {
        if self.ai_image.references.len() >= MAX_REFERENCES {
            self.ai_image.status = ImageStatus::Failed(tr("aigen.refs_full"));
            return;
        }
        self.ai_image.source = None;
        self.ai_source_from_selection();
        if let Some(img) = self.ai_image.source.take() {
            self.ai_image.references.push(img);
        }
        self.ai_image.source = self.ai_image.references.first().cloned();
    }

    /// Pick a file as another reference picture of Create.
    pub fn ai_reference_from_file(&mut self) {
        if self.ai_image.references.len() >= MAX_REFERENCES {
            self.ai_image.status = ImageStatus::Failed(tr("aigen.refs_full"));
            return;
        }
        self.ai_image.reference_pending = true;
        self.ai_source_from_file();
    }

    /// Take one reference picture out of the new panel's list.
    pub fn ai_remove_reference(&mut self, index: usize) {
        if index < self.ai_image.references.len() {
            self.ai_image.references.remove(index);
            self.ai_image.source = self.ai_image.references.first().cloned();
        }
    }

    /// The aspect ratio asked for: the reference picture's when matching.
    fn ai_aspect(&self) -> Aspect {
        match (self.ai_image.aspect, &self.ai_image.source) {
            (Aspect::MatchSource, Some(src)) => Aspect::nearest(src.width, src.height),
            (Aspect::MatchSource, None) => Aspect::Square,
            (a, _) => a,
        }
    }

    /// Create image (or vectors): pictures from the prompt, with the
    /// reference picture when there is one, placed on the page.
    pub fn ai_create(&mut self, vector: bool) {
        if self.ai_image.busy() {
            return;
        }
        let words = self.ai_image.prompt.trim().to_string();
        if vector && self.ai_image.vector_engine == VectorEngine::Svg {
            self.ai_create_svg(words);
            return;
        }
        if let Some(p) = self.ai_image_problem() {
            self.ai_image.status = ImageStatus::Failed(p);
            return;
        }
        if words.is_empty() {
            self.ai_image.status = ImageStatus::Failed(tr("aiimg.need_prompt"));
            return;
        }
        let s = &self.ai_image;
        let style = if vector { None } else { s.style };
        let mut prompt = compose_prompt(&words, style, s.palette, vector);
        if let Some((_, w)) = s
            .vector_style
            .filter(|_| vector)
            .and_then(|i| VECTOR_STYLES.get(i))
        {
            prompt.push_str("\n\nStyle: ");
            prompt.push_str(w);
        }
        if s.source.is_some() {
            prompt = format!("Use the attached picture as the reference.\n\n{prompt}");
        }
        let count = s.count.clamp(1, MAX_COUNT);
        if self.settings.ai.mock {
            // Offline mock: sample pictures need no service, key or model.
            let requests = count as usize;
            self.ai_image_begin(requests);
            self.ai_image.results.clear();
            // Each Generate replaces the candidates as well (E10).
            self.ai_candidates.clear();
            for _ in 0..requests {
                self.ai_image_send(Self::mock_request(), Job::Generate { vector });
            }
            self.poll_ai_image();
            return;
        }
        let Some(prefs) = self.ai_image_prefs() else {
            return;
        };
        let key = self.ai.key.clone();
        let aspect = self.ai_aspect();
        let reference = self.ai_image.source.as_ref().map(|s| s.png.clone());
        // Gemini and OpenRouter answer one picture a request, and so do
        // edits.
        let requests = match (prefs.provider, &reference) {
            (ImageProvider::Gemini | ImageProvider::OpenRouter, _) | (_, Some(_)) => count as usize,
            (ImageProvider::OpenAi, None) => 1,
        };
        self.ai_image_begin(requests);
        self.ai_image.results.clear();
        // Each Generate replaces the candidates as well (E10).
        self.ai_candidates.clear();
        for _ in 0..requests {
            let http = match &reference {
                Some(png) => build_reference(&prefs, &key, &prompt, png, aspect),
                None => build_generate(&prefs, &key, &prompt, aspect, count),
            };
            self.ai_image_send(http, Job::Generate { vector });
        }
        self.poll_ai_image();
    }

    /// Create vectors with the drawing service: an SVG drawing imported
    /// as editable shapes.
    fn ai_create_svg(&mut self, words: String) {
        if self.settings.ai.mock {
            // Offline mock: a fixed sample drawing, no service, key or model.
            if !self.ai_features_on() {
                self.ai_image.status = ImageStatus::Failed(tr("aiimg.off"));
                return;
            }
            if !self.has_document() {
                self.ai_image.status = ImageStatus::Failed(tr("ai.need_document"));
                return;
            }
            if words.trim().is_empty() {
                self.ai_image.status = ImageStatus::Failed(tr("aiimg.need_prompt"));
                return;
            }
            self.ai_image_begin(1);
            self.ai_image.results.clear();
            self.ai_image_send(Self::mock_request(), Job::Svg);
            self.poll_ai_image();
            return;
        }
        let problem = if !self.ai_features_on() {
            Some(tr("aiimg.off"))
        } else if !self.ai_drawing_ready() {
            Some(tr("aiimg.svg_needs_drawing"))
        } else if !self.has_document() {
            Some(tr("ai.need_document"))
        } else if words.is_empty() {
            Some(tr("aiimg.need_prompt"))
        } else {
            None
        };
        if let Some(p) = problem {
            self.ai_image.status = ImageStatus::Failed(p);
            return;
        }
        let mut request = format!("Draw: {words}");
        if let Some((_, w)) = self
            .ai_image
            .vector_style
            .and_then(|i| VECTOR_STYLES.get(i))
        {
            request.push_str("\nStyle: ");
            request.push_str(w);
        }
        if let Some((_, w, _)) = self.ai_image.palette.and_then(|i| PALETTES.get(i)) {
            request.push_str("\nColours: ");
            request.push_str(w);
        }
        let a = self.ai_aspect();
        request.push_str(&format!("\nAspect ratio: {}", a.ratio()));
        let http = crate::ai::build_request_with(
            &self.settings.ai,
            &self.ai.key,
            SVG_PROMPT,
            &[(crate::ai::Role::User, request)],
        );
        self.ai_image_begin(1);
        self.ai_image.results.clear();
        self.ai_image_send(http, Job::Svg);
        self.poll_ai_image();
    }

    /// Remix image: the reference picture (or the selected bitmap) changed
    /// as the prompt says; the result goes over the bitmap it came from.
    pub fn ai_remix(&mut self) {
        if self.ai_image.busy() {
            return;
        }
        if let Some(p) = self.ai_image_problem() {
            self.ai_image.status = ImageStatus::Failed(p);
            return;
        }
        if self.ai_image.source.is_none() {
            self.ai_source_from_selection();
            if self.ai_image.source.is_none() {
                self.ai_image.status = ImageStatus::Failed(tr("aiimg.need_bitmap"));
                return;
            }
        }
        let Some(src) = self.ai_image.source.clone() else {
            return;
        };
        let words = self.ai_image.remix_prompt.trim().to_string();
        if words.is_empty() {
            self.ai_image.status = ImageStatus::Failed(tr("aiimg.need_prompt"));
            return;
        }
        let prompt = compose_prompt(&words, self.ai_image.style, self.ai_image.palette, false);
        let count = self.ai_image.count.clamp(1, MAX_COUNT) as usize;
        if self.settings.ai.mock {
            // Offline mock: sample pictures need no service, key or model.
            self.ai_image_begin(count);
            self.ai_image.results.clear();
            // Each Remix replaces the candidates as well (E10).
            self.ai_candidates.clear();
            for _ in 0..count {
                self.ai_image_send(Self::mock_request(), Job::Remix { source: src.shape });
            }
            self.poll_ai_image();
            return;
        }
        let Some(prefs) = self.ai_image_prefs() else {
            return;
        };
        self.ai_image_begin(count);
        self.ai_image.results.clear();
        // Each Remix replaces the candidates as well (E10).
        self.ai_candidates.clear();
        for _ in 0..count {
            let http = build_edit(&prefs, &self.ai.key, &prompt, &src.png, false);
            self.ai_image_send(http, Job::Remix { source: src.shape });
        }
        self.poll_ai_image();
    }

    /// Image > AI Art Styles: remix the selection with the request of
    /// style `i` (the AI Generate docker shows it and the results).
    pub fn ai_art_style(&mut self, i: usize) {
        let Some((_, words)) = ART_STYLES.get(i) else {
            return;
        };
        self.ai_image.mode = Mode::Remix;
        self.ai_image.info = false;
        self.ai_image.remix_prompt = (*words).to_string();
        self.ai_image.style = None;
        self.ai_image.palette = None;
        // The picture picked now, not one chosen before.
        self.ai_image.source = None;
        self.open_ai_generate();
        self.ai_remix();
    }

    /// Image > Remove Background: the selected bitmap's subject kept,
    /// the rest made transparent, as one undo step.
    pub fn ai_remove_background(&mut self) {
        if self.ai_image.busy() {
            return;
        }
        if let Some(p) = self.ai_image_problem() {
            self.status = p.clone();
            self.ai_image.status = ImageStatus::Failed(p);
            return;
        }
        let Some((shape, png)) = self.ai_source_bitmap() else {
            self.status = tr("aiimg.need_bitmap");
            return;
        };
        if self.settings.ai.mock {
            self.ai_image_begin(1);
            self.ai_image_send(Self::mock_request(), Job::Cutout { shape, chroma: false });
            return;
        }
        let Some(prefs) = self.ai_image_prefs() else {
            return;
        };
        let chroma = prefs.provider == ImageProvider::Gemini;
        let prompt = if chroma { CHROMA_PROMPT } else { CUTOUT_PROMPT };
        let http = build_edit(&prefs, &self.ai.key, prompt, &png, !chroma);
        self.ai_image_begin(1);
        self.status = tr("aiimg.removing_background");
        self.ai_image_send(http, Job::Cutout { shape, chroma });
        self.poll_ai_image();
    }

    /// Fetch the service's image models (nothing when it makes drawings
    /// only).
    pub fn ai_image_fetch_models(&mut self) {
        if !self.ai_features_on() {
            self.status = tr("aiimg.off");
            return;
        }
        if self.ai_image.busy() {
            return;
        }
        if self.settings.ai.mock {
            self.ai_image_begin(1);
            self.ai_image_send(Self::mock_request(), Job::Models);
            return;
        }
        let Some(prefs) = self.ai_image_prefs() else {
            return;
        };
        if prefs.needs_key() && self.ai.key.trim().is_empty() {
            self.ai_image.status = ImageStatus::Failed(tr("ai.need_key"));
            return;
        }
        let http = build_models(&prefs, &self.ai.key);
        self.ai_image_begin(1);
        self.ai_image_send(http, Job::Models);
        self.poll_ai_image();
    }

    /// Stop waiting (answers are dropped when they come).
    pub fn ai_image_cancel(&mut self) {
        if !self.ai_image.pending.is_empty() {
            self.ai_image.pending.clear();
            self.ai_image.status = ImageStatus::Idle;
        }
        if !self.ai_image.pending_links.is_empty() {
            self.ai_image.pending_links.clear();
        }
    }

    /// Take in answers that arrived. True while some are still on their
    /// way.
    pub fn poll_ai_image(&mut self) -> bool {
        if !self.ai_features_on() {
            self.ai_image_cancel();
            return false;
        }
        use crate::ai_retry::Polled;
        let (fake, fake_wait) = (self.ai_image.fake, self.ai_image.fake_wait);
        let mut i = 0;
        while i < self.ai_image.pending.len() {
            let mut again = Vec::new();
            let polled = self.ai_image.pending[i]
                .call
                .poll(fake, fake_wait, &mut again);
            for http in again {
                self.ai_image.remember_sent(http);
            }
            let got = match polled {
                Polled::Pending => None,
                Polled::Lost => Some(Err(tr("ai.connection_lost"))),
                Polled::Done(Err(e), _) => Some(Err(crate::ai::network_error(e))),
                // Still busy after every try: said as such.
                Polled::Done(Ok(r), tries) => Some(match crate::ai_retry::gave_up(&r, tries) {
                    Some(e) => Err(e),
                    None => Ok(r),
                }),
            };
            match got {
                Some(result) => {
                    let p = self.ai_image.pending.remove(i);
                    self.ai_image_receive(result, p.job);
                }
                None => i += 1,
            }
        }
        // The picture links of the answers that came (E10): the pictures
        // come in on their own threads and are put in the candidate pool
        // when they arrive.
        let links_waiting = self.ai_image_poll_links();
        if links_waiting {
            return true;
        }
        self.ai_image.busy()
    }

    fn ai_image_receive(&mut self, result: HttpResult, job: Job) {
        let provider = self
            .ai_image_prefs()
            .map(|p| p.provider)
            .unwrap_or_default();
        let done = self.ai_image.total - self.ai_image.pending.len();
        if let Job::Models = job {
            match result.and_then(|r| parse_models(provider, &r)) {
                Ok(m) => {
                    self.ai_image.status = ImageStatus::Listed(m.len());
                    self.ai_image.models = m;
                }
                Err(e) => self.ai_image.status = ImageStatus::Failed(e),
            }
            return;
        }
        if let Job::Svg = job {
            let svg = result
                .and_then(|r| crate::ai::parse_reply(self.settings.ai.provider, &r))
                .and_then(|reply| extract_svg(&reply).ok_or_else(|| tr("aiimg.no_svg")));
            match svg {
                Ok(svg) => self.ai_place_svg(&svg),
                Err(e) => self.ai_image.errors.push(e),
            }
            self.ai_image_finish(done);
            return;
        }
        // A model that cannot be used says so in words of its own
        // (#2042); every other reply is read as before.
        let model = self.ai_image_prefs().map(|p| p.model()).unwrap_or_default();
        // The answer, kept for the candidate pool: it says where the
        // pictures came from (base64 in the answer, a `data:` address, or
        // a link).
        let answer_body = result
            .as_ref()
            .map(|r| r.body.clone())
            .unwrap_or_default();
        // An answer that carries its pictures as base64 or as a link
        // comes through the candidate pool (E10): a link is downloaded
        // there, with every hop of it checked before it is asked for, and
        // a refused hop leaves the pool as it was.
        if crate::ai_candidates::answer_has_link(&answer_body) {
            let params = crate::ai_candidates::current_params(self);
            self.ai_image_start_link(answer_body.clone(), params, job);
            self.ai_image_finish(done);
            return;
        }
        let images = result
            .and_then(|r| match image_model_error(&model, &r) {
                Some(e) => Err(e),
                None => parse_images(provider, &r),
            })
            .and_then(|files| {
                let pngs: Vec<GenImage> = files
                    .iter()
                    .filter_map(|f| to_png(f))
                    .map(|(png, width, height)| GenImage { png, width, height })
                    .collect();
                if pngs.is_empty() {
                    Err(files
                        .first()
                        .map_or_else(|| tr("aiimg.unreadable_image"), |f| unreadable_picture(f)))
                } else {
                    Ok(pngs)
                }
            });
        match images {
            Err(e) => self.ai_image.errors.push(e),
            Ok(images) => match job {
                Job::Generate { vector } => {
                    // The pictures go into the candidate pool as well, so
                    // they can be placed again later (E10).
                    let params = crate::ai_candidates::current_params(self);
                    let source = crate::ai_candidates::answer_source(&answer_body)
                        .unwrap_or(crate::ai_image_result::ImageSource::Base64);
                    for img in images {
                        if self.ai_image.auto_place || vector {
                            self.ai_place_image(&img, None, vector);
                        } else {
                            self.ai_image.made += 1;
                        }
                        self.ai_candidates.push_made(&img, source, params.clone());
                        self.ai_keep_result(img);
                    }
                }
                Job::Remix { source } => {
                    if let Some(img) = images.into_iter().next() {
                        if self.ai_image.auto_place {
                            self.ai_place_image(&img, source, false);
                        } else {
                            self.ai_image.made += 1;
                        }
                        // The picture goes into the candidate pool too, so
                        // it can be placed again later (E10).
                        let params = crate::ai_candidates::current_params(self);
                        let source_kind = crate::ai_candidates::answer_source(&answer_body)
                            .unwrap_or(crate::ai_image_result::ImageSource::Base64);
                        self.ai_candidates.push_made(&img, source_kind, params);
                        self.ai_keep_result(img);
                    }
                }
                Job::Cutout { shape, chroma } => {
                    if let Some(img) = images.into_iter().next() {
                        self.ai_apply_cutout(shape, img, chroma);
                    }
                }
                Job::Turn {
                    source,
                    transparent,
                } => {
                    if let Some(img) = images.into_iter().next() {
                        self.ai_receive_turn(source, img, transparent);
                    }
                }
                Job::Depth { shape, place } => {
                    if let Some(img) = images.into_iter().next() {
                        self.ai_receive_depth(shape, img, place);
                    }
                }
                Job::Sketch { source } => {
                    if let Some(img) = images.into_iter().next() {
                        self.ai_place_image(&img, Some(source), true);
                    }
                }
                Job::RemoveObject { shape } => {
                    if let Some(img) = images.into_iter().next() {
                        self.ai_receive_removed(shape, img);
                    }
                }
                Job::EditArea {
                    shape,
                    area,
                    size,
                    sel,
                } => {
                    if let Some(img) = images.into_iter().next() {
                        self.ai_receive_area(shape, area, size, &sel, img);
                    }
                }
                Job::Models | Job::Svg => {}
            },
        }
        self.ai_image_finish(done);
    }

    fn ai_image_finish(&mut self, done: usize) {
        self.ai_image.status = if self.ai_image.busy() {
            ImageStatus::Waiting {
                done,
                total: self.ai_image.total,
            }
        } else if self.ai_image.made == 0 {
            ImageStatus::Failed(
                self.ai_image
                    .errors
                    .first()
                    .cloned()
                    .unwrap_or_else(|| tr("aiimg.no_image")),
            )
        } else {
            ImageStatus::Done(self.ai_image.made)
        };
    }

    fn ai_keep_result(&mut self, img: GenImage) {
        self.ai_image.results.push(img);
        self.ai_image.results.truncate(MAX_RESULTS);
    }

    /// Put a candidate in place of the selected bitmap. The first replacement
    /// hides the original in its own position in the object stack. Subsequent
    /// candidates change only that replacement. Each action is one undo step.
    pub fn ai_replace_selected_image(&mut self, img: &GenImage) -> bool {
        if img.width == 0 || img.height == 0 || img.png.is_empty() {
            return false;
        }
        let selected = self.selected_shapes();
        let [src] = selected.as_slice() else {
            return false;
        };
        let ShapeKind::Bitmap { rect, fx, .. } = &src.kind else {
            return false;
        };
        use crate::assistant::guard::{check_app, GuardPolicy};
        let policy = GuardPolicy::default();
        // As with safe image replacement, never flatten effects or linked
        // pixels, edit a protected object, or replace a clip frame's outline.
        if self.engine.in_preview()
            || !check_app(self, &policy).can_apply()
            || !self.doc().ancestors(src.id).is_empty()
            || fx.is_some()
            || src.raster_fx.is_some()
            || !src.effects.is_empty()
            || !src.parked_effects.is_empty()
            || src.shadow.is_some()
            || src.data.iter().any(|(key, _)| key == crate::package::LINK_KEY)
            || src.cmyk_bitmap
            || src.picture_inks.is_some()
            || src.opacity_mask.is_some()
            || src.bitmap_alpha_fill
        {
            self.status = tr("aigen.replace_unavailable");
            return false;
        }
        let kind = ShapeKind::Bitmap {
            rect: *rect,
            width_px: img.width,
            height_px: img.height,
            png: img.png.as_slice().into(),
            fx: None,
        };
        let switching = self
            .ai_image
            .replacement
            .is_some_and(|(id, uid)| id == src.id && src.uid == Some(uid));
        let (id, cmds) = if switching {
            (src.id, vec![Command::SetShapeKind { shape: src.id, kind }])
        } else {
            let Some(mut copy) = self.doc().shape_on_page(src.id) else {
                return false;
            };
            let Some(layer) = self.active_layer() else {
                return false;
            };
            let id = self.engine.new_shape_id();
            copy.id = id;
            copy.uid = None;
            copy.kind = kind;
            (
                id,
                vec![
                    Command::AddShape { layer, shape: copy },
                    Command::PlaceBeside {
                        shapes: vec![id],
                        reference: src.id,
                        in_front: true,
                    },
                    Command::SetVisible {
                        shapes: vec![src.id],
                        visible: false,
                    },
                ],
            )
        };
        match self.engine.run_batch(LABEL_GENERATE, &cmds) {
            Ok(()) => {
                self.ai_image.replacement = self
                    .doc()
                    .find_shape(id)
                    .and_then(|s| s.uid.map(|uid| (id, uid)));
                self.select(vec![id]);
                self.status = tr("status.bitmap_replaced");
                true
            }
            Err(e) => {
                self.ai_image.errors.push(e.to_string());
                false
            }
        }
    }

    /// An SVG drawing as one group of editable shapes, centred on the page
    /// within four fifths of it, as one undo step.
    pub fn ai_place_svg(&mut self, svg: &str) {
        use tracedraw_core::geometry::Shape as _;
        let Some(layer) = self.active_layer() else {
            return;
        };
        let parsed =
            tracedraw_io::svg_import::parse(svg, &mut tracedraw_core::id::IdSource::default());
        let shapes = match parsed {
            Ok(p) if !p.shapes.is_empty() => p.shapes,
            Ok(_) => {
                self.ai_image.errors.push(tr("aiimg.no_svg"));
                return;
            }
            Err(e) => {
                self.ai_image
                    .errors
                    .push(trf("aiimg.bad_svg", &[("e", &e)]));
                return;
            }
        };
        let gid = self.engine.new_shape_id();
        let children: Vec<Shape> = shapes
            .into_iter()
            .map(|s| {
                let id = self.engine.new_shape_id();
                crate::app::reid_pub(s, id, &mut self.engine)
            })
            .collect();
        let mut group = Shape::new(gid, ShapeKind::Group { children });
        group.name = Some(tr("aiimg.vector_name"));
        let b = group.page_path().bounding_box();
        if b.width() > 1e-9 && b.height() > 1e-9 {
            let page = self.page_size();
            let k = (page.width * 0.8 / b.width()).min(page.height * 0.8 / b.height());
            let c = b.center();
            group.transform = tracedraw_core::Affine::translate(tracedraw_core::Vec2::new(
                page.width / 2.0,
                page.height / 2.0,
            )) * tracedraw_core::Affine::scale(k)
                * tracedraw_core::Affine::translate(-c.to_vec2());
        }
        if let Err(e) = self.engine.run_batch(
            LABEL_GENERATE,
            &[Command::AddShape {
                layer,
                shape: group,
            }],
        ) {
            self.ai_image.errors.push(e.to_string());
            return;
        }
        self.ai_image.made += 1;
        self.select(vec![gid]);
        self.status = trf(
            "status.ai_image_placed",
            &[("n", &self.ai_image.made.to_string())],
        );
    }

    /// Put a picture on the page: over `over` (a remix, same place and
    /// size) or centred on the page within four fifths of it. `vector`
    /// traces it into shapes.
    pub fn ai_place_image(&mut self, img: &GenImage, over: Option<ShapeId>, vector: bool) {
        let Some(layer) = self.active_layer() else {
            return;
        };
        let (rect, transform) = match over.and_then(|id| self.doc().find_shape(id).cloned()) {
            Some(src) => match &src.kind {
                ShapeKind::Bitmap { rect, .. } => (*rect, src.transform),
                _ => (Rect::ZERO, tracedraw_core::Affine::IDENTITY),
            },
            None => (Rect::ZERO, tracedraw_core::Affine::IDENTITY),
        };
        let rect = if rect.area() > 0.0 {
            // A remix keeps the source's height and its own proportions.
            let w = rect.height() * img.width as f64 / img.height.max(1) as f64;
            Rect::new(rect.x0, rect.y0, rect.x0 + w, rect.y1)
        } else {
            let page = self.page_size();
            let scale =
                (page.width * 0.8 / img.width as f64).min(page.height * 0.8 / img.height as f64);
            let (w, h) = (img.width as f64 * scale, img.height as f64 * scale);
            let (x, y) = ((page.width - w) / 2.0, (page.height - h) / 2.0);
            Rect::new(x, y, x + w, y + h)
        };
        let id = self.engine.new_shape_id();
        let mut shape = Shape::new(
            id,
            ShapeKind::Bitmap {
                rect,
                width_px: img.width,
                height_px: img.height,
                png: img.png.as_slice().into(),
                fx: None,
            },
        );
        shape.transform = transform;
        shape.fill = tracedraw_core::Fill::None;
        shape.stroke = None;
        shape.name = Some(tr("aiimg.object_name"));
        if let Err(e) = self
            .engine
            .run_batch(LABEL_GENERATE, &[Command::AddShape { layer, shape }])
        {
            self.ai_image.errors.push(e.to_string());
            return;
        }
        self.ai_image.made += 1;
        self.select(vec![id]);
        if vector {
            let mut settings = self
                .settings
                .tracing
                .settings(crate::trace::Preset::Clipart);
            settings.delete_original = true;
            self.trace_bitmaps(&settings);
            let traced = self.selection.clone();
            let mut cmds = Vec::new();
            for id in traced {
                cmds.push(Command::SetShapeName {
                    shape: id,
                    name: Some(tr("aiimg.vector_name")),
                });
            }
            let _ = self.engine.run_batch(LABEL_GENERATE, &cmds);
        }
        self.status = trf(
            "status.ai_image_placed",
            &[("n", &self.ai_image.made.to_string())],
        );
    }

    fn ai_apply_cutout(&mut self, shape: ShapeId, img: GenImage, chroma: bool) {
        let Some(src) = self.doc().find_shape(shape).cloned() else {
            self.ai_image.errors.push(tr("aiimg.source_gone"));
            return;
        };
        let ShapeKind::Bitmap { rect, .. } = &src.kind else {
            self.ai_image.errors.push(tr("aiimg.source_gone"));
            return;
        };
        let Some(mut out) = crate::bitmap_fx::decode(&img.png) else {
            self.ai_image.errors.push(tr("aiimg.unreadable_image"));
            return;
        };
        if chroma || !has_transparency(&out) {
            chroma_key(&mut out);
        }
        let Some(png) = crate::bitmap_fx::encode(&out) else {
            return;
        };
        let cmd = Command::SetShapeKind {
            shape,
            kind: ShapeKind::Bitmap {
                rect: *rect,
                width_px: out.width(),
                height_px: out.height(),
                png: png.into(),
                fx: None,
            },
        };
        match self.engine.run_batch(LABEL_CUTOUT, &[cmd]) {
            Ok(_) => {
                self.ai_image.made += 1;
                self.status = tr("status.background_removed");
            }
            Err(e) => self.ai_image.errors.push(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn png(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        let img = RgbaImage::from_fn(w, h, |x, y| Rgba(f(x, y)));
        crate::bitmap_fx::encode(&img).expect("png")
    }

    fn gemini_reply(png: &[u8]) -> HttpResult {
        Ok(HttpResponse {
            retry_after: None,
            status: 200,
            body: json!({"candidates": [{"content": {"parts": [
                {"text": "Here it is"},
                {"inlineData": {"mimeType": "image/png", "data": b64(png)}}
            ]}}]})
            .to_string(),
        })
    }

    /// The one AI service at the preset of `provider` (Gemini or OpenAI),
    /// with a key.
    fn ready_app(provider: ImageProvider) -> App {
        let mut app = App::headless();
        app.settings.ai_enabled = true;
        let preset = match provider {
            ImageProvider::Gemini => "aipreset.gemini",
            ImageProvider::OpenAi => "aipreset.openai",
            ImageProvider::OpenRouter => "aipreset.openrouter",
        };
        let (_, kind, endpoint) = crate::ai::PRESETS
            .iter()
            .find(|(k, _, _)| *k == preset)
            .copied()
            .expect("preset");
        app.settings.ai.provider = kind;
        app.settings.ai.endpoint = endpoint.to_string();
        app.ai.key = "k".into();
        app
    }

    #[test]
    fn pictures_come_from_the_one_service_when_it_can_make_them() {
        let mut app = ready_app(ImageProvider::Gemini);
        let p = app.ai_image_prefs().expect("gemini makes pictures");
        assert_eq!(p.provider, ImageProvider::Gemini);
        assert_eq!(p.model(), "gemini-2.5-flash-image");
        // Gemini's chat address is its OpenAI-compatible one; pictures go
        // to its own API.
        let r = build_generate(&p, &app.ai.key, "a cat", Aspect::Square, 1);
        assert!(r.url.starts_with(
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash-image"
        ));
        assert!(app.ai_image_ready() && app.ai_image_tip().is_none());
        let mut app2 = ready_app(ImageProvider::OpenAi);
        let p = app2.ai_image_prefs().expect("openai makes pictures");
        assert_eq!(
            (p.provider, p.model()),
            (ImageProvider::OpenAi, "gpt-image-1".into())
        );
        assert_eq!(p.endpoint(), "https://api.openai.com/v1");
        app2.settings.ai.image_model = "dall-e-3".into();
        assert_eq!(
            app2.ai_image_prefs().map(|p| p.model()),
            Some("dall-e-3".into())
        );
        // Anthropic and the local chat-only servers make drawings only.
        app.settings.ai = crate::ai::AiPrefs::default();
        assert!(app.ai_image_prefs().is_none() && !app.ai_image_ready());
        assert_eq!(app.ai_image_tip(), Some(tr("aiui.drawings_only_tip")));
        for key in [
            "aipreset.ollama",
            "aipreset.lm_studio",
            "aipreset.llama_cpp",
            "aipreset.vllm",
        ] {
            let (_, kind, endpoint) = crate::ai::PRESETS
                .iter()
                .find(|(k, _, _)| *k == key)
                .copied()
                .expect("preset");
            app.settings.ai.provider = kind;
            app.settings.ai.endpoint = endpoint.to_string();
            app.settings.ai.image_model = "anything".into();
            assert!(!app.settings.ai.can_make_pictures(), "{key}");
            assert!(app.ai_image_prefs().is_none(), "{key}");
        }
        // An address of the user's: pictures at the same base when an
        // image model is given, and no key needed.
        app.settings.ai.endpoint = "http://my-box:9000/v1/chat/completions".into();
        app.settings.ai.image_model.clear();
        assert!(app.settings.ai.can_make_pictures());
        assert!(
            app.ai_image_prefs().is_none(),
            "no image model: no pictures"
        );
        assert_eq!(app.ai_image_tip(), Some(tr("aiui.set_up_tip")));
        app.settings.ai.image_model = "sd-xl".into();
        app.ai.key.clear();
        let p = app.ai_image_prefs().expect("custom");
        assert_eq!(p.endpoint(), "http://my-box:9000/v1");
        assert!(app.ai_image_ready());
        // AI turned off greys everything.
        app.settings.ai_enabled = false;
        assert_eq!(app.ai_image_tip(), Some(tr("aiimg.off")));
    }

    #[test]
    fn requests_are_built_for_both_kinds_of_service() {
        let mut p = ImagePrefs::default();
        let r = build_generate(&p, "key1", "a cat", Aspect::Wide169, 2);
        assert_eq!(
            r.url,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash-image:generateContent"
        );
        assert!(r
            .headers
            .contains(&("x-goog-api-key".into(), "key1".into())));
        let v: Value = serde_json::from_str(&r.body).expect("json");
        assert_eq!(
            v.pointer("/contents/0/parts/0/text")
                .and_then(|t| t.as_str()),
            Some("a cat")
        );
        assert_eq!(
            v.pointer("/generationConfig/imageConfig/aspectRatio")
                .and_then(|t| t.as_str()),
            Some("16:9")
        );
        let e = build_edit(&p, "key1", "make it blue", b"PNG", false);
        let v: Value = serde_json::from_str(&e.body).expect("json");
        assert_eq!(
            v.pointer("/contents/0/parts/0/inline_data/data")
                .and_then(|t| t.as_str()),
            Some(b64(b"PNG").as_str())
        );
        p.provider = ImageProvider::OpenAi;
        let r = build_generate(&p, "key2", "a dog", Aspect::Portrait23, 9);
        assert_eq!(r.url, "https://api.openai.com/v1/images/generations");
        assert!(r
            .headers
            .contains(&("authorization".into(), "Bearer key2".into())));
        let v: Value = serde_json::from_str(&r.body).expect("json");
        assert_eq!(v["n"], 4, "at most four at a time");
        assert_eq!(v["size"], "1024x1536");
        assert!(v.get("response_format").is_none());
        p.model = "dall-e-3".into();
        let v: Value = serde_json::from_str(&build_generate(&p, "", "x", Aspect::Wide169, 1).body)
            .expect("json");
        assert_eq!(
            (v["size"].as_str(), v["response_format"].as_str()),
            (Some("1792x1024"), Some("b64_json"))
        );
        p.model.clear();
        let e = build_edit(&p, "key2", "cut", b"\x89PNGDATA", true);
        assert_eq!(e.url, "https://api.openai.com/v1/images/edits");
        assert!(e.body.is_empty() && !e.bytes.is_empty());
        let text = String::from_utf8_lossy(&e.bytes);
        assert!(text.contains("name=\"background\"\r\n\r\ntransparent"));
        assert!(text.contains("filename=\"image.png\"") && text.contains("PNGDATA"));
        assert!(e
            .headers
            .iter()
            .any(|(k, v)| k == "content-type" && v.starts_with("multipart/form-data; boundary=")));
        // A service at the user's own address may take no key.
        p.endpoint = "http://localhost:8080/v1/".into();
        assert!(!p.needs_key());
        let r = build_generate(&p, "", "x", Aspect::Square, 1);
        assert_eq!(r.url, "http://localhost:8080/v1/images/generations");
        assert!(!r.headers.iter().any(|(k, _)| k == "authorization"));
    }

    #[test]
    fn prompts_carry_style_palette_and_vector_words() {
        let p = compose_prompt("  a fox ", Some(2), Some(1), false);
        assert!(p.starts_with("a fox") && p.contains("Watercolour") && p.contains("grey"));
        let v = compose_prompt("a fox", Some(0), None, true);
        assert!(v.starts_with("Flat vector") && !v.contains("Photorealistic"));
        assert_eq!(
            compose_prompt(&"x".repeat(9000), None, None, false)
                .chars()
                .count(),
            MAX_PROMPT
        );
    }

    /// The six quick presets have a name key and template each, and a
    /// click fills an empty prompt, adds to one already typed, never
    /// repeats a template and stays within the prompt limit.
    #[test]
    fn quick_presets_fill_and_extend_the_prompt_without_duplicates() {
        assert_eq!(QUICK_PRESETS.len(), 6);
        let keys: Vec<_> = QUICK_PRESETS.iter().map(|(key, _)| *key).collect();
        for (i, key) in keys.iter().enumerate() {
            assert!(key.starts_with("aigen.preset_"), "{key}");
            assert!(!keys[..i].contains(key), "{key} is listed twice");
        }
        for (key, template) in QUICK_PRESETS {
            assert!(template.len() > 40, "{key}: {}", template.len());
            let mut prompt = String::new();
            apply_prompt_preset(&mut prompt, template);
            assert_eq!(prompt, template);
            // A second click of the same preset leaves the prompt as it is.
            apply_prompt_preset(&mut prompt, template);
            assert_eq!(prompt, template);
            // Another preset joins it as a paragraph after what was typed.
            let mut typed = "a fox".to_string();
            apply_prompt_preset(&mut typed, template);
            assert!(typed.starts_with("a fox\n\n"));
            assert!(typed.contains(template));
            apply_prompt_preset(&mut typed, template);
            assert!(typed.starts_with("a fox\n\n"));
            // Nothing is cut while under the limit; a long prompt is cut
            // at the limit.
            let mut long = "x".repeat(MAX_PROMPT);
            apply_prompt_preset(&mut long, template);
            assert_eq!(long.chars().count(), MAX_PROMPT);
        }
        let mut prompt = "a fox".to_string();
        apply_prompt_preset(&mut prompt, "   ");
        assert_eq!(prompt, "a fox");
    }

    #[test]
    fn replies_and_errors_are_read() {
        let one = png(2, 2, |_, _| [1, 2, 3, 255]);
        let r = gemini_reply(&one).expect("reply");
        assert_eq!(
            parse_images(ImageProvider::Gemini, &r).expect("images"),
            vec![one.clone()]
        );
        let r = HttpResponse {
            retry_after: None,
            status: 200,
            body: json!({"data": [{"b64_json": b64(&one)}, {"b64_json": b64(&one)}]}).to_string(),
        };
        assert_eq!(
            parse_images(ImageProvider::OpenAi, &r)
                .expect("images")
                .len(),
            2
        );
        let bad = HttpResponse {
            retry_after: None,
            status: 401,
            body: json!({"error": {"message": "Incorrect API key"}}).to_string(),
        };
        assert!(parse_images(ImageProvider::OpenAi, &bad)
            .unwrap_err()
            .contains("Incorrect API key"));
        let blocked = HttpResponse {
            retry_after: None,
            status: 200,
            body: json!({"promptFeedback": {"blockReason": "SAFETY"}}).to_string(),
        };
        assert!(parse_images(ImageProvider::Gemini, &blocked)
            .unwrap_err()
            .contains("SAFETY"));
        let words = HttpResponse {
            retry_after: None,
            status: 200,
            body: json!({"candidates": [{"content": {"parts": [{"text": "I cannot draw that"}]}}]})
                .to_string(),
        };
        assert!(parse_images(ImageProvider::Gemini, &words)
            .unwrap_err()
            .contains("I cannot draw that"));
        let url = HttpResponse {
            retry_after: None,
            status: 200,
            body: json!({"data": [{"url": "https://x"}]}).to_string(),
        };
        assert!(parse_images(ImageProvider::OpenAi, &url).is_err());
        // #4973: pictures as other services send them are read.
        let one = png(3, 2, |_, _| [9, 9, 9, 255]);
        let plain = b64(&one);
        let url_safe = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&one);
        for sent in [
            format!("data:image/png;base64,{plain}"),
            format!("{}\n{}", &plain[..10], &plain[10..]),
            url_safe,
        ] {
            let r = HttpResponse {
                retry_after: None,
                status: 200,
                body: json!({"data": [{"b64_json": sent}]}).to_string(),
            };
            assert_eq!(parse_images(ImageProvider::OpenAi, &r).expect("read"), vec![one.clone()]);
        }
        // An empty picture beside a link is the link, not a broken file.
        let empty = HttpResponse {
            retry_after: None,
            status: 200,
            body: json!({"data": [{"b64_json": "", "url": "https://x"}]}).to_string(),
        };
        assert_eq!(
            parse_images(ImageProvider::OpenAi, &empty).unwrap_err(),
            tr("aiimg.url_reply")
        );
        // A kind TraceDraw does not read is named.
        let avif = b"\0\0\0\x1cftypavif\0\0\0\0avifmif1";
        assert!(to_png(avif).is_none());
        assert!(unreadable_picture(avif).contains("AVIF"));
        assert_eq!(unreadable_picture(b"junk"), tr("aiimg.unreadable_image"));
        let junk = HttpResponse {
            retry_after: None,
            status: 200,
            body: "not json".into(),
        };
        assert!(parse_images(ImageProvider::Gemini, &junk).is_err());
        assert!(to_png(b"not a picture").is_none());
        let models = HttpResponse {
            retry_after: None,
            status: 200,
            body: json!({"models": [{"name": "models/gemini-2.5-flash"}, {"name": "models/gemini-2.5-flash-image"}]}).to_string(),
        };
        assert_eq!(
            parse_models(ImageProvider::Gemini, &models).expect("models"),
            vec!["gemini-2.5-flash-image"]
        );
    }

    #[test]
    fn green_is_keyed_out_and_edges_keep_part_of_their_opacity() {
        let mut img = RgbaImage::from_fn(4, 1, |x, _| {
            Rgba(match x {
                0 => [0, 255, 0, 255],
                1 => [200, 30, 40, 255],
                2 => [90, 170, 90, 255],
                _ => [250, 250, 250, 255],
            })
        });
        chroma_key(&mut img);
        assert_eq!(img.get_pixel(0, 0).0[3], 0);
        assert_eq!(img.get_pixel(1, 0).0, [200, 30, 40, 255]);
        let edge = img.get_pixel(2, 0).0;
        assert!(edge[3] > 0 && edge[3] < 255, "{edge:?}");
        assert!(edge[1] <= 90, "green spill taken out: {edge:?}");
        assert_eq!(img.get_pixel(3, 0).0[3], 255);
    }

    #[test]
    fn nothing_is_sent_while_ai_is_off_or_not_set_up() {
        let mut app = App::headless();
        app.settings.ai_enabled = true;
        app.ai_image.fake = Some(|_| panic!("nothing may be sent"));
        app.ai_image.prompt = "a cat".into();
        // The usual service makes drawings only.
        app.ai.key = "k".into();
        app.ai_create(false);
        assert_eq!(
            app.ai_image.status,
            ImageStatus::Failed(tr("aiui.drawings_only_tip"))
        );
        let mut app = ready_app(ImageProvider::Gemini);
        app.ai_image.fake = Some(|_| panic!("nothing may be sent"));
        app.ai_image.prompt = "a cat".into();
        app.settings.ai_enabled = false;
        app.ai_create(false);
        assert_eq!(app.ai_image.status, ImageStatus::Failed(tr("aiimg.off")));
        app.settings.ai_enabled = true;
        app.ai.key.clear();
        assert!(!app.ai_image_ready());
        app.ai_create(false);
        assert_eq!(
            app.ai_image.status,
            ImageStatus::Failed(tr("aiimg.not_set_up"))
        );
        app.ai.key = "k".into();
        app.ai_image.prompt.clear();
        app.ai_create(false);
        assert_eq!(
            app.ai_image.status,
            ImageStatus::Failed(tr("aiimg.need_prompt"))
        );
        app.ai_remove_background();
        assert!(app.ai_image.sent.is_empty());
    }

    fn count_bitmaps(app: &App) -> usize {
        app.doc()
            .all_layers()
            .flat_map(|l| l.shapes.iter())
            .filter(|s| matches!(s.kind, ShapeKind::Bitmap { .. }))
            .count()
    }

    #[test]
    fn candidates_replace_only_the_selected_bitmap_and_undo_keeps_the_original() {
        use tracedraw_core::document::TextSpan;
        let mut app = App::headless();
        let original = png(8, 8, |_, _| [255, 255, 255, 255]);
        let background = app.new_shape(ShapeKind::Bitmap {
            rect: Rect::new(10.0, 20.0, 50.0, 60.0),
            width_px: 8,
            height_px: 8,
            png: original.clone().into(),
            fx: None,
        }).expect("background");
        let text = app.new_shape(ShapeKind::Text {
            spans: vec![TextSpan::new("Hello", "Selawik", 24.0)],
            origin: tracedraw_core::geometry::Point::new(12.0, 30.0),
            frame: None,
            align: tracedraw_core::TextAlign::Left,
            para: Default::default(),
            on_path: None,
        }).expect("text");
        let text_kind = app.doc().find_shape(text).expect("text").kind.clone();
        let candidate = |color| GenImage {
            png: png(4, 4, |_, _| color),
            width: 4,
            height: 4,
        };
        let first = candidate([220, 20, 20, 255]);
        let second = candidate([20, 20, 220, 255]);
        app.select(vec![text]);
        let before = app.engine.undo_len();
        assert!(!app.ai_replace_selected_image(&first), "text is never replaced");
        assert_eq!(app.engine.undo_len(), before);

        app.select(vec![background]);
        assert!(app.ai_replace_selected_image(&first));
        let replacement = app.selected_shapes().first().expect("replacement").id;
        assert_ne!(replacement, background);
        let source = app.doc().find_shape(background).expect("original");
        assert!(!source.visible);
        assert!(matches!(&source.kind, ShapeKind::Bitmap { png, .. } if png.as_ref() == original.as_slice()));
        let layer = app.doc().all_layers().find(|l| l.shapes.iter().any(|s| s.id == background)).expect("layer");
        let order: Vec<_> = layer.shapes.iter().map(|s| s.id).collect();
        let source_index = order.iter().position(|id| *id == background).expect("original");
        let replacement_index = order.iter().position(|id| *id == replacement).expect("replacement");
        let text_index = order.iter().position(|id| *id == text).expect("text");
        assert_eq!(replacement_index, source_index + 1);
        assert!(replacement_index < text_index, "text stays above the background");
        assert_eq!(app.doc().find_shape(text).expect("text").kind, text_kind);
        assert!(app.ai_replace_selected_image(&second));
        assert_eq!(app.selected_shapes().first().expect("replacement").id, replacement);
        assert_eq!(count_bitmaps(&app), 2, "switching does not add another image");
        let changed = app.doc().find_shape(replacement).expect("replacement");
        assert!(matches!(&changed.kind, ShapeKind::Bitmap { png, rect, .. }
            if png.as_ref() == second.png.as_slice() && *rect == Rect::new(10.0, 20.0, 50.0, 60.0)));
        assert_eq!(app.doc().find_shape(text).expect("text").kind, text_kind);

        app.engine.undo().expect("undo switch");
        let changed = app.doc().find_shape(replacement).expect("first candidate");
        assert!(matches!(&changed.kind, ShapeKind::Bitmap { png, .. } if png.as_ref() == first.png.as_slice()));
        app.engine.undo().expect("undo replacement");
        assert!(app.doc().find_shape(background).expect("original").visible);
        assert!(app.doc().find_shape(replacement).is_none());
        assert_eq!(app.doc().find_shape(text).expect("text").kind, text_kind);
        app.engine.redo().expect("redo replacement");
        assert!(!app.doc().find_shape(background).expect("original").visible);
        assert!(app.doc().find_shape(replacement).is_some());
    }

    #[test]
    fn created_pictures_go_on_the_page_one_undo_step_each() {
        let mut app = ready_app(ImageProvider::Gemini);
        app.ai_image.fake = Some(|_| gemini_reply(&png(40, 20, |_, _| [200, 10, 10, 255])));
        app.ai_image.prompt = "a red banner".into();
        app.ai_image.count = 2;
        app.ai_create(false);
        assert_eq!(app.ai_image.sent.len(), 2, "Gemini: one request a picture");
        assert_eq!(app.ai_image.status, ImageStatus::Done(2));
        assert_eq!(count_bitmaps(&app), 2);
        assert_eq!(app.ai_image.results.len(), 2);
        // Centred on the page within four fifths of its width.
        let s = app.selected_shapes().pop().expect("selected");
        let ShapeKind::Bitmap { rect, .. } = s.kind else {
            panic!()
        };
        let page = app.page_size();
        assert!((rect.width() - page.width * 0.8).abs() < 1e-6);
        assert!(((rect.x0 + rect.x1) / 2.0 - page.width / 2.0).abs() < 1e-6);
        app.undo();
        assert_eq!(count_bitmaps(&app), 1);
    }

    #[test]
    fn vectors_are_traced_from_the_picture() {
        let mut app = ready_app(ImageProvider::Gemini);
        app.ai_image.fake = Some(|_| {
            gemini_reply(&png(64, 64, |x, y| {
                if (x as i32 - 32).pow(2) + (y as i32 - 32).pow(2) < 400 {
                    [20, 60, 200, 255]
                } else {
                    [255, 255, 255, 255]
                }
            }))
        });
        app.ai_image.mode = Mode::Vector;
        app.ai_image.prompt = "a blue dot".into();
        app.ai_generate();
        assert_eq!(app.ai_image.status, ImageStatus::Done(1));
        assert_eq!(
            count_bitmaps(&app),
            0,
            "the picture is replaced by its trace"
        );
        let groups = app
            .doc()
            .all_layers()
            .flat_map(|l| l.shapes.iter())
            .filter(|s| matches!(s.kind, ShapeKind::Group { .. }))
            .count();
        assert_eq!(groups, 1);
    }

    /// Create vectors with Picture + trace (#2042) through the Gemini
    /// Pro image model: its reply holds the pictures it made while
    /// thinking (parts marked `thought`) before the final one. Only the
    /// final picture is taken and traced: one group of curves, no bitmap.
    #[test]
    fn the_pictures_a_model_thought_with_are_not_placed() {
        let mut app = ready_app(ImageProvider::Gemini);
        app.settings.ai.image_model = "gemini-3-pro-image-preview".into();
        app.ai_image.fake = Some(|req| {
            assert!(req
                .url
                .ends_with("/v1beta/models/gemini-3-pro-image-preview:generateContent"));
            let draft = png(32, 32, |x, _| {
                if x < 16 {
                    [200, 30, 30, 255]
                } else {
                    [255, 255, 255, 255]
                }
            });
            let last = png(64, 64, |x, y| {
                if (x as i32 - 32).pow(2) + (y as i32 - 32).pow(2) < 400 {
                    [20, 60, 200, 255]
                } else {
                    [255, 255, 255, 255]
                }
            });
            Ok(HttpResponse {
                retry_after: None,
                status: 200,
                body: json!({"candidates": [{"content": {"parts": [
                    {"text": "Planning the cross.", "thought": true},
                    {"inlineData": {"mimeType": "image/png", "data": b64(&draft)}, "thought": true},
                    {"inlineData": {"mimeType": "image/png", "data": b64(&last)}, "thoughtSignature": "abc"},
                ]}}]})
                .to_string(),
            })
        });
        app.ai_image.mode = Mode::Vector;
        app.ai_image.vector_engine = VectorEngine::Trace;
        app.ai_image.vector_style = Some(0);
        app.ai_image.prompt = "Minimalist Maltese cross logo".into();
        app.ai_generate();
        assert_eq!(app.ai_image.status, ImageStatus::Done(1));
        assert_eq!(app.ai_image.results.len(), 1);
        assert_eq!(app.ai_image.results[0].width, 64, "the final picture");
        assert_eq!(count_bitmaps(&app), 0);
        let groups = app
            .doc()
            .all_layers()
            .flat_map(|l| l.shapes.iter())
            .filter(|s| matches!(s.kind, ShapeKind::Group { .. }))
            .count();
        assert_eq!(groups, 1);
    }

    /// When the image model cannot be used (#2042), the panel says why
    /// and what to do instead of the service's bare error: a key whose
    /// plan has no quota for the model (free keys and image models), and
    /// a model that makes no pictures.
    #[test]
    fn an_image_model_that_cannot_be_used_is_said_plainly() {
        let mut app = ready_app(ImageProvider::Gemini);
        app.settings.ai.image_model = "gemini-3-pro-image-preview".into();
        app.ai_image.mode = Mode::Vector;
        app.ai_image.prompt = "Minimalist Maltese cross logo".into();
        let failed = |app: &mut App| {
            app.ai_image.sent.clear();
            app.ai_generate();
            assert_eq!(app.ai_image.sent.len(), 1, "not sent again");
            match &app.ai_image.status {
                ImageStatus::Failed(e) => e.clone(),
                s => panic!("{s:?}"),
            }
        };
        // A free key: the quota of the model is zero.
        app.ai_image.fake = Some(|_| {
            Ok(HttpResponse {
                retry_after: None,
                status: 429,
                body: json!({"error": {"code": 429, "status": "RESOURCE_EXHAUSTED", "message": "You exceeded your current quota, please check your plan and billing details. * Quota exceeded for metric: generativelanguage.googleapis.com/generate_content_free_tier_requests, limit: 0, model: gemini-3-pro-image"}}).to_string(),
            })
        });
        let e = failed(&mut app);
        assert!(
            e.starts_with(&trf(
                "aiimg.error_no_quota",
                &[("model", "gemini-3-pro-image-preview"), ("status", "429")]
            )),
            "{e}"
        );
        assert!(e.contains("SVG"), "the way that needs no image model: {e}");
        assert!(e.contains("limit: 0"), "the service's words follow: {e}");
        // A quota that is used up, not zero, reads as before.
        app.ai_image.fake = Some(|_| {
            Ok(HttpResponse {
                retry_after: None,
                status: 429,
                body:
                    json!({"error": {"message": "Quota exceeded, limit: 100, please retry in 30s"}})
                        .to_string(),
            })
        });
        let e = failed(&mut app);
        assert!(
            e.starts_with(&trf("ai.error_rate_limited", &[("status", "429")])),
            "{e}"
        );
        // A model that writes text only.
        app.settings.ai.image_model = "gemini-2.5-flash".into();
        app.ai_image.fake = Some(|_| {
            Ok(HttpResponse {
                retry_after: None,
                status: 400,
                body: json!({"error": {"code": 400, "status": "INVALID_ARGUMENT", "message": "The requested combination of response modalities (TEXT, IMAGE) is not supported by the model. models/gemini-2.5-flash accepts the following combination of response modalities: * TEXT"}}).to_string(),
            })
        });
        let e = failed(&mut app);
        assert!(
            e.starts_with(&trf(
                "aiimg.error_not_image_model",
                &[("model", "gemini-2.5-flash"), ("status", "400")]
            )),
            "{e}"
        );
        // It answered with words and no picture.
        app.ai_image.fake = Some(|_| {
            Ok(HttpResponse {
                retry_after: None,
                status: 200,
                body: json!({"candidates": [{"content": {"parts": [{"text": "Here is a description of a Maltese cross."}]}}]}).to_string(),
            })
        });
        let e = failed(&mut app);
        assert!(e.contains("Here is a description"), "{e}");
        assert_eq!(count_bitmaps(&app), 0);
    }

    #[test]
    fn remix_and_remove_background_work_on_the_selected_bitmap() {
        let mut app = ready_app(ImageProvider::Gemini);
        let src = png(8, 8, |_, _| [255, 255, 255, 255]);
        let id = app
            .new_shape(ShapeKind::Bitmap {
                rect: Rect::new(10.0, 10.0, 50.0, 50.0),
                width_px: 8,
                height_px: 8,
                png: src.into(),
                fx: None,
            })
            .expect("bitmap");
        app.select(vec![id]);
        // Remove Background through a service that paints the back green.
        app.ai_image.fake = Some(|_| {
            gemini_reply(&png(8, 8, |x, _| {
                if x < 4 {
                    [0, 255, 0, 255]
                } else {
                    [180, 40, 40, 255]
                }
            }))
        });
        app.ai_remove_background();
        assert_eq!(app.ai_image.status, ImageStatus::Done(1));
        let body: Value = serde_json::from_str(&app.ai_image.sent[0].body).expect("json");
        assert!(body.to_string().contains("#00FF00"));
        let s = app.doc().find_shape(id).cloned().expect("shape");
        let ShapeKind::Bitmap { png: out, rect, .. } = &s.kind else {
            panic!()
        };
        assert_eq!(*rect, Rect::new(10.0, 10.0, 50.0, 50.0), "stays in place");
        let img = crate::bitmap_fx::decode(out).expect("png");
        assert_eq!(img.get_pixel(0, 0).0[3], 0);
        assert_eq!(img.get_pixel(7, 0).0[3], 255);
        app.undo();
        let s = app.doc().find_shape(id).cloned().expect("shape");
        let ShapeKind::Bitmap { png: back, .. } = &s.kind else {
            panic!()
        };
        assert_eq!(
            crate::bitmap_fx::decode(back)
                .expect("png")
                .get_pixel(0, 0)
                .0,
            [255, 255, 255, 255]
        );
        // Remix adds the changed picture over the source.
        app.select(vec![id]);
        app.ai_image.mode = Mode::Remix;
        app.ai_image.remix_prompt = "make it red".into();
        app.ai_image.fake = Some(|_| gemini_reply(&png(16, 8, |_, _| [255, 0, 0, 255])));
        app.ai_generate();
        assert_eq!(count_bitmaps(&app), 2);
        let s = app.selected_shapes().pop().expect("remix");
        let ShapeKind::Bitmap { rect, .. } = s.kind else {
            panic!()
        };
        assert!((rect.height() - 40.0).abs() < 1e-9 && (rect.width() - 80.0).abs() < 1e-9);
    }

    #[test]
    fn art_styles_remix_the_selection_with_their_request() {
        let mut app = ready_app(ImageProvider::Gemini);
        let pic = png(8, 8, |_, _| [255, 255, 255, 255]);
        let layer = app.active_layer().expect("a layer");
        let id = app.engine.new_shape_id();
        let mut s = Shape::new(
            id,
            ShapeKind::Bitmap {
                rect: Rect::new(10.0, 10.0, 50.0, 50.0),
                width_px: 8,
                height_px: 8,
                png: pic.into(),
                fx: Default::default(),
            },
        );
        s.fill = tracedraw_core::Fill::None;
        app.run(tracedraw_core::Command::AddShape { layer, shape: s });
        app.select(vec![id]);
        app.ai_image.style = Some(0);
        app.ai_image.fake = Some(|_| gemini_reply(&png(8, 8, |_, _| [0, 0, 255, 255])));
        app.ai_art_style(2);
        assert_eq!(app.ai_image.mode, Mode::Remix);
        assert_eq!(app.ai_image.style, None);
        assert_eq!(app.ai_image.remix_prompt, ART_STYLES[2].1);
        assert!(app.ai_image.sent[0].body.contains("pencil sketch"));
        assert_eq!(app.docker_tab, crate::app::DockerTab::AiGenerate);
        assert_eq!(count_bitmaps(&app), 2);
        // Every style has its menu name.
        for (key, words) in ART_STYLES {
            assert_ne!(crate::i18n::tr(key), key);
            assert!(words.contains("Keep its subject"));
        }
    }

    thread_local! {
        /// How many more requests the test service answers "busy".
        static BUSY: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    /// A busy image service (503, #2037) is asked again by itself, and
    /// the picture comes.
    #[test]
    fn a_busy_image_service_is_asked_again() {
        let mut app = ready_app(ImageProvider::Gemini);
        BUSY.with(|b| b.set(2));
        app.ai_image.fake = Some(|_| {
            let left = BUSY.with(|b| b.get());
            if left > 0 {
                BUSY.with(|b| b.set(left - 1));
                return Ok(HttpResponse {
                    retry_after: None,
                    status: 503,
                    body: json!({"error": {"code": 503, "message": "The model is overloaded.", "status": "UNAVAILABLE"}}).to_string(),
                });
            }
            gemini_reply(&png(8, 8, |_, _| [200, 30, 30, 255]))
        });
        app.ai_image.prompt = "a red square".into();
        app.ai_create(false);
        assert_eq!(app.ai_image.sent.len(), 3);
        assert_eq!(app.ai_image.status, ImageStatus::Done(1));
        assert_eq!(count_bitmaps(&app), 1);
        // One that stays busy: every try, then the plain message.
        BUSY.with(|b| b.set(100));
        app.ai_image.sent.clear();
        app.ai_create(false);
        assert_eq!(app.ai_image.sent.len(), 4);
        match &app.ai_image.status {
            ImageStatus::Failed(e) => assert!(
                e.starts_with(&trf(
                    "ai.error_busy_retried",
                    &[("status", "503"), ("n", "4")]
                )) && e.contains("The model is overloaded"),
                "{e}"
            ),
            s => panic!("{s:?}"),
        }
        assert!(!app.ai_image.busy());
    }

    #[test]
    fn errors_of_the_service_are_shown_and_nothing_is_placed() {
        let mut app = ready_app(ImageProvider::OpenAi);
        app.ai_image.fake = Some(|_| {
            Ok(HttpResponse {
                retry_after: None,
                status: 429,
                body: json!({"error": {"message": "Rate limit reached"}}).to_string(),
            })
        });
        app.ai_image.prompt = "x".into();
        app.ai_create(false);
        match &app.ai_image.status {
            ImageStatus::Failed(e) => assert!(e.contains("429") && e.contains("Rate limit")),
            s => panic!("{s:?}"),
        }
        assert_eq!(count_bitmaps(&app), 0);
        app.ai_image.fake = Some(|_| Err("network down".into()));
        app.ai_create(false);
        assert_eq!(
            app.ai_image.status,
            ImageStatus::Failed(trf("ai.network_error", &[("e", "network down")]))
        );
    }

    #[test]
    fn aspect_ratios_match_the_reference_picture() {
        assert_eq!(Aspect::nearest(1600, 900), Aspect::Wide169);
        assert_eq!(Aspect::nearest(1000, 1000), Aspect::Square);
        assert_eq!(Aspect::nearest(800, 1000), Aspect::Portrait45);
        assert_eq!(Aspect::nearest(2100, 900), Aspect::Ultrawide219);
        let mut app = ready_app(ImageProvider::Gemini);
        app.ai_image.aspect = Aspect::MatchSource;
        assert_eq!(app.ai_aspect(), Aspect::Square, "no reference: square");
        app.ai_source_from_bytes(&png(30, 20, |_, _| [1, 2, 3, 255]));
        assert_eq!(app.ai_aspect(), Aspect::Landscape32);
        app.ai_source_from_bytes(b"junk");
        assert!(matches!(app.ai_image.status, ImageStatus::Failed(_)));
    }

    #[test]
    fn an_example_image_goes_with_the_prompt() {
        let mut app = ready_app(ImageProvider::Gemini);
        app.ai_image.fake = Some(|_| gemini_reply(&png(8, 8, |_, _| [9, 9, 9, 255])));
        app.ai_source_from_bytes(&png(4, 4, |_, _| [200, 0, 0, 255]));
        app.ai_image.prompt = "the same in blue".into();
        app.ai_create(false);
        let body: Value = serde_json::from_str(&app.ai_image.sent[0].body).expect("json");
        assert!(body
            .pointer("/contents/0/parts/0/inline_data/data")
            .is_some());
        assert!(body.to_string().contains("reference"));
        // With the OpenAI API the example is edited.
        let mut app = ready_app(ImageProvider::OpenAi);
        app.ai_image.fake = Some(|_| {
            Ok(HttpResponse {
                retry_after: None,
                status: 200,
                body: json!({"data": [{"b64_json": b64(&png(4, 4, |_, _| [1, 1, 1, 255]))}]})
                    .to_string(),
            })
        });
        app.ai_source_from_bytes(&png(4, 4, |_, _| [200, 0, 0, 255]));
        app.ai_image.prompt = "x".into();
        app.ai_image.count = 2;
        app.ai_create(false);
        assert_eq!(app.ai_image.sent.len(), 2);
        assert!(app
            .ai_image
            .sent
            .iter()
            .all(|r| r.url.ends_with("/images/edits")));
    }

    #[test]
    fn results_replace_the_last_ones_and_can_stay_out_of_the_drawing() {
        let mut app = ready_app(ImageProvider::Gemini);
        app.ai_image.fake = Some(|_| gemini_reply(&png(8, 8, |_, _| [9, 9, 9, 255])));
        app.ai_image.prompt = "x".into();
        app.ai_image.count = 3;
        app.ai_create(false);
        assert_eq!(app.ai_image.results.len(), 3);
        app.ai_image.auto_place = false;
        app.ai_image.count = 1;
        app.ai_create(false);
        assert_eq!(
            app.ai_image.results.len(),
            1,
            "a new Generate replaces them"
        );
        assert_eq!(count_bitmaps(&app), 3, "not inserted");
        assert_eq!(app.ai_image.status, ImageStatus::Done(1));
    }

    #[test]
    fn svg_vectors_come_from_the_drawing_service_as_shapes() {
        assert_eq!(
            extract_svg(
                "Here:\n```svg\n<svg viewBox='0 0 10 10'><rect width='5' height='5'/></svg>\n```"
            ),
            Some("<svg viewBox='0 0 10 10'><rect width='5' height='5'/></svg>".to_string())
        );
        assert_eq!(extract_svg("no drawing"), None);
        // The usual service (Messages API), without a key: nothing is sent.
        let mut app = App::headless();
        app.settings.ai_enabled = true;
        app.ai_image.mode = Mode::Vector;
        app.ai_image.vector_engine = VectorEngine::Svg;
        app.ai_image.prompt = "a red square and a blue circle".into();
        app.ai_generate();
        assert_eq!(
            app.ai_image.status,
            ImageStatus::Failed(tr("aiimg.svg_needs_drawing"))
        );
        app.ai.key = "k".into();
        app.ai_image.fake = Some(|_| {
            Ok(HttpResponse {
                retry_after: None,
                status: 200,
                body: json!({
                    "content": [{"type": "text", "text": "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 50'><rect x='0' y='0' width='40' height='40' fill='#ff0000'/><circle cx='75' cy='25' r='20' fill='#0000ff'/></svg>"}],
                    "stop_reason": "end_turn"
                })
                .to_string(),
            })
        });
        app.ai_generate();
        assert_eq!(app.ai_image.status, ImageStatus::Done(1));
        let body: Value = serde_json::from_str(&app.ai_image.sent[0].body).expect("json");
        assert!(body["system"].as_str().is_some_and(|t| t.contains("SVG")));
        let g = app.selected_shapes().pop().expect("group");
        let ShapeKind::Group { children } = &g.kind else {
            panic!("a group");
        };
        assert_eq!(children.len(), 2);
        assert_eq!(g.name.as_deref(), Some(tr("aiimg.vector_name").as_str()));
        // Fitted to four fifths of the page width.
        use tracedraw_core::geometry::Shape as _;
        let b = g.page_path().bounding_box();
        assert!(
            (b.width() - app.page_size().width * 0.8).abs() < 0.5,
            "{}",
            b.width()
        );
        app.undo();
        assert!(app.doc().all_layers().all(|l| l.shapes.is_empty()));
    }

    #[test]
    fn mock_generate_needs_no_key_and_repeats_exactly() {
        // The default service makes no pictures and no key is set: the
        // mock still runs generate, result and placement.
        let mut app = App::headless();
        app.settings.ai_enabled = true;
        app.settings.ai.mock = true;
        app.ai.key.clear();
        assert!(app.ai_image_ready());
        assert!(app.ai_image_tip().is_none());
        assert!(app.ai_image_problem().is_none());
        app.ai_image.prompt = "a cat".into();
        app.ai_create(false);
        assert_eq!(app.ai_image.status, ImageStatus::Done(1));
        assert_eq!(count_bitmaps(&app), 1, "auto-place puts it on the page");
        assert!(app.ai_image.sent.is_empty(), "nothing was sent");
        let first = app.ai_image.results[0].clone();
        assert_eq!((first.width, first.height), (512, 384));
        assert!(!first.png.is_empty());
        // A second run with the same seed gives the very same bytes.
        let mut again = App::headless();
        again.settings.ai_enabled = true;
        again.settings.ai.mock = true;
        again.ai_image.prompt = "a cat".into();
        again.ai_create(false);
        assert_eq!(again.ai_image.results[0].png, first.png);
        // One undo step takes the placed sample back off.
        app.undo();
        assert_eq!(count_bitmaps(&app), 0);
    }

    #[test]
    fn mock_remix_makes_its_own_fixed_sample() {
        let mut app = App::headless();
        app.settings.ai_enabled = true;
        app.settings.ai.mock = true;
        app.ai_image.source = Some(SourceImage {
            png: png(16, 16, |_, _| [10, 20, 30, 255]),
            width: 16,
            height: 16,
            shape: None,
        });
        app.ai_image.remix_prompt = "make it brighter".into();
        app.ai_remix();
        assert_eq!(app.ai_image.status, ImageStatus::Done(1));
        assert_eq!(app.ai_image.results.len(), 1);
        assert_eq!(count_bitmaps(&app), 1);
        assert!(app.ai_image.sent.is_empty(), "nothing was sent");
        // Remix has its own seed, unlike Generate's sample.
        let mut gen = App::headless();
        gen.settings.ai_enabled = true;
        gen.settings.ai.mock = true;
        gen.ai_image.prompt = "a cat".into();
        gen.ai_create(false);
        assert_ne!(gen.ai_image.results[0].png, app.ai_image.results[0].png);
    }

    #[test]
    fn mock_svg_vector_draws_a_fixed_sample_group() {
        let mut app = App::headless();
        app.settings.ai_enabled = true;
        app.settings.ai.mock = true;
        app.ai_image.mode = Mode::Vector;
        app.ai_image.vector_engine = VectorEngine::Svg;
        app.ai_image.prompt = "a poster".into();
        app.ai_generate();
        assert_eq!(app.ai_image.status, ImageStatus::Done(1));
        assert!(app.ai_image.sent.is_empty(), "nothing was sent");
        assert_eq!(count_bitmaps(&app), 0);
        let g = app.selected_shapes().pop().expect("group");
        assert!(matches!(&g.kind, ShapeKind::Group { .. }));
        assert_eq!(g.name.as_deref(), Some(tr("aiimg.vector_name").as_str()));
        app.undo();
        assert!(app.doc().all_layers().all(|l| l.shapes.is_empty()));
    }

    #[test]
    fn mock_off_by_default_uses_the_normal_path() {
        let mut app = ready_app(ImageProvider::Gemini);
        assert!(!app.settings.ai.mock, "real mode is the default");
        assert!(!crate::ai::AiPrefs::default().mock);
        app.ai_image.fake =
            Some(|_| gemini_reply(&png(8, 8, |x, y| [x as u8, y as u8, 0, 255])));
        app.ai_image.prompt = "a cat".into();
        app.ai_create(false);
        // The real send path ran: a request was made and its reply read.
        assert!(!app.ai_image.sent.is_empty());
        assert_eq!(app.ai_image.results.len(), 1);
        assert_eq!(
            (app.ai_image.results[0].width, app.ai_image.results[0].height),
            (8, 8)
        );
    }

    #[test]
    fn mock_unsupported_job_fails_without_network() {
        let mut app = App::headless();
        app.settings.ai_enabled = true;
        app.settings.ai.mock = true;
        app.ai_image_send(App::mock_request(), Job::Models);
        assert_eq!(
            app.ai_image.status,
            ImageStatus::Failed(tr("aigen.mock_unsupported"))
        );
        assert!(app.ai_image.sent.is_empty(), "nothing was sent");
        // The same failure through the panel's own entry point.
        app.ai_image_fetch_models();
        assert_eq!(
            app.ai_image.status,
            ImageStatus::Failed(tr("aigen.mock_unsupported"))
        );
        assert!(app.ai_image.sent.is_empty(), "nothing was sent");
    }
}
