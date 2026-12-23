//! User interface strings. `tr("menu.file.open")` returns the string in
//! the active language, falling back to English, then to the key itself.
//!
//! Language files are flat `key = "value"` tables in `lang/` (a TOML
//! subset) embedded at build time, so the binary stays self-contained.
//! The browser build embeds English only and fetches another language's
//! file from the page's `lang/` folder when it is chosen (English shows
//! until it arrives), which keeps the module smaller.

use std::collections::{HashMap, HashSet};
use std::sync::{OnceLock, RwLock};

/// Languages shipped with the app, in display order.
pub const LANGUAGES: [(&str, &str); 24] = [
    ("en", "English"),
    ("zh-CN", "中文（简体）"),
    ("hi", "हिन्दी"),
    ("es", "Español"),
    ("fr", "Français"),
    ("ar", "العربية"),
    ("bn", "বাংলা"),
    ("ru", "Русский"),
    ("pt-BR", "Português (Brasil)"),
    ("id", "Bahasa Indonesia"),
    ("de", "Deutsch"),
    ("ja", "日本語"),
    ("zh-TW", "中文（繁體）"),
    ("it", "Italiano"),
    ("nl", "Nederlands"),
    ("pl", "Polski"),
    ("tr", "Türkçe"),
    ("cs", "Čeština"),
    ("lo", "ພາສາລາວ"),
    ("vi", "Tiếng Việt"),
    ("eo", "Esperanto"),
    ("uk", "Українська"),
    ("ko", "한국어"),
    ("hu", "Magyar"),
];

/// The language files built into the program: all of them on the
/// desktop.
#[cfg(not(target_arch = "wasm32"))]
const FILES: [(&str, &str); 24] = [
    ("en", include_str!("../lang/en.toml")),
    ("zh-CN", include_str!("../lang/zh-CN.toml")),
    ("hi", include_str!("../lang/hi.toml")),
    ("es", include_str!("../lang/es.toml")),
    ("fr", include_str!("../lang/fr.toml")),
    ("ar", include_str!("../lang/ar.toml")),
    ("bn", include_str!("../lang/bn.toml")),
    ("ru", include_str!("../lang/ru.toml")),
    ("pt-BR", include_str!("../lang/pt-BR.toml")),
    ("id", include_str!("../lang/id.toml")),
    ("de", include_str!("../lang/de.toml")),
    ("ja", include_str!("../lang/ja.toml")),
    ("zh-TW", include_str!("../lang/zh-TW.toml")),
    ("it", include_str!("../lang/it.toml")),
    ("nl", include_str!("../lang/nl.toml")),
    ("pl", include_str!("../lang/pl.toml")),
    ("tr", include_str!("../lang/tr.toml")),
    ("cs", include_str!("../lang/cs.toml")),
    ("lo", include_str!("../lang/lo.toml")),
    ("vi", include_str!("../lang/vi.toml")),
    ("eo", include_str!("../lang/eo.toml")),
    ("uk", include_str!("../lang/uk.toml")),
    ("ko", include_str!("../lang/ko.toml")),
    ("hu", include_str!("../lang/hu.toml")),
];

/// The browser build embeds English only; the other languages are
/// fetched from the page (`lang/<code>.toml`, see [`file_url`]).
#[cfg(target_arch = "wasm32")]
const FILES: [(&str, &str); 1] = [("en", include_str!("../lang/en.toml"))];

/// The built-in file of a language.
fn builtin(code: &str) -> Option<&'static str> {
    FILES.iter().find(|(c, _)| *c == code).map(|(_, s)| *s)
}

/// `key` in the language `code` when its file is built in (every one on
/// the desktop), else in the interface's language; "" is the
/// interface's (a calendar's month names, #4662).
pub fn tr_in(code: &str, key: &str) -> String {
    if code.is_empty() || code == language() {
        return tr(key);
    }
    static TABLES: std::sync::OnceLock<std::sync::Mutex<HashMap<String, HashMap<String, String>>>> =
        std::sync::OnceLock::new();
    let Some(src) = builtin(code) else {
        return tr(key);
    };
    let found = TABLES
        .get_or_init(Default::default)
        .lock()
        .ok()
        .and_then(|mut t| t.entry(code.to_string()).or_insert_with(|| parse(src)).get(key).cloned());
    found.unwrap_or_else(|| tr(key))
}

/// Where the browser build fetches a language's file from, relative to
/// the page; `None` for English (always built in) and unknown codes.
pub fn file_url(code: &str) -> Option<String> {
    LANGUAGES
        .iter()
        .any(|(c, _)| *c == code && *c != "en")
        .then(|| format!("lang/{code}.toml"))
}

struct State {
    /// The chosen language.
    code: String,
    /// The language `table` holds: `code`, or English while the chosen
    /// language's file is on its way (browser) or the code is unknown.
    shown: String,
    table: HashMap<String, String>,
    english: HashMap<String, String>,
    /// Languages fetched by the browser build, kept to switch back.
    fetched: HashMap<String, HashMap<String, String>>,
    /// Languages whose file is being fetched.
    pending: HashSet<String>,
    /// The shown language's table before the user's own terms.
    raw: HashMap<String, String>,
    /// The user's own interface terms (Options > Global > General > My
    /// interface terms): each text and the words it shows as instead.
    terms: Vec<(String, String)>,
}

impl State {
    fn new(english: HashMap<String, String>) -> Self {
        let mut st = State {
            code: "en".into(),
            shown: "en".into(),
            table: english.clone(),
            english,
            fetched: HashMap::new(),
            pending: HashSet::new(),
            raw: HashMap::new(),
            terms: Vec::new(),
        };
        st.raw = st.english.clone();
        st
    }

    /// The shown table: the language's own with the user's terms put in.
    fn refresh(&mut self) {
        if self.terms.is_empty() {
            self.table = self.raw.clone();
            return;
        }
        self.table = self
            .raw
            .iter()
            .map(|(k, v)| {
                let v = apply_terms(v, &self.terms).unwrap_or_else(|| v.clone());
                (k.clone(), v)
            })
            .collect();
    }

    /// Make `code` the language, from its built-in file or one fetched
    /// before; otherwise English shows and the file to fetch is returned
    /// (once: not while it is already on its way).
    fn choose(&mut self, code: &str, builtin: Option<&str>) -> Option<String> {
        self.code = code.to_string();
        let table = match builtin {
            Some(src) => Some(parse(src)),
            None => self.fetched.get(code).cloned(),
        };
        if let Some(table) = table {
            self.raw = table;
            self.refresh();
            self.shown = code.to_string();
            return None;
        }
        self.raw = self.english.clone();
        self.refresh();
        self.shown = "en".into();
        let url = file_url(code)?;
        self.pending.insert(code.to_string()).then_some(url)
    }

    /// A fetched language file arrived (`None`: the fetch failed, and
    /// choosing the language again tries again). Returns whether the
    /// interface changed language.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    fn arrived(&mut self, code: &str, src: Option<&str>) -> Result<bool, String> {
        self.pending.remove(code);
        let src = src.ok_or_else(|| format!("could not fetch {code}"))?;
        let table = parse(src);
        // A server's error page is not a language file.
        if !table.contains_key("menu.file") {
            return Err(format!("{code} is not a language file"));
        }
        let shown = self.code == code;
        if shown {
            self.raw = table.clone();
            self.refresh();
            self.shown = code.to_string();
        }
        self.fetched.insert(code.to_string(), table);
        Ok(shown)
    }
}

fn state() -> &'static RwLock<State> {
    static STATE: OnceLock<RwLock<State>> = OnceLock::new();
    STATE.get_or_init(|| RwLock::new(State::new(parse(FILES[0].1))))
}

/// Parse the flat `key = "value"` format. Lines starting with `#` and
/// blank lines are ignored; values support `\"`, `\\` and `\n`.
pub fn parse(src: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in src.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let Some((key, rest)) = line.split_once('=') else {
            continue;
        };
        let rest = rest.trim();
        let Some(body) = rest.strip_prefix('"') else {
            continue;
        };
        let mut value = String::new();
        let mut chars = body.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => match chars.next() {
                    Some('n') => value.push('\n'),
                    Some('"') => value.push('"'),
                    Some('\\') => value.push('\\'),
                    Some(o) => {
                        value.push('\\');
                        value.push(o);
                    }
                    None => {}
                },
                '"' => break,
                o => value.push(o),
            }
        }
        map.insert(key.trim().to_string(), value);
    }
    map
}

/// The user's own interface terms (#5517): each pair is a word or a
/// phrase as the interface shows it and the text to show instead, kept
/// in the settings of this computer only. A pair replaces whole words
/// (a term inside a longer word stays), and a term written in small
/// letters also replaces it where it starts with a capital, which then
/// keeps its capital. Pairs with an empty first text are skipped; an
/// empty list leaves every text as the language file has it.
pub fn set_terms(terms: &[(String, String)]) {
    let terms: Vec<(String, String)> = terms
        .iter()
        .filter(|(from, _)| !from.trim().is_empty())
        .map(|(from, to)| (from.trim().to_string(), to.trim().to_string()))
        .collect();
    if let Ok(mut st) = state().write() {
        if st.terms != terms {
            st.terms = terms;
            st.refresh();
        }
    }
}

/// `text` with the user's terms put in, `None` when no term is in it.
pub fn apply_terms(text: &str, terms: &[(String, String)]) -> Option<String> {
    let mut out: Option<String> = None;
    for (from, to) in terms {
        if from.is_empty() {
            continue;
        }
        let current = out.as_deref().unwrap_or(text);
        let mut forms = vec![(from.clone(), to.clone())];
        let cap = |s: &str| {
            let mut c = s.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect::<String>(),
                None => String::new(),
            }
        };
        let from_cap = cap(from);
        if from_cap != *from {
            forms.push((from_cap, cap(to)));
        }
        let mut changed = None;
        for (f, t) in &forms {
            let base = changed.as_deref().unwrap_or(current);
            if let Some(r) = replace_words(base, f, t) {
                changed = Some(r);
            }
        }
        if changed.is_some() {
            out = changed;
        }
    }
    out
}

/// `text` with every whole-word `from` turned into `to`, `None` when it
/// has none.
fn replace_words(text: &str, from: &str, to: &str) -> Option<String> {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut out = String::with_capacity(text.len());
    let mut rest = 0;
    let mut found = false;
    let mut start = 0;
    while let Some(i) = text[start..].find(from) {
        let at = start + i;
        let end = at + from.len();
        let before = text[..at].chars().next_back();
        let after = text[end..].chars().next();
        // A `{placeholder}` is filled in later and stays as it is.
        let placeholder = before == Some('{') && after == Some('}');
        if !word(before) && !word(after) && !placeholder {
            out.push_str(&text[rest..at]);
            out.push_str(to);
            rest = end;
            found = true;
        }
        start = end;
    }
    if !found {
        return None;
    }
    out.push_str(&text[rest..]);
    Some(out)
}

/// Switch the active language; unknown codes fall back to English. In
/// the browser a language not fetched yet shows in English until its
/// file arrives ([`language_arrived`]).
pub fn set_language(code: &str) {
    let fetch = match state().write() {
        Ok(mut st) => st.choose(code, builtin(code)),
        Err(_) => None,
    };
    if let Some(url) = fetch {
        fetch_file(code, url);
    }
}

#[cfg(target_arch = "wasm32")]
fn fetch_file(code: &str, url: String) {
    crate::web::fetch_language(code.to_string(), url);
}

/// The desktop has every language built in.
#[cfg(not(target_arch = "wasm32"))]
fn fetch_file(code: &str, url: String) {
    log::warn!("language {code} is not built in ({url})");
}

/// A language file the browser build fetched (`None`: the fetch failed;
/// English stays). Returns whether the interface changed language, so
/// the caller asks for a frame.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn language_arrived(code: &str, src: Option<&str>) -> bool {
    let Ok(mut st) = state().write() else {
        return false;
    };
    st.arrived(code, src).unwrap_or_else(|e| {
        log::warn!("interface language: {e}; English stays");
        false
    })
}

/// Every key of the English table.
pub fn english_keys() -> Vec<String> {
    state()
        .read()
        .map(|s| s.english.keys().cloned().collect())
        .unwrap_or_default()
}

pub fn language() -> String {
    state().read().map(|s| s.code.clone()).unwrap_or_default()
}

/// Right-to-left languages flip the docker side and text alignment
/// (once the language shows: English while its file is on its way).
pub fn is_rtl() -> bool {
    state().read().map(|s| s.shown == "ar").unwrap_or(false)
}

#[cfg(test)]
thread_local! {
    /// A language for this thread only, so that a test can lay the
    /// interface out in another language without changing it for the
    /// tests running beside it.
    static THREAD_TABLE: std::cell::RefCell<Option<HashMap<String, String>>> =
        const { std::cell::RefCell::new(None) };
}

/// Run `f` with `code` as the language of this thread only (tests).
#[cfg(test)]
pub fn with_thread_language<R>(code: &str, f: impl FnOnce() -> R) -> R {
    let src = builtin(code).unwrap_or(FILES[0].1);
    let before = THREAD_TABLE.with(|t| t.replace(Some(parse(src))));
    let out = f();
    THREAD_TABLE.with(|t| *t.borrow_mut() = before);
    out
}

thread_local! {
    /// The keys translated on this thread while [`recording`] runs.
    static RECORDED: std::cell::RefCell<Option<Vec<String>>> =
        const { std::cell::RefCell::new(None) };
}

/// Run `f` and return, with its result, every key it translated, in
/// order (Help > Search Commands learns the Options pages' settings this
/// way, `options::settings_index`).
pub fn recording<R>(f: impl FnOnce() -> R) -> (R, Vec<String>) {
    let before = RECORDED.with(|r| r.replace(Some(Vec::new())));
    let out = f();
    let keys = RECORDED.with(|r| r.replace(before)).unwrap_or_default();
    (out, keys)
}

/// Translate a key.
pub fn tr(key: &str) -> String {
    RECORDED.with(|r| {
        if let Ok(mut r) = r.try_borrow_mut() {
            if let Some(keys) = r.as_mut() {
                keys.push(key.to_string());
            }
        }
    });
    #[cfg(test)]
    if let Some(v) = THREAD_TABLE.with(|t| t.borrow().as_ref().and_then(|m| m.get(key).cloned())) {
        return v;
    }
    if let Ok(st) = state().read() {
        if let Some(v) = st.table.get(key) {
            return v.clone();
        }
        if let Some(v) = st.english.get(key) {
            return v.clone();
        }
    }
    log::debug!("missing i18n key {key}");
    key.rsplit('.').next().unwrap_or(key).to_string()
}

/// Translate a built-in drawing history label at display time. The
/// engine keeps the same labels for undo, redo and its other callers.
pub(crate) fn history_label(label: &str) -> String {
    let key = match label {
        "Add to Group" => "menu.object.add_to_group",
        "Align" => "docker.align",
        "Behind" => "menu.object.behind",
        "Break Apart" => "menu.object.break_apart",
        "Break Apart Keeping Holes" => "menu.object.break_apart_keep_holes",
        "Break Link to Style" => "docker.break_style_link",
        "Clear Effect" => "menu.object.clear_effect",
        "Close Curve" => "context.node_close",
        "Color Management" => "menu.tools.color_management",
        "Color Styles" => "docker.color_styles",
        "Combine" => "menu.object.combine",
        "Comments" => "docker.comments",
        "Convert Colors" => "convert_colors.title",
        "Convert To Bitmap" | "Convert to Bitmap" => "dialog.convert_to_bitmap",
        "Convert To Curves" | "Convert to Curves" => "menu.object.convert_to_curves",
        "Copy Effect" => "menu.object.copy_effect",
        "Create Object" => "coords.create",
        "Crop Bitmap" => "menu.bitmaps.crop_bitmap",
        "Cut" => "menu.edit.cut",
        "Default Properties" => "defaults.title",
        "Delete" => "menu.edit.delete",
        "Delete Layer" => "docker.delete_layer",
        "Delete Master Page" => "pages.master_delete",
        "Delete Page" => "dialog.delete_page",
        "Distribute" => "menu.object.distribute",
        "Document Palette" => "palette.section_document",
        "Drop Shadow" => "tool.drop_shadow",
        "Duplicate" => "menu.edit.duplicate",
        "Duplicate Page" => "dialog.duplicate_page",
        "Edit Effect" => "docker.edit_effect",
        "Edit Symbol" => "menu.object.symbol_edit",
        "Edit Text" => "menu.text.edit_text",
        "Effect" => "fx_panel.effect",
        "Effects" => "docker.effects",
        "Extract Contents" => "clip.extract",
        "Extract Selected Contents" => "menu.object.clip_frame_extract_selected",
        "Fill" => "docker.fill",
        "Fill Winding" => "docker.fill_winding",
        "Fills and Outlines" => "replace_color.in_all",
        "Fit Objects to Path" => "menu.object.fit_objects_to_path",
        "Fit Text to Path" => "menu.text.fit_text_to_path",
        "Group" => "menu.object.group",
        "Guidelines" => "docker.guidelines",
        "Hide Object" => "menu.object.hide_object",
        "Hyperlink" => "docker.hyperlink",
        "Import" => "menu.file.import",
        "In Front Of" => "menu.object.in_front_of",
        "Insert Page" => "dialog.insert_page",
        "Join Nodes" => "context.node_join",
        "Link Text Content" => "menu.text.link_content",
        "Lock Layer" => "docker.lock_layer",
        "Lock Object" => "menu.object.lock_object",
        "Mirror" => "dialog.mirror",
        "Move" => "pixel.tool.move",
        "Move to Layer" => "docker.move_to_layer",
        "Move to Page" => "docker.move_to_page",
        "New Desktop Layer" => "docker.new_desktop_layer",
        "New Layer" => "docker.new_layer",
        "New Master Layer" => "docker.new_master_layer_short",
        "New Master Page" => "pages.master_new",
        "New Range Layer" => "docker.new_range_layer",
        "New Symbol" => "docker.new_symbol",
        "Object Data" => "docker.object_data",
        "Object Styles" => "docker.object_styles",
        "Opacity Mask" => "menu.object.clip_frame_opacity_mask",
        "Order" => "menu.object.order",
        "Outline" => "docker.outline",
        "Overprint" => "menu.object.overprint",
        "Page Background" => "menu.layout.page_background",
        "Paste" => "menu.edit.paste",
        "Paste in View" => "menu.edit.paste_in_view",
        "Paste Special" => "dialog.paste_special",
        "Place Inside Frame" => "menu.object.clip_frame_place_inside",
        "QR Code" => "qr.section",
        "Recolor" => "recolor.title",
        "Rename Layer" => "dialog.rename_layer",
        "Rename Object" => "dialog.rename_object",
        "Rename Page" => "dialog.rename_page",
        "Replace Symbol" => "dialog.symbol_merge_title",
        "Reverse Order" => "menu.object.reverse_order",
        "Rotate" => "menu.object.tf_rotate",
        "Scale" => "toolbar.scale",
        "Select Same" => "docker.select_same",
        "Show Guidelines" => "options.show_guidelines",
        "Skew" => "menu.object.tf_skew",
        "Spot Inks" => "docker.spot_inks",
        "Stretch Zones" => "stretch_zones.title",
        "Swap Colors" => "docker.swap_colors",
        "Time Tracker" => "tracker.title",
        "Trace Bitmap" => "toolbar.trace_bitmap",
        "Transform" => "menu.effects.transform",
        "Transparency" => "docker.transparency",
        "Trim" => "menu.object.trim",
        "Ungroup" => "menu.object.group_ungroup",
        "Unlink Text Content" => "menu.text.unlink_content",
        "Unlock Object" => "menu.object.unlock_object",
        "Weld" => "menu.object.weld",
        "Wrap Paragraph Text" => "context.wrap_paragraph_text",
        "Wrap Style" => "context.wrap_style",
        _ => return label.to_owned(),
    };
    let mut translated = tr(key);
    let end = translated
        .trim_end_matches("...")
        .trim_end_matches('…')
        .trim_end()
        .len();
    translated.truncate(end);
    translated
}

/// The English text of `key`, whatever the interface language (Find
/// Functions finds a command by its English name too, #4574).
pub fn english(key: &str) -> Option<String> {
    state().read().ok().and_then(|st| st.english.get(key).cloned())
}

/// Whether the English table has `key` (generated keys, optional texts).
pub fn has_english(key: &str) -> bool {
    state()
        .read()
        .map(|st| st.english.contains_key(key))
        .unwrap_or(false)
}

/// Translate with `{name}` placeholders replaced.
pub fn trf(key: &str, args: &[(&str, &str)]) -> String {
    let mut s = tr(key);
    for (k, v) in args {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

/// The saved language that means "follow the system's language": the
/// user picked System language in Options. An empty saved language means
/// no language was ever picked: the installer's choice, then the system's.
pub const SYSTEM: &str = "system";

/// The supported language with this code, compared without case.
pub fn supported(code: &str) -> Option<&'static str> {
    LANGUAGES
        .iter()
        .map(|(c, _)| *c)
        .find(|c| c.eq_ignore_ascii_case(code.trim()))
}

/// The interface language for one locale name: a POSIX locale
/// (`pt_BR.UTF-8`, `sr_RS@latin`), a BCP 47 tag (`zh-Hant-HK`, `pt-PT`)
/// or a bare language (`de`). The closest supported language: the same
/// language in another region (Portuguese of Portugal reads Brazilian
/// Portuguese), Chinese by its script or region (Hant, TW, HK, MO:
/// Traditional; otherwise Simplified). `None` for `C`, `POSIX`, an empty
/// name or a language TraceDraw does not have.
pub fn match_locale(locale: &str) -> Option<&'static str> {
    // Drop the encoding and the modifier, then split into subtags.
    let name = locale.trim();
    let name = name.split(['.', '@']).next().unwrap_or("");
    let lower = name.to_ascii_lowercase().replace('_', "-");
    let mut parts = lower.split('-').filter(|p| !p.is_empty());
    let lang = parts.next()?;
    let rest: Vec<&str> = parts.collect();
    match lang {
        "c" | "posix" => None,
        "zh" => {
            let traditional = rest
                .iter()
                .any(|p| matches!(*p, "hant" | "tw" | "hk" | "mo"));
            let simplified = rest.contains(&"hans");
            Some(if traditional && !simplified {
                "zh-TW"
            } else {
                "zh-CN"
            })
        }
        // The older code of Indonesian, still sent by some systems.
        "in" => Some("id"),
        _ => LANGUAGES.iter().map(|(c, _)| *c).find(|c| {
            c.split('-')
                .next()
                .is_some_and(|base| base.eq_ignore_ascii_case(lang))
        }),
    }
}

/// The first of the system's languages, in its order of preference,
/// that TraceDraw has.
pub fn best_language<S: AsRef<str>>(locales: &[S]) -> Option<&'static str> {
    locales.iter().find_map(|l| match_locale(l.as_ref()))
}

/// The interface language for a Windows language identifier (LANGID,
/// as `GetUserDefaultUILanguage` gives it). The installer has the same
/// table in Pascal (`AppLanguageForLangId` in
/// `packaging/windows/tracedraw.iss`); a test keeps the two equal.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn language_for_langid(id: u16) -> Option<&'static str> {
    let primary = id & 0x3ff;
    Some(match primary {
        0x09 => "en",
        0x04 => match id {
            // Taiwan, Hong Kong, Macau and the neutral Traditional.
            0x0404 | 0x0c04 | 0x1404 | 0x7c04 => "zh-TW",
            _ => "zh-CN",
        },
        0x39 => "hi",
        0x0a => "es",
        0x0c => "fr",
        0x01 => "ar",
        0x45 => "bn",
        0x19 => "ru",
        0x16 => "pt-BR",
        0x21 => "id",
        0x07 => "de",
        0x11 => "ja",
        0x10 => "it",
        0x13 => "nl",
        0x15 => "pl",
        0x1f => "tr",
        0x05 => "cs",
        0x54 => "lo",
        0x2a => "vi",
        0x22 => "uk",
        0x12 => "ko",
        0x0e => "hu",
        _ => return None,
    })
}

/// The language the Windows installer recorded: [`SYSTEM`] when the
/// user left System language, else one of our codes. `None` for nothing
/// recorded or a value this version does not know.
pub fn installer_choice(value: &str) -> Option<&'static str> {
    let v = value.trim();
    if v.eq_ignore_ascii_case(SYSTEM) {
        return Some(SYSTEM);
    }
    supported(v)
}

/// The interface language at start. The language picked in Options
/// (`saved`, a supported code) always wins; [`SYSTEM`] follows the
/// system. Nothing picked (an empty or unknown `saved`): the installer's
/// choice (`installer`, as recorded), then the system's languages
/// (`system`, in order of preference), then English.
pub fn startup_language<S: AsRef<str>>(
    saved: &str,
    installer: Option<&str>,
    system: &[S],
) -> &'static str {
    let from_system = || best_language(system).unwrap_or("en");
    if saved.trim().eq_ignore_ascii_case(SYSTEM) {
        return from_system();
    }
    if let Some(code) = supported(saved) {
        return code;
    }
    match installer.and_then(installer_choice) {
        Some(SYSTEM) | None => from_system(),
        Some(code) => code,
    }
}

/// [`startup_language`] with the installer's choice and the system's
/// languages read from this machine.
pub fn startup_language_here(saved: &str) -> &'static str {
    if supported(saved).is_some() {
        return startup_language::<&str>(saved, None, &[]);
    }
    let installer = crate::system_locale::installer_language();
    let system = crate::system_locale::preferred_languages();
    let lang = startup_language(saved, installer.as_deref(), &system);
    log::info!(
        "interface language {lang} (saved {saved:?}, installer {installer:?}, system {system:?})"
    );
    lang
}

/// The language the system prefers, as one of ours (English if none).
pub fn system_language() -> &'static str {
    best_language(&crate::system_locale::preferred_languages()).unwrap_or("en")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_labels_use_the_active_interface_language() {
        with_thread_language("pt-BR", || {
            for (label, expected) in [
                ("Transform", "Transformar"),
                ("Order", "Ordem"),
                ("Fill", "Preenchimento"),
                ("Paste", "Colar"),
                ("Delete", "Excluir"),
                ("Ungroup", "Desagrupar"),
                ("Trace Bitmap", "Vetorizar bitmap"),
                ("Object Data", "Dados do objeto"),
                ("Create Object", "Criar objeto"),
                ("Import", "Importar"),
            ] {
                assert_eq!(history_label(label), expected);
            }
            assert_eq!(
                history_label("Custom history action"),
                "Custom history action"
            );
        });
        with_thread_language("en", || {
            assert_eq!(history_label("Transform"), "Transform");
        });
    }

    #[test]
    fn the_same_history_step_is_translated_on_both_stacks() {
        use tracedraw_core::geometry::{Rect, Size};
        use tracedraw_core::{Command, Document, Engine, Shape, ShapeKind};

        let document = Document::new("History", Size::new(100.0, 100.0));
        let layer = document.pages[0].layers[0].id;
        let mut engine = Engine::new(document);
        let shape = Shape::new(
            engine.new_shape_id(),
            ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            },
        );
        engine
            .run(&Command::AddShape { layer, shape })
            .expect("add shape");
        with_thread_language("pt-BR", || {
            let (undo, redo) = engine.history_labels();
            assert_eq!(undo, ["Create Object"]);
            assert!(redo.is_empty());
            assert_eq!(
                undo.into_iter().map(history_label).collect::<Vec<_>>(),
                ["Criar objeto"]
            );
            engine.undo().expect("undo creation");
            let (undo, redo) = engine.history_labels();
            assert!(undo.is_empty());
            assert_eq!(redo, ["Create Object"]);
            assert_eq!(
                redo.into_iter().map(history_label).collect::<Vec<_>>(),
                ["Criar objeto"]
            );
        });
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn own_terms_replace_whole_words_and_keep_capitals() {
        let t = pairs(&[("contorno", "traço")]);
        assert_eq!(
            apply_terms("Cor do contorno", &t).as_deref(),
            Some("Cor do traço")
        );
        assert_eq!(apply_terms("Contorno", &t).as_deref(), Some("Traço"));
        // A term inside a longer word stays.
        assert_eq!(apply_terms("contornos", &t), None);
        // Placeholders are left for trf to fill in.
        let t = pairs(&[("name", "label")]);
        assert_eq!(
            apply_terms("Rename {name} to name", &t).as_deref(),
            Some("Rename {name} to label")
        );
        assert_eq!(apply_terms("no term here", &[]), None);
    }

    #[test]
    fn own_terms_change_the_shown_table_and_go_away_when_cleared() {
        let pt = builtin("pt-BR").expect("Portuguese is embedded on desktop");
        let mut st = State::new(parse(FILES[0].1));
        st.choose("pt-BR", Some(pt));
        let before = st.table.get("menu.file").cloned().unwrap_or_default();
        st.terms = pairs(&[(before.as_str(), "Meus arquivos")]);
        st.refresh();
        assert_eq!(
            st.table.get("menu.file").map(String::as_str),
            Some("Meus arquivos")
        );
        // The language file itself is untouched; choosing it again keeps
        // the user's terms.
        st.choose("pt-BR", Some(pt));
        assert_eq!(
            st.table.get("menu.file").map(String::as_str),
            Some("Meus arquivos")
        );
        st.terms.clear();
        st.refresh();
        assert_eq!(st.table.get("menu.file"), Some(&before));
    }

    #[test]
    fn ukrainian_is_selected_by_locale_installer_and_saved_choice() {
        for locale in ["uk", "uk-UA", "uk_UA.UTF-8", "UK-ua", "uk-UA@euro"] {
            assert_eq!(match_locale(locale), Some("uk"), "{locale}");
        }
        assert_eq!(match_locale("ukr"), None);
        assert_eq!(language_for_langid(0x0422), Some("uk"));
        assert_eq!(installer_choice(" UK "), Some("uk"));
        assert_eq!(startup_language("uk", Some("en"), &["en-US"]), "uk");
        assert_eq!(startup_language("", Some("uk"), &["en-US"]), "uk");
        assert_eq!(startup_language("system", Some("en"), &["uk-UA"]), "uk");
        assert_eq!(startup_language("", None, &["uk_UA.UTF-8"]), "uk");
    }

    #[test]
    fn ukrainian_desktop_and_browser_use_the_same_strings() {
        let uk = builtin("uk").expect("Ukrainian is embedded on desktop");
        let mut st = State::new(parse(FILES[0].1));
        assert_eq!(st.choose("uk", Some(uk)), None);
        assert_eq!(st.shown, "uk");
        assert_eq!(st.table.get("menu.file").map(String::as_str), Some("Файл"));

        // Exercise the browser's fetch path without changing global state.
        let mut browser = State::new(parse(FILES[0].1));
        assert_eq!(browser.choose("uk", None).as_deref(), Some("lang/uk.toml"));
        assert_eq!(browser.shown, "en");
        assert_eq!(browser.arrived("uk", Some(uk)), Ok(true));
        assert_eq!(browser.table, st.table);
        with_thread_language("uk", || {
            assert_eq!(trf("doc.page_n", &[("n", "2")]), "Сторінка 2");
            assert_eq!(trf("doc.untitled_n", &[("n", "3")]), "Без назви-3");
            assert_eq!(
                trf("status.n_objects_selected", &[("n", "5")]),
                "Вибрано об'єктів: 5"
            );
        });
    }

    #[test]
    fn ukrainian_keeps_every_format_placeholder() {
        fn placeholders(text: &str) -> Vec<&str> {
            let mut names: Vec<_> = text
                .split('{')
                .skip(1)
                .filter_map(|part| part.split_once('}').map(|(name, _)| name))
                .collect();
            names.sort_unstable();
            names
        }
        let en = parse(FILES[0].1);
        let uk = parse(builtin("uk").expect("Ukrainian"));
        for (key, english) in &en {
            let translated = uk.get(key).unwrap_or_else(|| panic!("missing {key}"));
            assert!(!translated.trim().is_empty(), "empty {key}");
            assert_eq!(placeholders(english), placeholders(translated), "{key}");
        }
    }

    fn language_for_locale(locale: &str) -> &'static str {
        match_locale(locale).unwrap_or("en")
    }

    #[test]
    fn locales_choose_the_interface_language() {
        assert_eq!(language_for_locale("zh_TW.UTF-8"), "zh-TW");
        // Korean (#5895): the POSIX and BCP 47 forms.
        assert_eq!(language_for_locale("ko_KR.UTF-8"), "ko");
        assert_eq!(match_locale("ko-KR"), Some("ko"));
        assert_eq!(match_locale("ko"), Some("ko"));
        // Hungarian (#6098).
        assert_eq!(language_for_locale("hu_HU.UTF-8"), "hu");
        assert_eq!(match_locale("hu-HU"), Some("hu"));
        assert_eq!(language_for_locale("zh_HK.UTF-8"), "zh-TW");
        assert_eq!(language_for_locale("zh_CN.UTF-8"), "zh-CN");
        assert_eq!(language_for_locale("zh_SG"), "zh-CN");
        assert_eq!(language_for_locale("cs_CZ.UTF-8"), "cs");
        assert_eq!(language_for_locale("nl_BE"), "nl");
        assert_eq!(language_for_locale("it_IT"), "it");
        assert_eq!(language_for_locale("pl_PL"), "pl");
        assert_eq!(language_for_locale("tr_TR.UTF-8"), "tr");
        assert_eq!(language_for_locale("pt_BR.UTF-8"), "pt-BR");
        assert_eq!(language_for_locale("sv_SE"), "en");
        assert_eq!(language_for_locale(""), "en");
        assert_eq!(language_for_locale("lo_LA.UTF-8"), "lo");
        assert_eq!(language_for_locale("vi_VN.UTF-8"), "vi");
        assert_eq!(language_for_locale("eo.UTF-8"), "eo");
    }

    #[test]
    fn locales_match_the_closest_supported_language() {
        // Another region of a shipped language.
        assert_eq!(match_locale("pt-PT"), Some("pt-BR"));
        assert_eq!(match_locale("pt_PT.UTF-8"), Some("pt-BR"));
        assert_eq!(match_locale("es-MX"), Some("es"));
        assert_eq!(match_locale("fr-CA"), Some("fr"));
        assert_eq!(match_locale("de-CH"), Some("de"));
        assert_eq!(match_locale("en-GB"), Some("en"));
        // Chinese by script, then region.
        assert_eq!(match_locale("zh-Hant"), Some("zh-TW"));
        assert_eq!(match_locale("zh-Hant-HK"), Some("zh-TW"));
        assert_eq!(match_locale("zh-Hans-HK"), Some("zh-CN"));
        assert_eq!(match_locale("zh-Hans"), Some("zh-CN"));
        assert_eq!(match_locale("zh-MO"), Some("zh-TW"));
        assert_eq!(match_locale("zh"), Some("zh-CN"));
        assert_eq!(match_locale("lo"), Some("lo"));
        assert_eq!(match_locale("lo-LA"), Some("lo"));
        assert_eq!(match_locale("vi"), Some("vi"));
        assert_eq!(match_locale("vi-VN"), Some("vi"));
        assert_eq!(match_locale("eo"), Some("eo"));
        assert_eq!(match_locale("eo-001"), Some("eo"));
        // Codes compared whole, not by their first letters.
        assert_eq!(match_locale("arn-CL"), None);
        assert_eq!(match_locale("ido"), None);
        assert_eq!(match_locale("in_ID"), Some("id"));
        assert_eq!(match_locale("sr_RS@latin"), None);
        assert_eq!(match_locale("C"), None);
        assert_eq!(match_locale("POSIX"), None);
        assert_eq!(match_locale("C.UTF-8"), None);
        assert_eq!(match_locale("  "), None);
        // The first shipped language of a list of preferences.
        assert_eq!(best_language(&["sv-SE", "nb", "de-AT"]), Some("de"));
        assert_eq!(best_language(&["sv-SE"]), None);
        assert_eq!(best_language::<&str>(&[]), None);
    }

    #[test]
    fn windows_language_ids_map_to_our_codes() {
        assert_eq!(language_for_langid(0x0409), Some("en"));
        assert_eq!(language_for_langid(0x0809), Some("en"));
        assert_eq!(language_for_langid(0x0416), Some("pt-BR"));
        assert_eq!(language_for_langid(0x0816), Some("pt-BR"));
        assert_eq!(language_for_langid(0x0404), Some("zh-TW"));
        assert_eq!(language_for_langid(0x0c04), Some("zh-TW"));
        assert_eq!(language_for_langid(0x1404), Some("zh-TW"));
        assert_eq!(language_for_langid(0x0804), Some("zh-CN"));
        assert_eq!(language_for_langid(0x1004), Some("zh-CN"));
        assert_eq!(language_for_langid(0x0407), Some("de"));
        assert_eq!(language_for_langid(0x0c0a), Some("es"));
        assert_eq!(language_for_langid(0x0405), Some("cs"));
        assert_eq!(language_for_langid(0x041d), None); // Swedish
        assert_eq!(language_for_langid(0x0454), Some("lo"));
        assert_eq!(language_for_langid(0x042a), Some("vi"));
        assert_eq!(language_for_langid(0x0412), Some("ko"));
        assert_eq!(language_for_langid(0x040e), Some("hu"));
        // Every shipped language has an id, but Esperanto, which Windows
        // has none for (it is picked in Options instead).
        for (code, _) in LANGUAGES.iter().filter(|(c, _)| *c != "eo") {
            assert!(
                (0..0x8000u16).any(|id| language_for_langid(id) == Some(*code)),
                "{code}"
            );
        }
    }

    /// The installer's Pascal table (`AppLanguageForLangId`) gives the
    /// same code as `language_for_langid` for every language id, and its
    /// list of languages to pick from is ours.
    #[test]
    fn the_installer_maps_languages_as_the_app_does() {
        let iss = include_str!("../../../packaging/windows/tracedraw.iss");
        let mut primaries = Vec::new();
        for line in iss.lines() {
            let line = line.trim();
            // `$09: Result := 'en';`
            let Some((id, rest)) = line.split_once(": Result := '") else {
                continue;
            };
            let Some(id) = id.strip_prefix('$') else {
                continue;
            };
            let id = u16::from_str_radix(id, 16).expect("hex id");
            let code = rest.trim_end_matches("';");
            if id <= 0x3ff {
                // A primary language, in another region than the first.
                assert_eq!(language_for_langid(0x0800 | id), Some(code), "{id:#x}");
                primaries.push(id);
            } else {
                assert_eq!(language_for_langid(id), Some(code), "{id:#x}");
            }
        }
        assert_eq!(
            primaries.len(),
            LANGUAGES.len() - 2,
            "one per language, Chinese and Esperanto (no Windows id) apart"
        );
        // The choices of the installer's page: every code, in our order.
        let codes: Vec<&str> = iss
            .lines()
            .filter_map(|l| l.trim().strip_prefix("AddAppLanguage('"))
            .filter_map(|l| l.split('\'').next())
            .collect();
        let ours: Vec<&str> = LANGUAGES.iter().map(|(c, _)| *c).collect();
        assert_eq!(codes, ours);
    }

    #[test]
    fn the_installer_value_is_a_code_or_system() {
        assert_eq!(installer_choice("system"), Some(SYSTEM));
        assert_eq!(installer_choice("System"), Some(SYSTEM));
        assert_eq!(installer_choice("pt-BR"), Some("pt-BR"));
        assert_eq!(installer_choice("pt-br"), Some("pt-BR"));
        assert_eq!(installer_choice(" de "), Some("de"));
        assert_eq!(installer_choice("klingon"), None);
        assert_eq!(installer_choice(""), None);
    }

    /// Picked in Options > installer > system > English.
    #[test]
    fn the_start_language_follows_the_precedence() {
        let system = ["sv-SE", "fr-FR"];
        // A language picked in Options always wins.
        assert_eq!(startup_language("de", Some("ja"), &system), "de");
        assert_eq!(startup_language("zh-TW", Some("system"), &system), "zh-TW");
        assert_eq!(startup_language("lo", Some("en"), &system), "lo");
        // An English that was picked (or saved by an older version) stays.
        assert_eq!(startup_language("en", Some("ja"), &system), "en");
        // System language picked in Options: the system, not the installer.
        assert_eq!(startup_language("system", Some("ja"), &system), "fr");
        assert_eq!(startup_language("system", None, &["sv"]), "en");
        // Nothing picked: the installer's language.
        assert_eq!(startup_language("", Some("ja"), &system), "ja");
        // The installer left at System language: the system's.
        assert_eq!(startup_language("", Some("system"), &system), "fr");
        // No installer (zip, Linux, macOS, Store), or a value we do not
        // know: the system's.
        assert_eq!(startup_language("", None, &system), "fr");
        assert_eq!(startup_language("", Some("xx"), &system), "fr");
        assert_eq!(startup_language("", None, &["pt-PT"]), "pt-BR");
        // An unknown saved language counts as none picked.
        assert_eq!(startup_language("sv", Some("it"), &system), "it");
        // Nothing at all: English.
        assert_eq!(startup_language::<&str>("", None, &[]), "en");
    }

    #[test]
    fn parses_escapes_and_comments() {
        let m = parse("# c\na.b = \"x \\\"y\\\" \\n z\"\nbad\n");
        assert_eq!(m.get("a.b").map(String::as_str), Some("x \"y\" \n z"));
        assert_eq!(m.len(), 1);
    }

    #[test]
    fn every_language_covers_english_keys() {
        let en = parse(FILES[0].1);
        assert!(en.len() > 100);
        for (code, src) in FILES.iter().skip(1) {
            let t = parse(src);
            let missing: Vec<_> = en.keys().filter(|k| !t.contains_key(*k)).collect();
            assert!(missing.is_empty(), "{code} is missing {missing:?}");
        }
    }

    /// The desktop keeps every language built in, in the order of the
    /// language list.
    #[test]
    fn the_desktop_builds_every_language_in() {
        assert_eq!(FILES.len(), LANGUAGES.len());
        for ((file, _), (code, _)) in FILES.iter().zip(LANGUAGES.iter()) {
            assert_eq!(file, code);
            assert!(builtin(code).is_some(), "{code}");
        }
    }

    #[test]
    fn the_browser_fetches_every_language_but_english() {
        assert_eq!(file_url("en"), None);
        assert_eq!(file_url("zz"), None);
        assert_eq!(file_url("pt-BR").as_deref(), Some("lang/pt-BR.toml"));
        for (code, _) in LANGUAGES.iter().skip(1) {
            let url = file_url(code).expect("a file to fetch");
            let path = format!("{}/{url}", env!("CARGO_MANIFEST_DIR"));
            assert!(std::path::Path::new(&path).is_file(), "{path}");
        }
    }

    /// The browser build: English shows until the chosen language's file
    /// arrives, then the interface switches; the file is asked for once.
    #[test]
    fn a_fetched_language_shows_english_until_it_arrives() {
        let de = builtin("de").expect("German");
        let mut st = State::new(parse(FILES[0].1));
        assert_eq!(st.choose("de", None).as_deref(), Some("lang/de.toml"));
        assert_eq!(st.code, "de");
        assert_eq!(st.shown, "en");
        assert_eq!(st.table.get("menu.file").map(String::as_str), Some("File"));
        // Chosen again while on its way: not asked for twice.
        assert_eq!(st.choose("de", None), None);
        assert_eq!(st.arrived("de", Some(de)), Ok(true));
        assert_eq!(st.shown, "de");
        assert_eq!(st.table, parse(de));
        // Back to English and to German again: no new fetch.
        assert_eq!(st.choose("en", builtin("en")), None);
        assert_eq!(st.shown, "en");
        assert_eq!(st.choose("de", None), None);
        assert_eq!(st.table, parse(de));
    }

    /// A file that arrives after another language was chosen is kept for
    /// later and does not change the interface.
    #[test]
    fn a_late_language_file_is_kept_but_not_shown() {
        let fr = builtin("fr").expect("French");
        let mut st = State::new(parse(FILES[0].1));
        assert!(st.choose("fr", None).is_some());
        assert_eq!(st.choose("it", None).as_deref(), Some("lang/it.toml"));
        assert_eq!(st.arrived("fr", Some(fr)), Ok(false));
        assert_eq!(st.shown, "en");
        assert_eq!(st.choose("fr", None), None);
        assert_eq!(st.shown, "fr");
    }

    /// A missing or broken language file leaves the interface in English,
    /// and choosing the language again asks for the file again.
    #[test]
    fn a_missing_language_falls_back_to_english() {
        let mut st = State::new(parse(FILES[0].1));
        assert!(st.choose("ja", None).is_some());
        assert!(st.arrived("ja", None).is_err());
        assert_eq!((st.code.as_str(), st.shown.as_str()), ("ja", "en"));
        assert_eq!(st.table.get("menu.file").map(String::as_str), Some("File"));
        assert!(st.choose("ja", None).is_some());
        let page = "<!doctype html>\n<meta charset=\"utf-8\">\n<title>404</title>";
        assert!(st.arrived("ja", Some(page)).is_err());
        assert_eq!(st.shown, "en");
        assert!(st.choose("ja", None).is_some());
        // Unknown codes have nothing to fetch.
        assert_eq!(st.choose("zz", None), None);
        assert_eq!(st.shown, "en");
    }

    #[test]
    fn fallback_to_english_then_key() {
        set_language("zz");
        assert_eq!(tr("menu.file"), "File");
        assert_eq!(tr("no.such.key"), "key");
    }
}
