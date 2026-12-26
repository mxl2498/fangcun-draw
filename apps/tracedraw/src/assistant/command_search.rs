//! Command palette search (E12).
//!
//! The caller supplies the commands as [`CommandEntry`] values and the
//! document's shortcuts as [`DocumentShortcut`] values, so this module
//! never hard-codes the product's command list. [`search`] matches a
//! query against each title and its keywords, case-insensitively and by
//! substring, and expands the query through a [`Synonyms`] table so that
//! Chinese synonyms such as 抠图 and 去背景 reach the same command.
//!
//! [`Palette`] is the state machine: closed or open, the query text, the
//! selected index and the visible results. [`Palette::press`] handles
//! Ctrl+K (open or close), Esc (close and clear the query), Up and Down
//! (move the selection and wrap) and Enter (run the selected command, or
//! report why it cannot run without changing anything).
//! [`shortcut_conflict`] checks a palette shortcut against the
//! caller's document shortcuts and reports a collision, so the palette
//! never steals a shortcut the document already uses.
//!
//! There is no interface rendering, no network, no clock and no file
//! access here. Every input is bounded: a query longer than
//! [`MAX_QUERY_BYTES`] is cut on a character boundary, synonym terms and
//! the scanned part of each entry are capped, and nothing here can panic
//! on caller input.

/// The largest query accepted, in UTF-8 bytes; longer text is cut on a
/// character boundary.
pub const MAX_QUERY_BYTES: usize = 128;

/// The largest synonym term accepted, in UTF-8 bytes.
pub const MAX_TERM_BYTES: usize = 64;

/// The most synonym groups the table keeps.
pub const MAX_SYNONYM_GROUPS: usize = 128;

/// The most distinct terms all synonym groups together keep.
pub const MAX_SYNONYM_TERMS: usize = 256;

/// The part of a command title that matching reads, in UTF-8 bytes.
pub const MAX_TITLE_BYTES: usize = 256;

/// The part of one keyword that matching reads, in UTF-8 bytes.
pub const MAX_KEYWORD_BYTES: usize = 128;

/// The most keywords of an entry that matching reads.
pub const MAX_KEYWORDS: usize = 32;

/// The most entries one search or palette reads.
pub const MAX_ENTRIES: usize = 1024;

/// The largest shortcut text checked against document shortcuts, in
/// bytes.
pub const MAX_SHORTCUT_BYTES: usize = 64;

/// The shortcut the palette opens and closes with: Ctrl+K.
pub const PALETTE_SHORTCUT: &str = "Ctrl+K";

/// The readable reason given when a command is disabled without naming a
/// reason of its own.
pub const DEFAULT_UNAVAILABLE_REASON: &str = "This command cannot run right now.";

/// The synonym pairs [`Synonyms::built_in`] starts with.
const BUILT_IN_PAIRS: [(&str, &str); 10] = [
    ("抠图", "去背景"),
    ("去背景", "移除背景"),
    ("去背景", "去除背景"),
    ("撤销", "撤回"),
    ("重做", "恢复"),
    ("保存", "存盘"),
    ("打开", "载入"),
    ("导出", "输出"),
    ("复制", "拷贝"),
    ("新建", "创建"),
];

/// A table of synonym groups the caller can extend.
///
/// Terms are matched whole and without regard to case after trimming;
/// [`Synonyms::add`] links two terms and merges any groups that already
/// hold either one, so links are transitive in both directions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Synonyms {
    groups: Vec<Vec<String>>,
}

impl Synonyms {
    /// The table with the built-in pairs: 抠图, 去背景, 移除背景 and
    /// 去除背景 share one group, and common pairs such as 撤销/撤回,
    /// 导出/输出 and 复制/拷贝 are linked. More pairs are added with
    /// [`Synonyms::add`].
    pub fn built_in() -> Self {
        let mut table = Synonyms::empty();
        for (a, b) in BUILT_IN_PAIRS {
            let _ = table.add(a, b);
        }
        table
    }

    /// An empty table; only the query text itself matches.
    pub fn empty() -> Self {
        Synonyms {
            groups: Vec::new(),
        }
    }

    /// Link `a` and `b` as synonyms, merging the groups that hold
    /// either. Terms are trimmed and stored lower case; empty terms,
    /// terms past [`MAX_TERM_BYTES`], a term linked to itself, links that
    /// would pass [`MAX_SYNONYM_GROUPS`] and links that would pass
    /// [`MAX_SYNONYM_TERMS`] are refused. Returns whether `a` and `b` are
    /// in the same group after the call.
    pub fn add(&mut self, a: &str, b: &str) -> bool {
        let Some(a) = normalize_term(a) else {
            return false;
        };
        let Some(b) = normalize_term(b) else {
            return false;
        };
        if a == b {
            return false;
        }
        let group_a = self
            .groups
            .iter()
            .position(|group| group.iter().any(|term| term == &a));
        let group_b = self
            .groups
            .iter()
            .position(|group| group.iter().any(|term| term == &b));
        match (group_a, group_b) {
            (Some(x), Some(y)) if x == y => true,
            (Some(x), Some(y)) => {
                let Some(mut moved) = self.groups.get(y).cloned() else {
                    return false;
                };
                self.groups.remove(y);
                let target = if y < x { x - 1 } else { x };
                match self.groups.get_mut(target) {
                    Some(group) => {
                        group.append(&mut moved);
                        true
                    }
                    None => false,
                }
            }
            (Some(x), None) => {
                if !self.has_room_for(1) {
                    return false;
                }
                match self.groups.get_mut(x) {
                    Some(group) => {
                        group.push(b);
                        true
                    }
                    None => false,
                }
            }
            (None, Some(y)) => {
                if !self.has_room_for(1) {
                    return false;
                }
                match self.groups.get_mut(y) {
                    Some(group) => {
                        group.push(a);
                        true
                    }
                    None => false,
                }
            }
            (None, None) => {
                if self.groups.len() >= MAX_SYNONYM_GROUPS || !self.has_room_for(2) {
                    return false;
                }
                self.groups.push(vec![a, b]);
                true
            }
        }
    }

    /// Every term linked to `term`, including `term` itself, lower case.
    /// Empty when the table has no group for `term`.
    pub fn terms(&self, term: &str) -> Vec<String> {
        let Some(term) = normalize_term(term) else {
            return Vec::new();
        };
        match self
            .groups
            .iter()
            .find(|group| group.iter().any(|known| known == &term))
        {
            Some(group) => group.clone(),
            None => Vec::new(),
        }
    }

    /// Whether the table has no synonym groups.
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    fn has_room_for(&self, extra: usize) -> bool {
        let used = self
            .groups
            .iter()
            .fold(0usize, |total, group| total.saturating_add(group.len()));
        used.saturating_add(extra) <= MAX_SYNONYM_TERMS
    }
}

impl Default for Synonyms {
    fn default() -> Self {
        Synonyms::built_in()
    }
}

fn normalize_term(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_TERM_BYTES {
        return None;
    }
    let lowered = trimmed.to_lowercase();
    if lowered.len() > MAX_TERM_BYTES {
        return None;
    }
    Some(lowered)
}

/// One command the caller offers to the palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandEntry {
    /// Stable identifier the caller acts on when the command runs.
    pub id: String,
    /// Display title that is also searched.
    pub title: String,
    /// Extra search words, including Chinese synonyms.
    pub keywords: Vec<String>,
    /// Whether the command can run right now.
    pub enabled: bool,
    /// Why the command cannot run now; used when `enabled` is false.
    /// When it is missing or blank, [`DEFAULT_UNAVAILABLE_REASON`] is
    /// reported instead.
    pub reason: Option<String>,
}

impl CommandEntry {
    /// A command that can run now, with no keywords.
    pub fn new(id: &str, title: &str, keywords: &[&str]) -> Self {
        CommandEntry {
            id: id.to_string(),
            title: title.to_string(),
            keywords: keywords.iter().map(|word| (*word).to_string()).collect(),
            enabled: true,
            reason: None,
        }
    }

    /// The same command marked as unable to run now, with the readable
    /// reason shown when Enter is pressed on it.
    pub fn unavailable(mut self, reason: &str) -> Self {
        self.enabled = false;
        self.reason = Some(reason.to_string());
        self
    }

    /// The same command with one more keyword.
    pub fn with_keyword(mut self, keyword: &str) -> Self {
        self.keywords.push(keyword.to_string());
        self
    }

    /// Why the command cannot run now, or `None` when it is enabled. A
    /// disabled entry always gives a readable reason, falling back to
    /// [`DEFAULT_UNAVAILABLE_REASON`] when none was set.
    pub fn unavailable_reason(&self) -> Option<&str> {
        if self.enabled {
            return None;
        }
        match self.reason.as_deref().map(str::trim) {
            Some(reason) if !reason.is_empty() => Some(reason),
            _ => Some(DEFAULT_UNAVAILABLE_REASON),
        }
    }
}

/// Where a matched command ranks in the results, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchRank {
    /// No query was typed; every entry is listed in its original order.
    All,
    /// The query or a synonym equals the title.
    ExactTitle,
    /// The title starts with the query or a synonym.
    TitlePrefix,
    /// A keyword contains the query or a synonym.
    Keyword,
    /// The title contains the query or a synonym after its start.
    TitleContains,
}

/// One entry matched by [`search`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    /// The entry's position in the slice given to [`search`].
    pub index: usize,
    /// The entry's stable identifier.
    pub id: String,
    /// How the entry matched.
    pub rank: MatchRank,
}

/// Search `entries` for `query`, best match first.
///
/// Matching is case-insensitive and by substring on the title and on
/// every keyword, expanded through `synonyms`. Results are sorted by
/// [`MatchRank`] and then by original entry order, so the same input
/// always gives the same list. A query that is empty or only spaces
/// lists the entries (up to [`MAX_ENTRIES`]) in their original order
/// with rank [`MatchRank::All`]. A query past [`MAX_QUERY_BYTES`] is cut
/// on a character boundary first.
pub fn search(entries: &[CommandEntry], query: &str, synonyms: &Synonyms) -> Vec<SearchHit> {
    let (bounded, _) = bound_query(query);
    let base = bounded.trim();
    if base.is_empty() {
        return entries
            .iter()
            .take(MAX_ENTRIES)
            .enumerate()
            .map(|(index, entry)| SearchHit {
                index,
                id: entry.id.clone(),
                rank: MatchRank::All,
            })
            .collect();
    }
    let terms = expand_query(base, synonyms);
    let mut hits = Vec::new();
    for (index, entry) in entries.iter().take(MAX_ENTRIES).enumerate() {
        if let Some(rank) = match_rank(entry, &terms) {
            hits.push(SearchHit {
                index,
                id: entry.id.clone(),
                rank,
            });
        }
    }
    hits.sort_by_key(|hit| (hit.rank, hit.index));
    hits
}

fn match_rank(entry: &CommandEntry, terms: &[String]) -> Option<MatchRank> {
    if terms.is_empty() {
        return None;
    }
    let title = bounded_lower(&entry.title, MAX_TITLE_BYTES);
    if terms.iter().any(|term| title.as_str() == term.as_str()) {
        return Some(MatchRank::ExactTitle);
    }
    if terms.iter().any(|term| title.starts_with(term.as_str())) {
        return Some(MatchRank::TitlePrefix);
    }
    let keyword_match = entry
        .keywords
        .iter()
        .take(MAX_KEYWORDS)
        .map(|keyword| bounded_lower(keyword, MAX_KEYWORD_BYTES))
        .any(|keyword| terms.iter().any(|term| keyword.contains(term.as_str())));
    if keyword_match {
        return Some(MatchRank::Keyword);
    }
    if terms.iter().any(|term| title.contains(term.as_str())) {
        return Some(MatchRank::TitleContains);
    }
    None
}

fn expand_query(query: &str, synonyms: &Synonyms) -> Vec<String> {
    let base = bounded_lower(query, MAX_QUERY_BYTES);
    let mut terms = vec![base.clone()];
    for term in synonyms.terms(&base) {
        if !terms.contains(&term) {
            terms.push(term);
        }
    }
    terms
}

fn bound_query(text: &str) -> (String, bool) {
    let mut out = String::new();
    let mut truncated = false;
    for c in text.chars() {
        if out.len().saturating_add(c.len_utf8()) > MAX_QUERY_BYTES {
            truncated = true;
            break;
        }
        out.push(c);
    }
    (out, truncated)
}

fn bounded_lower(text: &str, max_bytes: usize) -> String {
    let mut out = String::new();
    for c in text.trim().chars() {
        for lower in c.to_lowercase() {
            if out.len().saturating_add(lower.len_utf8()) > max_bytes {
                return out;
            }
            out.push(lower);
        }
    }
    out
}

/// What [`Palette::set_query`] did with the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryUpdate {
    /// The query fit [`MAX_QUERY_BYTES`] and was stored as given.
    Stored,
    /// The query was past [`MAX_QUERY_BYTES`] and was cut on a character
    /// boundary.
    Truncated,
}

/// A key the palette understands. The interface maps Ctrl+K to
/// [`PaletteKey::Toggle`], Esc to [`PaletteKey::Escape`], the arrow keys
/// to [`PaletteKey::Up`] and [`PaletteKey::Down`], and Enter to
/// [`PaletteKey::Enter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteKey {
    /// Ctrl+K: open when closed, close when open.
    Toggle,
    /// Esc: close and clear the query.
    Escape,
    /// Up arrow: select the previous result, wrapping to the last.
    Up,
    /// Down arrow: select the next result, wrapping to the first.
    Down,
    /// Enter: run the selected command or report why it cannot run.
    Enter,
}

/// What [`Palette::press`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteOutcome {
    /// The key changed nothing, for example Enter with no results or an
    /// arrow key while closed.
    Ignored,
    /// Ctrl+K opened the palette with an empty query.
    Opened,
    /// Ctrl+K or Esc closed the palette and cleared the query.
    Closed,
    /// Up or Down moved the selection to this index into `results()`.
    Selected(usize),
    /// Enter ran this command. The palette closed and cleared itself.
    Run { id: String },
    /// Enter refused this command because it cannot run now. `reason`
    /// says why; the query, results and selection are unchanged.
    Unavailable { id: String, reason: String },
}

/// The command palette state: closed or open, the query text, the
/// selected index into the visible results, and the results themselves.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Palette {
    open: bool,
    query: String,
    selected: usize,
    results: Vec<SearchHit>,
}

impl Palette {
    /// A closed palette with an empty query and no results.
    pub fn new() -> Self {
        Palette::default()
    }

    /// Whether the palette is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The current query text.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// The selected index into [`Palette::results`]; 0 when there are no
    /// results.
    pub fn selected(&self) -> usize {
        self.selected
    }

    /// The visible results, best match first.
    pub fn results(&self) -> &[SearchHit] {
        &self.results
    }

    /// Open the palette with an empty query, listing every entry in its
    /// original order. An already open palette starts fresh.
    pub fn open(&mut self, entries: &[CommandEntry], synonyms: &Synonyms) {
        self.open = true;
        self.query.clear();
        self.selected = 0;
        self.results = search(entries, "", synonyms);
    }

    /// Close the palette and clear the query, the selection and the
    /// visible results.
    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.selected = 0;
        self.results.clear();
    }

    /// Replace the query, cutting it on a character boundary when it is
    /// past [`MAX_QUERY_BYTES`]. The results are recomputed and the
    /// selection returns to the first result.
    pub fn set_query(
        &mut self,
        query: &str,
        entries: &[CommandEntry],
        synonyms: &Synonyms,
    ) -> QueryUpdate {
        let (bounded, truncated) = bound_query(query);
        self.query = bounded;
        self.selected = 0;
        self.results = search(entries, &self.query, synonyms);
        if truncated {
            QueryUpdate::Truncated
        } else {
            QueryUpdate::Stored
        }
    }

    /// Handle one palette key. Ctrl+K toggles the palette, Esc closes
    /// and clears it, Up and Down move the selection and wrap around,
    /// and Enter runs the selected command when it can run, or reports
    /// its reason without changing anything when it cannot. A query
    /// with no matches leaves Enter with nothing to do.
    pub fn press(
        &mut self,
        key: PaletteKey,
        entries: &[CommandEntry],
        synonyms: &Synonyms,
    ) -> PaletteOutcome {
        match key {
            PaletteKey::Toggle => {
                if self.open {
                    self.close();
                    PaletteOutcome::Closed
                } else {
                    self.open(entries, synonyms);
                    PaletteOutcome::Opened
                }
            }
            PaletteKey::Escape => {
                if self.open {
                    self.close();
                    PaletteOutcome::Closed
                } else {
                    PaletteOutcome::Ignored
                }
            }
            PaletteKey::Up => self.move_selection(true),
            PaletteKey::Down => self.move_selection(false),
            PaletteKey::Enter => self.enter(entries),
        }
    }

    fn move_selection(&mut self, up: bool) -> PaletteOutcome {
        if !self.open {
            return PaletteOutcome::Ignored;
        }
        let len = self.results.len();
        if len == 0 {
            return PaletteOutcome::Ignored;
        }
        let current = if self.selected < len { self.selected } else { 0 };
        let next = if up {
            if current == 0 {
                len - 1
            } else {
                current - 1
            }
        } else if current.saturating_add(1) >= len {
            0
        } else {
            current.saturating_add(1)
        };
        self.selected = next;
        PaletteOutcome::Selected(next)
    }

    fn enter(&mut self, entries: &[CommandEntry]) -> PaletteOutcome {
        if !self.open {
            return PaletteOutcome::Ignored;
        }
        let Some(hit) = self.results.get(self.selected) else {
            return PaletteOutcome::Ignored;
        };
        let hit_id = hit.id.clone();
        let Some(entry) = entries
            .iter()
            .find(|entry| entry.id.as_str() == hit_id.as_str())
        else {
            return PaletteOutcome::Ignored;
        };
        if let Some(reason) = entry.unavailable_reason() {
            return PaletteOutcome::Unavailable {
                id: entry.id.clone(),
                reason: reason.to_string(),
            };
        }
        let id = entry.id.clone();
        self.close();
        PaletteOutcome::Run { id }
    }
}

/// A shortcut the document already uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentShortcut {
    /// The shortcut text as `crate::shortcuts` writes it, for example
    /// "Ctrl+K".
    pub shortcut: String,
    /// What the shortcut runs, for example "Break Apart".
    pub action: String,
}

impl DocumentShortcut {
    /// A document shortcut and the action that runs with it.
    pub fn new(shortcut: &str, action: &str) -> Self {
        DocumentShortcut {
            shortcut: shortcut.to_string(),
            action: action.to_string(),
        }
    }
}

/// A candidate palette shortcut that a document shortcut already uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutConflict {
    /// The candidate shortcut that was checked.
    pub candidate: String,
    /// The document shortcut it collides with.
    pub document: String,
    /// What the document shortcut runs.
    pub action: String,
}

/// Check `candidate` (for example [`PALETTE_SHORTCUT`]) against the
/// shortcuts the document already uses.
///
/// Two shortcuts collide when they name the same key and modifiers,
/// ignoring key case and treating Ctrl and Cmd alike, the same rule as
/// `crate::shortcuts::same`. Returns the first conflicting document
/// shortcut in the caller's order, or `None` when the palette can take
/// `candidate` without stealing one. A candidate past
/// [`MAX_SHORTCUT_BYTES`] or one that names no shortcut reports no
/// conflict.
pub fn shortcut_conflict(
    candidate: &str,
    document: &[DocumentShortcut],
) -> Option<ShortcutConflict> {
    if candidate.len() > MAX_SHORTCUT_BYTES || crate::shortcuts::parse(candidate).is_none() {
        return None;
    }
    document
        .iter()
        .find(|used| {
            !used.shortcut.is_empty()
                && used.shortcut.len() <= MAX_SHORTCUT_BYTES
                && crate::shortcuts::same(candidate, &used.shortcut)
        })
        .map(|used| ShortcutConflict {
            candidate: candidate.to_string(),
            document: used.shortcut.clone(),
            action: used.action.clone(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entries() -> Vec<CommandEntry> {
        vec![
            CommandEntry::new("copy", "Copy", &["duplicate", "复制"]),
            CommandEntry::new("copy_style", "Copy style", &["style"]),
            CommandEntry::new("paste", "Paste", &["clipboard"]),
            CommandEntry::new("history", "Recent copy history", &["list"]),
            CommandEntry::new("select_all", "Select all", &["全选"]),
        ]
    }

    #[test]
    fn ctrl_k_opens_and_closes_the_palette() {
        let entries = sample_entries();
        let synonyms = Synonyms::default();
        let mut palette = Palette::new();
        assert!(!palette.is_open());

        assert_eq!(
            palette.press(PaletteKey::Toggle, &entries, &synonyms),
            PaletteOutcome::Opened
        );
        assert!(palette.is_open());
        assert_eq!(palette.query(), "");
        assert_eq!(palette.selected(), 0);
        assert_eq!(palette.results().len(), entries.len());
        assert!(palette
            .results()
            .iter()
            .all(|hit| hit.rank == MatchRank::All));

        assert_eq!(
            palette.press(PaletteKey::Toggle, &entries, &synonyms),
            PaletteOutcome::Closed
        );
        assert!(!palette.is_open());
        assert_eq!(palette.query(), "");
        assert!(palette.results().is_empty());
    }

    #[test]
    fn escape_closes_and_clears_the_query() {
        let entries = sample_entries();
        let synonyms = Synonyms::default();
        let mut palette = Palette::new();
        assert_eq!(
            palette.press(PaletteKey::Escape, &entries, &synonyms),
            PaletteOutcome::Ignored
        );

        palette.press(PaletteKey::Toggle, &entries, &synonyms);
        palette.set_query("copy", &entries, &synonyms);
        palette.press(PaletteKey::Down, &entries, &synonyms);
        assert!(palette.is_open());
        assert_eq!(palette.query(), "copy");

        assert_eq!(
            palette.press(PaletteKey::Escape, &entries, &synonyms),
            PaletteOutcome::Closed
        );
        assert!(!palette.is_open());
        assert_eq!(palette.query(), "");
        assert_eq!(palette.selected(), 0);
        assert!(palette.results().is_empty());

        // Reopening starts clean.
        assert_eq!(
            palette.press(PaletteKey::Toggle, &entries, &synonyms),
            PaletteOutcome::Opened
        );
        assert_eq!(palette.query(), "");
        assert_eq!(palette.results().len(), entries.len());
    }

    #[test]
    fn chinese_synonyms_reach_the_same_command() {
        let entries = vec![
            CommandEntry::new("bitmap.bg_remove", "去掉背景", &["去背景", "bitmap"]),
            CommandEntry::new("shape.rectangle", "Rectangle", &["矩形", "shape"]),
        ];
        let synonyms = Synonyms::default();

        let by_cutout = search(&entries, "抠图", &synonyms);
        let by_remove = search(&entries, "去背景", &synonyms);
        assert_eq!(by_cutout.len(), 1);
        assert_eq!(by_cutout[0].id, "bitmap.bg_remove");
        assert_eq!(by_cutout[0].rank, MatchRank::Keyword);
        assert_eq!(by_remove, by_cutout);
    }

    #[test]
    fn the_caller_can_extend_the_synonym_table() {
        let mut synonyms = Synonyms::empty();
        assert!(synonyms.is_empty());
        assert!(synonyms.terms("抠图").is_empty());

        let entries = vec![CommandEntry::new("bg", "背景移除", &["去背景"])];
        assert!(search(&entries, "抠图", &synonyms).is_empty());
        assert_eq!(search(&entries, "去背景", &synonyms).len(), 1);

        // One added pair links both ways and reaches the command.
        assert!(synonyms.add("抠图", "去背景"));
        assert_eq!(search(&entries, "抠图", &synonyms).len(), 1);
        assert_eq!(search(&entries, "去背景", &synonyms).len(), 1);

        // Pairs are case-insensitive after trimming and merge transitively.
        assert!(synonyms.add(" Cutout ", "Knockout"));
        assert!(synonyms.add("knockout", "Isolate"));
        assert_eq!(synonyms.terms("CUTOUT").len(), 3);
        assert!(synonyms.add("去背景", "移除背景"));
        assert_eq!(synonyms.terms("抠图").len(), 3);
        assert!(synonyms.add("移除背景", "Cutout"));
        let merged = synonyms.terms("抠图");
        assert_eq!(merged.len(), 6);
        assert!(merged.contains(&"knockout".to_string()));
        assert!(merged.contains(&"isolate".to_string()));

        // Empty, self-linked and over-long terms are refused.
        assert!(!synonyms.add("", "empty"));
        assert!(!synonyms.add("same", "same"));
        let too_long = "x".repeat(MAX_TERM_BYTES + 1);
        assert!(!synonyms.add(&too_long, "valid"));
        assert!(synonyms.terms(&too_long).is_empty());
    }

    #[test]
    fn a_title_and_a_keyword_both_match_case_insensitively() {
        let entries = vec![
            CommandEntry::new("align.left", "Align Left", &["left", "左对齐"]),
            CommandEntry::new("export.png", "Export PNG", &["save image", "导出"]),
        ];
        let synonyms = Synonyms::empty();

        let by_title = search(&entries, "align", &synonyms);
        assert_eq!(by_title.len(), 1);
        assert_eq!(by_title[0].id, "align.left");
        assert_eq!(by_title[0].rank, MatchRank::TitlePrefix);

        let exact = search(&entries, "align left", &synonyms);
        assert_eq!(exact.len(), 1);
        assert_eq!(exact[0].rank, MatchRank::ExactTitle);

        let by_keyword = search(&entries, "SAVE IMAGE", &synonyms);
        assert_eq!(by_keyword.len(), 1);
        assert_eq!(by_keyword[0].id, "export.png");
        assert_eq!(by_keyword[0].rank, MatchRank::Keyword);

        let by_chinese_keyword = search(&entries, "左对齐", &synonyms);
        assert_eq!(by_chinese_keyword.len(), 1);
        assert_eq!(by_chinese_keyword[0].id, "align.left");
        assert_eq!(by_chinese_keyword[0].rank, MatchRank::Keyword);
    }

    #[test]
    fn ranking_is_stable_and_an_empty_query_lists_everything() {
        let entries = vec![
            CommandEntry::new("paste", "Paste", &["clipboard"]),
            CommandEntry::new("copy", "Copy", &["duplicate"]),
            CommandEntry::new("copy_style", "Copy style", &["format"]),
            CommandEntry::new("copy_history", "Recent copy history", &["list"]),
            CommandEntry::new("snapshot", "Snapshot", &["copy"]),
            CommandEntry::new("duplicate", "Duplicate", &["copy"]),
        ];
        let synonyms = Synonyms::empty();

        let hits = search(&entries, "copy", &synonyms);
        let ids: Vec<&str> = hits.iter().map(|hit| hit.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "copy",
                "copy_style",
                "snapshot",
                "duplicate",
                "copy_history"
            ]
        );
        assert_eq!(
            hits.iter().map(|hit| hit.rank).collect::<Vec<_>>(),
            vec![
                MatchRank::ExactTitle,
                MatchRank::TitlePrefix,
                MatchRank::Keyword,
                MatchRank::Keyword,
                MatchRank::TitleContains,
            ]
        );

        // A differently cased query gives the same order.
        assert_eq!(search(&entries, "COPY", &synonyms), hits);

        // The empty query lists every entry in its original order.
        let all = search(&entries, "", &synonyms);
        let all_ids: Vec<&str> = all.iter().map(|hit| hit.id.as_str()).collect();
        assert_eq!(
            all_ids,
            vec![
                "paste",
                "copy",
                "copy_style",
                "copy_history",
                "snapshot",
                "duplicate"
            ]
        );
        assert!(all.iter().all(|hit| hit.rank == MatchRank::All));
        assert_eq!(
            all.iter().map(|hit| hit.index).collect::<Vec<_>>(),
            vec![0, 1, 2, 3, 4, 5]
        );
        assert_eq!(search(&entries, "   ", &synonyms), all);
    }

    #[test]
    fn up_and_down_move_the_selection_and_wrap_around() {
        let entries = sample_entries();
        let synonyms = Synonyms::default();
        let mut palette = Palette::new();

        // Arrow keys do nothing while closed.
        assert_eq!(
            palette.press(PaletteKey::Down, &entries, &synonyms),
            PaletteOutcome::Ignored
        );
        assert_eq!(
            palette.press(PaletteKey::Up, &entries, &synonyms),
            PaletteOutcome::Ignored
        );
        assert_eq!(palette.selected(), 0);

        palette.open(&entries, &synonyms);
        assert_eq!(palette.results().len(), entries.len());
        assert_eq!(palette.selected(), 0);
        assert_eq!(
            palette.press(PaletteKey::Down, &entries, &synonyms),
            PaletteOutcome::Selected(1)
        );
        assert_eq!(palette.selected(), 1);
        assert_eq!(
            palette.press(PaletteKey::Up, &entries, &synonyms),
            PaletteOutcome::Selected(0)
        );
        assert_eq!(
            palette.press(PaletteKey::Up, &entries, &synonyms),
            PaletteOutcome::Selected(entries.len() - 1)
        );
        assert_eq!(palette.selected(), entries.len() - 1);
        assert_eq!(
            palette.press(PaletteKey::Down, &entries, &synonyms),
            PaletteOutcome::Selected(0)
        );
        assert_eq!(palette.selected(), 0);

        // A single match stays selected under both keys.
        palette.set_query("Select all", &entries, &synonyms);
        assert_eq!(palette.results().len(), 1);
        assert_eq!(
            palette.press(PaletteKey::Down, &entries, &synonyms),
            PaletteOutcome::Selected(0)
        );
        assert_eq!(
            palette.press(PaletteKey::Up, &entries, &synonyms),
            PaletteOutcome::Selected(0)
        );
        assert_eq!(palette.selected(), 0);
    }

    #[test]
    fn enter_runs_an_enabled_command_and_refuses_a_disabled_one() {
        let entries = vec![
            CommandEntry::new("view.zoom_fit", "Zoom to Fit", &["适配"]),
            CommandEntry::new("align.left", "Align Left", &["左对齐"])
                .unavailable("Select two or more objects first."),
            CommandEntry::new("shape.delete", "Delete", &["删除"]).unavailable("   "),
        ];
        let synonyms = Synonyms::default();
        let mut palette = Palette::new();

        palette.open(&entries, &synonyms);
        palette.set_query("zoom", &entries, &synonyms);
        assert_eq!(palette.results().len(), 1);
        assert_eq!(
            palette.press(PaletteKey::Enter, &entries, &synonyms),
            PaletteOutcome::Run {
                id: "view.zoom_fit".to_string()
            }
        );
        assert!(!palette.is_open());
        assert_eq!(palette.query(), "");
        assert!(palette.results().is_empty());

        // A command that cannot run reports its reason and changes nothing.
        palette.open(&entries, &synonyms);
        palette.set_query("align", &entries, &synonyms);
        let before = palette.clone();
        assert_eq!(
            palette.press(PaletteKey::Enter, &entries, &synonyms),
            PaletteOutcome::Unavailable {
                id: "align.left".to_string(),
                reason: "Select two or more objects first.".to_string(),
            }
        );
        assert_eq!(palette, before);
        assert!(palette.is_open());
        assert_eq!(palette.query(), "align");

        // A missing or blank reason falls back to the readable default.
        palette.set_query("delete", &entries, &synonyms);
        assert_eq!(
            palette.press(PaletteKey::Enter, &entries, &synonyms),
            PaletteOutcome::Unavailable {
                id: "shape.delete".to_string(),
                reason: DEFAULT_UNAVAILABLE_REASON.to_string(),
            }
        );
        assert!(palette.is_open());
        assert_eq!(palette.query(), "delete");
    }

    #[test]
    fn enter_with_no_match_does_nothing() {
        let entries = sample_entries();
        let synonyms = Synonyms::default();
        let mut palette = Palette::new();
        palette.open(&entries, &synonyms);
        let update = palette.set_query("no such command", &entries, &synonyms);
        assert_eq!(update, QueryUpdate::Stored);
        assert!(palette.results().is_empty());

        let before = palette.clone();
        assert_eq!(
            palette.press(PaletteKey::Enter, &entries, &synonyms),
            PaletteOutcome::Ignored
        );
        assert_eq!(palette, before);
        assert!(palette.is_open());
        assert_eq!(palette.query(), "no such command");
        assert_eq!(palette.selected(), 0);

        // Enter while closed does nothing too.
        palette.close();
        assert_eq!(
            palette.press(PaletteKey::Enter, &entries, &synonyms),
            PaletteOutcome::Ignored
        );
    }

    #[test]
    fn shortcut_conflicts_with_document_shortcuts_are_reported() {
        let document = vec![
            DocumentShortcut::new("Ctrl+K", "Break Apart"),
            DocumentShortcut::new("Ctrl+Shift+P", "Find Functions"),
        ];
        let conflict = shortcut_conflict(PALETTE_SHORTCUT, &document)
            .expect("Ctrl+K is already a document shortcut");
        assert_eq!(conflict.candidate, "Ctrl+K");
        assert_eq!(conflict.document, "Ctrl+K");
        assert_eq!(conflict.action, "Break Apart");

        // Key case and Ctrl versus Cmd do not hide the collision.
        assert!(shortcut_conflict("ctrl+k", &document).is_some());
        assert!(shortcut_conflict("Cmd+K", &document).is_some());

        // Other shortcuts are free, and no document shortcuts means no
        // conflict.
        assert_eq!(shortcut_conflict("Ctrl+Alt+K", &document), None);
        assert_eq!(shortcut_conflict("Ctrl+Shift+K", &document), None);
        assert_eq!(shortcut_conflict("Ctrl+K", &[]), None);
        // Text that names no shortcut is not a conflict.
        assert_eq!(shortcut_conflict("not a shortcut", &document), None);
    }

    #[test]
    fn over_long_queries_are_cut_safely() {
        let entries = vec![CommandEntry::new("copy", "Copy", &["复制"])];
        let synonyms = Synonyms::default();
        let mut palette = Palette::new();
        palette.open(&entries, &synonyms);

        let ascii = "a".repeat(MAX_QUERY_BYTES + 64);
        assert_eq!(
            palette.set_query(&ascii, &entries, &synonyms),
            QueryUpdate::Truncated
        );
        assert_eq!(palette.query().len(), MAX_QUERY_BYTES);
        assert!(palette.results().is_empty());

        // A multi-byte query is cut on a character boundary.
        let chinese = "抠".repeat(MAX_QUERY_BYTES);
        assert_eq!(
            palette.set_query(&chinese, &entries, &synonyms),
            QueryUpdate::Truncated
        );
        assert!(palette.query().len() <= MAX_QUERY_BYTES);
        assert_eq!(palette.query().chars().count(), MAX_QUERY_BYTES / 3);
        assert!(palette.query().chars().all(|c| c == '抠'));

        // Exactly at the cap is stored as given.
        let exact = "b".repeat(MAX_QUERY_BYTES);
        assert_eq!(
            palette.set_query(&exact, &entries, &synonyms),
            QueryUpdate::Stored
        );
        assert_eq!(palette.query(), exact.as_str());

        // The free search function bounds the query the same way.
        assert!(search(&entries, &chinese, &synonyms).is_empty());
        assert!(search(&[], "", &synonyms).is_empty());
        assert!(search(&[], "anything", &synonyms).is_empty());
        let empty_entry = CommandEntry::new("", "", &[]);
        assert!(search(&[empty_entry], "anything", &synonyms).is_empty());
    }
}
