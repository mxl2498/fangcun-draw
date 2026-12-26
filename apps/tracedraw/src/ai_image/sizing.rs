//! Image size capabilities and request parameters for the picture panel.

use super::{Aspect, ImageProvider, ImageResolution};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Capability {
    Fixed,
    Tiered,
    Unknown,
}

/// The effective size to send. A missing tier means the model uses its
/// native resolution. OpenAI uses pixel dimensions instead of a tier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SizePlan {
    pub ratio: &'static str,
    pub tier: Option<&'static str>,
    pub pixels: Option<String>,
    pub notice: Option<&'static str>,
}

fn capability(provider: ImageProvider, model: &str) -> Capability {
    let model = model.trim().to_ascii_lowercase();
    let name = model.rsplit('/').next().unwrap_or("");
    match provider {
        ImageProvider::OpenAi
            if name.starts_with("gpt-image-2")
                && !name.starts_with("gpt-image-20") =>
        {
            Capability::Tiered
        }
        ImageProvider::OpenAi
            if name.starts_with("gpt-image-1") || name.starts_with("dall-e-") =>
        {
            Capability::Fixed
        }
        ImageProvider::Gemini | ImageProvider::OpenRouter
            if name.starts_with("gemini-3-pro-image")
                || name.starts_with("gemini-3.1-flash-image")
                || name.starts_with("gemini-nano-banana-") =>
        {
            Capability::Tiered
        }
        ImageProvider::Gemini | ImageProvider::OpenRouter
            if name.starts_with("gemini-2.5-flash-image") =>
        {
            Capability::Fixed
        }
        _ => Capability::Unknown,
    }
}

pub fn supports_tier(provider: ImageProvider, model: &str, tier: ImageResolution) -> bool {
    tier == ImageResolution::K1 || capability(provider, model) == Capability::Tiered
}

impl ImageResolution {
    pub fn value(self) -> &'static str {
        match self {
            Self::K1 => "1K",
            Self::K2 => "2K",
            Self::K4 => "4K",
        }
    }
}

/// Resolve a selection without silently reducing the requested resolution.
/// Unknown models keep the existing 1K behaviour and display a warning.
pub fn plan(
    provider: ImageProvider,
    model: &str,
    aspect: Aspect,
    tier: ImageResolution,
) -> Result<SizePlan, &'static str> {
    let cap = capability(provider, model);
    if !supports_tier(provider, model, tier) {
        return Err(if cap == Capability::Unknown {
            "aigen.size_unknown"
        } else {
            "aigen.size_fixed"
        });
    }
    let mut notice = match cap {
        Capability::Fixed => Some("aigen.size_fixed"),
        Capability::Unknown => Some("aigen.size_unknown"),
        Capability::Tiered => None,
    };
    let mut pixels = None;
    if provider == ImageProvider::OpenAi {
        let size = if cap == Capability::Tiered {
            pixel_size(aspect, tier)
        } else if model.trim().to_ascii_lowercase().starts_with("dall-e-2") {
            "1024x1024".to_string()
        } else {
            aspect.openai_size(model).to_string()
        };
        let exact = cap == Capability::Tiered
            || (aspect == Aspect::Square)
            || (!model.starts_with("dall-e-")
                && matches!(aspect, Aspect::Landscape32 | Aspect::Portrait23));
        if !exact && notice != Some("aigen.size_unknown") {
            notice = Some("aigen.size_approx");
        }
        pixels = Some(size);
    }
    Ok(SizePlan {
        ratio: aspect.ratio(),
        tier: (cap == Capability::Tiered && provider != ImageProvider::OpenAi)
            .then_some(tier.value()),
        pixels,
        notice,
    })
}

/// Fit the requested aspect into the pixel limits of flexible image models.
/// Edges are multiples of 16 and the largest tier stays within 8,294,400 pixels.
fn pixel_size(aspect: Aspect, tier: ImageResolution) -> String {
    let ratio = aspect.value();
    let area: f64 = match tier {
        ImageResolution::K1 => 1_048_576.0,
        ImageResolution::K2 => 4_194_304.0,
        ImageResolution::K4 => 8_294_400.0,
    };
    let mut w = (area * ratio).sqrt();
    let mut h = (area / ratio).sqrt();
    let scale = (3840.0 / w.max(h)).min(1.0);
    w *= scale;
    h *= scale;
    let w = ((w / 16.0).round() as u32 * 16).clamp(16, 3840);
    let h = ((h / 16.0).round() as u32 * 16).clamp(16, 3840);
    // Round down if rounding both edges exceeded the provider's pixel cap.
    let (w, h) = if u64::from(w) * u64::from(h) > 8_294_400 {
        if w >= h {
            (w.saturating_sub(16), h)
        } else {
            (w, h.saturating_sub(16))
        }
    } else {
        (w, h)
    };
    format!("{w}x{h}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_models_reject_unavailable_tiers() {
        for (provider, model) in [
            (ImageProvider::Gemini, "gemini-2.5-flash-image"),
            (ImageProvider::OpenAi, "gpt-image-1"),
            (ImageProvider::OpenRouter, "google/gemini-2.5-flash-image"),
        ] {
            assert!(plan(provider, model, Aspect::Square, ImageResolution::K1).is_ok());
            assert_eq!(
                plan(provider, model, Aspect::Square, ImageResolution::K4),
                Err("aigen.size_fixed")
            );
        }
        assert_eq!(
            plan(ImageProvider::OpenAi, "custom", Aspect::Square, ImageResolution::K2),
            Err("aigen.size_unknown")
        );
    }

    #[test]
    fn provider_plans_preserve_ratio_and_tier() {
        let g = plan(
            ImageProvider::Gemini,
            "gemini-3-pro-image-preview",
            Aspect::Wide169,
            ImageResolution::K2,
        )
        .expect("plan");
        assert_eq!((g.ratio, g.tier), ("16:9", Some("2K")));
        let r = plan(
            ImageProvider::OpenRouter,
            "google/gemini-3-pro-image",
            Aspect::Portrait34,
            ImageResolution::K4,
        )
        .expect("plan");
        assert_eq!((r.ratio, r.tier), ("3:4", Some("4K")));
        let o = plan(
            ImageProvider::OpenAi,
            "gpt-image-2",
            Aspect::Wide169,
            ImageResolution::K4,
        )
        .expect("plan");
        assert_eq!(o.pixels.as_deref(), Some("3840x2160"));
    }

    #[test]
    fn fixed_sizes_and_flexible_limits_are_respected() {
        let p = plan(
            ImageProvider::OpenAi,
            "dall-e-3",
            Aspect::Wide169,
            ImageResolution::K1,
        )
        .expect("plan");
        assert_eq!(p.pixels.as_deref(), Some("1792x1024"));
        assert_eq!(p.notice, Some("aigen.size_approx"));
        for a in Aspect::ALL {
            for t in ImageResolution::ALL {
                let size = pixel_size(a, t);
                let (w, h) = size.split_once('x').expect("dimensions");
                let (w, h) = (
                    w.parse::<u32>().expect("width"),
                    h.parse::<u32>().expect("height"),
                );
                assert_eq!((w % 16, h % 16), (0, 0));
                assert!(w <= 3840 && h <= 3840 && u64::from(w) * u64::from(h) <= 8_294_400);
            }
        }
    }
}
