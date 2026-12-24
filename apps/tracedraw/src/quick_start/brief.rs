use super::{OrderDraft, ProductKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Table,
    Manual,
    Image,
}

#[derive(Default)]
pub(crate) struct Brief {
    pub sizes: Vec<(u32, u32)>,
    pub kinds: Vec<ProductKind>,
    pub quantities: Vec<u32>,
    pub sources: Vec<Source>,
}

fn insert<T: PartialEq>(values: &mut Vec<T>, value: T) {
    if !values.contains(&value) {
        values.push(value);
    }
}

fn number(text: &str) -> Option<(u32, &str)> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let (digits, rest) = text.split_at(end);
    let value = digits.parse::<u32>().ok()?;
    (value > 0).then_some((value, rest.trim_start()))
}

fn dimension(text: &str) -> Option<(u32, &str)> {
    let (n, rest) = number(text)?;
    let rest = rest
        .strip_prefix("mm")
        .or_else(|| rest.strip_prefix("毫米"))
        .unwrap_or(rest);
    (n <= 100_000).then_some((n, rest.trim_start()))
}

fn size(text: &str) -> Option<((u32, u32), &str)> {
    let (width, rest) = dimension(text)?;
    let (height, rest) = dimension(rest.strip_prefix(['x', '×', '*', '乘'])?.trim_start())?;
    if rest.starts_with(['.', '厘', '米', '英', '寸'])
        || rest.starts_with(|c: char| c.is_ascii_alphabetic())
    {
        return None;
    }
    Some(((width, height), rest))
}

impl Brief {
    pub fn parse(note: &str) -> Self {
        let mut result = Self::default();
        let text = note.to_ascii_lowercase();
        for (word, kind) in [
            ("名片", ProductKind::Card),
            ("海报", ProductKind::Poster),
            ("标签", ProductKind::Label),
            ("贴纸", ProductKind::Label),
        ] {
            if text.contains(word) {
                insert(&mut result.kinds, kind);
            }
        }
        for (word, source) in [
            ("表格", Source::Table),
            ("csv", Source::Table),
            ("excel", Source::Table),
            ("手动", Source::Manual),
            ("手填", Source::Manual),
            ("图片", Source::Image),
            ("照片", Source::Image),
        ] {
            if text.contains(word) {
                insert(&mut result.sources, source);
            }
        }
        let mut rest = text.as_str();
        while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
            let (prefix, digits) = rest.split_at(start);
            rest = digits.trim_start_matches(|c: char| c.is_ascii_digit());
            if prefix.ends_with(['-', '.', '−']) {
                continue;
            }
            if let Some((pair, tail)) = size(digits) {
                insert(&mut result.sizes, pair);
                rest = tail;
            } else if let Some((n, tail)) = number(digits) {
                if n <= 1_000_000 && tail.starts_with(['张', '份', '枚', '件']) {
                    insert(&mut result.quantities, n);
                }
            }
        }
        result
    }

    pub fn empty(&self) -> bool {
        self.sizes.is_empty()
            && self.kinds.is_empty()
            && self.quantities.is_empty()
            && self.sources.is_empty()
    }

    pub fn conflicts(&self) -> bool {
        self.sizes.len() > 1
            || self.kinds.len() > 1
            || self.quantities.len() > 1
            || self.sources.len() > 1
    }

    pub fn apply(&self, draft: &mut OrderDraft) -> bool {
        if self.empty() || self.conflicts() {
            return false;
        }
        if let Some(&pair) = self.sizes.first() {
            (draft.width_mm, draft.height_mm) = pair;
        }
        if let Some(&kind) = self.kinds.first() {
            draft.kind = kind;
        }
        if let Some(&quantity) = self.quantities.first() {
            draft.quantity = quantity;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_card_without_saving_note_or_source() {
        let brief = Brief::parse(r"90×54 mm 名片 200 张，数据来自表格 C:\sample\mock.csv");
        assert_eq!(brief.sources, [Source::Table]);
        let mut draft = OrderDraft::default();
        assert!(brief.apply(&mut draft));
        assert_eq!(draft.kind, ProductKind::Card);
        assert_eq!(
            (draft.width_mm, draft.height_mm, draft.quantity),
            (90, 54, 200)
        );
        assert_eq!(
            serde_json::to_value(draft).expect("draft"),
            serde_json::json!({"version":1,"kind":"card","width_mm":90,"height_mm":54,"quantity":200})
        );
    }

    #[test]
    fn choices_must_be_resolved_before_any_field_changes() {
        let mut brief = Brief::parse("海报 90x54 或 100 × 60毫米，名片 20份或30张，来自图片或表格");
        let mut draft = OrderDraft::default();
        assert_eq!(brief.sizes, [(90, 54), (100, 60)]);
        assert!(!brief.apply(&mut draft));
        brief.sizes.retain(|&s| s == (100, 60));
        assert!(!brief.apply(&mut draft));
        brief.kinds.truncate(1);
        assert!(!brief.apply(&mut draft));
        brief.quantities.truncate(1);
        assert!(!brief.apply(&mut draft));
        assert_eq!(draft, OrderDraft::default());
        brief.sources.truncate(1);
        assert!(brief.apply(&mut draft));
        assert_eq!((draft.width_mm, draft.height_mm), (100, 60));
    }

    #[test]
    fn equivalent_mentions_preserve_unspecified_fields() {
        let brief = Brief::parse("标签贴纸 30 mm X 40 mm，30*40，手动填写");
        let mut draft = OrderDraft {
            quantity: 50,
            ..Default::default()
        };
        assert!(brief.apply(&mut draft));
        assert_eq!(draft.quantity, 50);
        assert_eq!(draft.kind, ProductKind::Label);
        assert_eq!(brief.sources, [Source::Manual]);
        assert_eq!(brief.sizes, [(30, 40)]);
    }

    #[test]
    fn rejects_invalid_and_unsupported_numbers() {
        let brief =
            Brief::parse("0×20 10×0 100001×1 9×5cm 9.5×6 -3份 0张 1000001份 99999999999999999张");
        assert!(brief.empty());
    }
}
