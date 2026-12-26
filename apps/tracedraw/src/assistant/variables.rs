//! Session variables and parameter interpolation (E17).
//!
//! Templates for quick commands, presets and recipes name a few values
//! of the current session with `{name}` placeholders:
//! `{selection}` is how many objects are selected, `{page}` is the page
//! the user is on (counting from 1), `{pages}` is how many pages the
//! drawing has, `{mm}` is a distance in millimetres (3 by default, the
//! move distance of the specification's example) and `{n}` is a general
//! count set by the caller (1 by default).
//!
//! [`Variables::sample`] reads the selection and the pages from the open
//! drawing without changing it; [`Variables::refresh`] samples them
//! again after a selection, page or document switch while keeping the
//! caller's `{mm}` and `{n}`. [`interpolate`] replaces the placeholders
//! in one pass and returns plain text: callers show the result before
//! acting on it, and the text is never evaluated as an expression, a
//! command or a script.
//!
//! Escaping is literal: `{{` writes one `{` and `}}` writes one `}`.
//! An unknown name `{width}`, an empty name `{}`, an unescaped `}` and
//! an unclosed `{` are errors with their own reasons, not guessed or
//! left in place. The template and the returned text have byte limits
//! ([`MAX_TEMPLATE_LEN`] and [`MAX_OUTPUT_LEN`]); over-long input is
//! refused, never silently truncated, so the same template and values
//! always give the same result or the same error.

use crate::app::App;
use crate::assistant::movement::MAX_DISTANCE_MM;

/// The largest template [`interpolate`] accepts, in UTF-8 bytes.
pub const MAX_TEMPLATE_LEN: usize = 2048;

/// The largest interpolated text [`interpolate`] returns, in UTF-8
/// bytes.
pub const MAX_OUTPUT_LEN: usize = 4096;

/// The distance `{mm}` gives when the caller has none: the 3 mm of the
/// specification's example ("move up 3 mm").
pub const DEFAULT_MM: f64 = 3.0;

/// The general count `{n}` gives when the caller has none.
pub const DEFAULT_N: usize = 1;

/// Every placeholder name [`interpolate`] replaces.
pub const NAMES: [&str; 5] = ["selection", "page", "pages", "mm", "n"];

/// The values of the session variables a template may name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Variables {
    /// `{selection}`: how many objects are selected.
    pub selection: usize,
    /// `{page}`: the current page, counting from 1.
    pub page: usize,
    /// `{pages}`: how many pages the drawing has.
    pub pages: usize,
    /// `{mm}`: a distance in millimetres, 3 by default. Negative values
    /// are kept (they reverse a direction); non-finite values and values
    /// past [`MAX_DISTANCE_MM`] are refused when interpolating.
    pub mm: f64,
    /// `{n}`: a general count, 1 by default.
    pub n: usize,
}

impl Default for Variables {
    fn default() -> Self {
        Variables {
            selection: 0,
            page: 1,
            pages: 1,
            mm: DEFAULT_MM,
            n: DEFAULT_N,
        }
    }
}

impl Variables {
    /// Sample the session variables from `app` without changing the
    /// drawing: the selection count, the current page (from 1) and the
    /// page count. `{mm}` and `{n}` keep their defaults.
    pub fn sample(app: &App) -> Self {
        let mut vars = Variables::default();
        vars.refresh(app);
        vars
    }

    /// Sample the selection, the current page and the page count again,
    /// as after a selection change, a page change or a document switch.
    /// The caller's `{mm}` and `{n}` stay as they are.
    pub fn refresh(&mut self, app: &App) {
        self.selection = app.selection.len();
        self.page = app.page_index() + 1;
        self.pages = app.doc().pages.len();
    }

    /// Set `{mm}` to `mm` millimetres.
    pub fn with_mm(mut self, mm: f64) -> Self {
        self.mm = mm;
        self
    }

    /// Set `{n}` to `n`.
    pub fn with_n(mut self, n: usize) -> Self {
        self.n = n;
        self
    }
}

/// Why a template could not be interpolated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VarError {
    /// The template is longer than [`MAX_TEMPLATE_LEN`] bytes.
    TemplateTooLong,
    /// The interpolated text would be longer than [`MAX_OUTPUT_LEN`]
    /// bytes.
    OutputTooLong,
    /// A `{` has no matching `}`. Another `{` before the closing `}`
    /// leaves the first one unclosed.
    UnclosedBrace,
    /// A `}` is not doubled and has no matching `{`.
    UnexpectedClose,
    /// A placeholder is `{}` with no name.
    EmptyName,
    /// A placeholder names a variable that does not exist.
    UnknownVariable(String),
    /// `{mm}` is not a finite distance within [`MAX_DISTANCE_MM`] mm.
    InvalidDistance,
}

impl std::fmt::Display for VarError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VarError::TemplateTooLong => {
                write!(f, "the template is past {MAX_TEMPLATE_LEN} bytes")
            }
            VarError::OutputTooLong => {
                write!(f, "the interpolated text is past {MAX_OUTPUT_LEN} bytes")
            }
            VarError::UnclosedBrace => write!(f, "a `{{` is not closed"),
            VarError::UnexpectedClose => write!(f, "a `}}` is not escaped or opened"),
            VarError::EmptyName => write!(f, "a placeholder has an empty name"),
            VarError::UnknownVariable(name) => write!(f, "unknown variable `{name}`"),
            VarError::InvalidDistance => {
                write!(
                    f,
                    "`{{mm}}` is not a finite distance within {MAX_DISTANCE_MM} mm"
                )
            }
        }
    }
}

impl std::error::Error for VarError {}

/// Replace the `{name}` placeholders in `template` with the values of
/// `vars` and return the text, for showing before anything runs.
///
/// `{{` and `}}` write one literal brace each. Text outside braces,
/// including Chinese and other non-ASCII text, is copied unchanged and
/// split only at ASCII braces. The returned text is data only; nothing
/// in the template or the values is evaluated as an expression, a
/// command or a script.
///
/// # Errors
///
/// - [`VarError::TemplateTooLong`] when `template` is past
///   [`MAX_TEMPLATE_LEN`] bytes;
/// - [`VarError::OutputTooLong`] when the result would be past
///   [`MAX_OUTPUT_LEN`] bytes;
/// - [`VarError::UnclosedBrace`], [`VarError::UnexpectedClose`] and
///   [`VarError::EmptyName`] for malformed braces;
/// - [`VarError::UnknownVariable`] with the placeholder's name when it
///   is not one of [`NAMES`];
/// - [`VarError::InvalidDistance`] when `{mm}` is non-finite or past
///   [`MAX_DISTANCE_MM`].
///
/// Nothing is partially returned: on any error the caller gets no text.
pub fn interpolate(template: &str, vars: &Variables) -> Result<String, VarError> {
    if template.len() > MAX_TEMPLATE_LEN {
        return Err(VarError::TemplateTooLong);
    }
    let bytes = template.as_bytes();
    let mut out = String::new();
    let mut i = 0usize;
    while let Some(&byte) = bytes.get(i) {
        match byte {
            b'{' => {
                if bytes.get(i + 1) == Some(&b'{') {
                    push_text(&mut out, "{")?;
                    i += 2;
                    continue;
                }
                let rest = bytes.get(i + 1..).unwrap_or_default();
                let Some(close) = rest.iter().position(|&b| b == b'}') else {
                    return Err(VarError::UnclosedBrace);
                };
                let end = i + 1 + close;
                let name = template.get(i + 1..end).ok_or(VarError::UnclosedBrace)?;
                if name.contains('{') {
                    return Err(VarError::UnclosedBrace);
                }
                if name.is_empty() {
                    return Err(VarError::EmptyName);
                }
                push_text(&mut out, &value(name, vars)?)?;
                i = end + 1;
            }
            b'}' => {
                if bytes.get(i + 1) == Some(&b'}') {
                    push_text(&mut out, "}")?;
                    i += 2;
                } else {
                    return Err(VarError::UnexpectedClose);
                }
            }
            _ => {
                let start = i;
                while let Some(&b) = bytes.get(i) {
                    if b == b'{' || b == b'}' {
                        break;
                    }
                    i += 1;
                }
                let text = template.get(start..i).ok_or(VarError::UnclosedBrace)?;
                push_text(&mut out, text)?;
            }
        }
    }
    Ok(out)
}

/// Append `text` while the output stays within [`MAX_OUTPUT_LEN`].
fn push_text(out: &mut String, text: &str) -> Result<(), VarError> {
    if text.len() > MAX_OUTPUT_LEN.saturating_sub(out.len()) {
        return Err(VarError::OutputTooLong);
    }
    out.push_str(text);
    Ok(())
}

/// The text of one named placeholder.
fn value(name: &str, vars: &Variables) -> Result<String, VarError> {
    match name {
        "selection" => Ok(vars.selection.to_string()),
        "page" => Ok(vars.page.to_string()),
        "pages" => Ok(vars.pages.to_string()),
        "mm" => distance_text(vars.mm),
        "n" => Ok(vars.n.to_string()),
        _ => Err(VarError::UnknownVariable(name.to_owned())),
    }
}

/// A distance in millimetres as plain decimal text: whole values without
/// a decimal mark, `-0` as `0`, no exponent.
fn distance_text(mm: f64) -> Result<String, VarError> {
    if !mm.is_finite() || mm.abs() > MAX_DISTANCE_MM {
        return Err(VarError::InvalidDistance);
    }
    if mm == 0.0 {
        return Ok("0".to_owned());
    }
    if mm.fract() == 0.0 {
        // Within MAX_DISTANCE_MM, so the whole value fits an i64.
        return Ok((mm as i64).to_string());
    }
    Ok(mm.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::document::ShapeKind;
    use tracedraw_core::geometry::Rect;

    fn rect(app: &mut App) -> tracedraw_core::ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(10.0, 10.0, 40.0, 30.0),
            radius: 0.0,
            corners: None,
        })
        .expect("a rectangle")
    }

    fn all_vars() -> Variables {
        Variables {
            selection: 2,
            page: 3,
            pages: 5,
            mm: 2.5,
            n: 4,
        }
    }

    #[test]
    fn every_session_value_is_replaced_in_one_template() {
        let text = "第 {page}/{pages} 页：把选中的 {selection} 个对象上移 {mm} 毫米，重复 {n} 次";
        assert_eq!(
            interpolate(text, &all_vars()),
            Ok("第 3/5 页：把选中的 2 个对象上移 2.5 毫米，重复 4 次".to_owned())
        );
    }

    #[test]
    fn the_defaults_are_three_millimetres_one_count_and_page_one() {
        let vars = Variables::default();
        assert_eq!(vars.selection, 0);
        assert_eq!((vars.page, vars.pages), (1, 1));
        assert_eq!(vars.mm, DEFAULT_MM);
        assert_eq!(vars.n, DEFAULT_N);
        assert_eq!(interpolate("{{mm}}", &vars), Ok("{mm}".to_owned()));
        assert_eq!(
            interpolate("{selection} {page} {pages} {mm} {n}", &vars),
            Ok("0 1 1 3 1".to_owned())
        );
    }

    #[test]
    fn names_are_case_sensitive_and_unknown_ones_report_their_name() {
        let vars = all_vars();
        for (template, name) in [
            ("{width}", "width"),
            ("{Selection}", "Selection"),
            ("{ page }", " page "),
            ("选中 {选区}", "选区"),
        ] {
            assert_eq!(
                interpolate(template, &vars),
                Err(VarError::UnknownVariable(name.to_owned())),
                "{template}"
            );
        }
        assert_eq!(interpolate("{}", &vars), Err(VarError::EmptyName));
        assert_eq!(interpolate("a {} b", &vars), Err(VarError::EmptyName));
        for name in NAMES {
            let template = format!("{{{name}}}");
            assert!(
                interpolate(&template, &vars).is_ok(),
                "{name} should be known"
            );
        }
    }

    #[test]
    fn doubled_braces_are_literal_and_triples_mix_escape_and_value() {
        let vars = Variables {
            selection: 2,
            mm: 2.5,
            ..all_vars()
        };
        assert_eq!(
            interpolate("{{selection}}", &vars),
            Ok("{selection}".to_owned())
        );
        assert_eq!(interpolate("{{{{}}}}", &vars), Ok("{{}}".to_owned()));
        assert_eq!(interpolate("}} = {mm}", &vars), Ok("} = 2.5".to_owned()));
        assert_eq!(interpolate("{{{selection}}}", &vars), Ok("{2}".to_owned()));
        assert_eq!(
            interpolate("{{n}} 和 {n}", &vars),
            Ok("{n} 和 4".to_owned())
        );
    }

    #[test]
    fn unclosed_and_stray_braces_are_refused() {
        let vars = all_vars();
        for bad in ["{", "上移 {mm", "{a{b}", "{n{mm}}", "a { b"] {
            assert_eq!(
                interpolate(bad, &vars),
                Err(VarError::UnclosedBrace),
                "{bad}"
            );
        }
        for bad in ["}", "a } b", "}}}", "{{}", "{n}}", "}{"] {
            assert_eq!(
                interpolate(bad, &vars),
                Err(VarError::UnexpectedClose),
                "{bad}"
            );
        }
        assert_eq!(interpolate("{{{}", &vars), Err(VarError::EmptyName));
    }

    #[test]
    fn chinese_and_other_multibyte_text_is_copied_whole() {
        let vars = all_vars();
        let text = "标题：{selection} 个对象，单位「毫米」，符号 ✓，距离 {mm} mm，{{备注}}";
        assert_eq!(
            interpolate(text, &vars),
            Ok("标题：2 个对象，单位「毫米」，符号 ✓，距离 2.5 mm，{备注}".to_owned())
        );
    }

    #[test]
    fn interpolation_is_plain_data_and_never_runs_the_text() {
        let vars = Variables { n: 4, ..all_vars() };
        let shown =
            interpolate("$(echo {n}) && rm -rf / ; `{n}` {{n}} {n}", &vars).expect("plain text");
        assert_eq!(shown, "$(echo 4) && rm -rf / ; `4` {n} 4");
    }

    #[test]
    fn distances_are_plain_decimals_and_bad_ones_are_refused() {
        let vars = all_vars();
        for good in [3.0, 2.5, -1.25, 0.0, -0.0, 12.0, 0.125] {
            let text = interpolate("{mm}", &vars.with_mm(good)).expect("a distance");
            assert!(
                text.parse::<f64>().is_ok(),
                "{good} gave unreadable `{text}`"
            );
        }
        assert_eq!(interpolate("{mm}", &vars.with_mm(3.0)), Ok("3".to_owned()));
        assert_eq!(
            interpolate("{mm}", &vars.with_mm(2.5)),
            Ok("2.5".to_owned())
        );
        assert_eq!(
            interpolate("{mm}", &vars.with_mm(-1.25)),
            Ok("-1.25".to_owned())
        );
        assert_eq!(interpolate("{mm}", &vars.with_mm(-0.0)), Ok("0".to_owned()));
        assert_eq!(
            interpolate("{mm}", &vars.with_mm(MAX_DISTANCE_MM)),
            Ok("100000".to_owned())
        );
        assert_eq!(
            interpolate("{mm}", &vars.with_mm(-MAX_DISTANCE_MM)),
            Ok("-100000".to_owned())
        );
        for bad in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            MAX_DISTANCE_MM + 0.5,
            -MAX_DISTANCE_MM - 0.5,
        ] {
            assert_eq!(
                interpolate("{mm}", &vars.with_mm(bad)),
                Err(VarError::InvalidDistance),
                "{bad}"
            );
        }
    }

    #[test]
    fn templates_past_the_template_limit_are_refused_not_truncated() {
        let vars = Variables::default();
        let fit = "a".repeat(MAX_TEMPLATE_LEN);
        assert_eq!(interpolate(&fit, &vars), Ok(fit.clone()));
        let over = "a".repeat(MAX_TEMPLATE_LEN + 1);
        assert_eq!(interpolate(&over, &vars), Err(VarError::TemplateTooLong));
        // Even a malformed template past the limit fails on the length
        // first, without scanning it.
        let malformed = format!("{{{}", "a".repeat(MAX_TEMPLATE_LEN));
        assert_eq!(
            interpolate(&malformed, &vars),
            Err(VarError::TemplateTooLong)
        );
    }

    #[test]
    fn output_past_the_output_limit_is_refused_at_the_exact_boundary() {
        // 8 digits, so 512 copies give exactly 4096 bytes and 513 copies
        // give 4104; both templates are under the template limit.
        let vars = Variables::default().with_n(10_000_000);
        let fit = "{n}".repeat(512);
        assert_eq!(fit.len(), 1536);
        let out = interpolate(&fit, &vars).expect("exactly at the limit");
        assert_eq!(out.len(), MAX_OUTPUT_LEN);
        assert_eq!(out, "10000000".repeat(512));

        let over = "{n}".repeat(513);
        assert_eq!(over.len(), 1539);
        assert_eq!(interpolate(&over, &vars), Err(VarError::OutputTooLong));
    }

    #[test]
    fn sampling_reads_the_drawing_without_editing_it() {
        let mut app = App::headless();
        let revision = app.engine.revision();
        let pages = app.doc().pages.clone();
        let vars = Variables::sample(&app);
        assert_eq!(vars.selection, 0);
        assert_eq!(vars.page, app.page_index() + 1);
        assert_eq!(vars.pages, app.doc().pages.len());
        assert_eq!(vars.mm, DEFAULT_MM);
        assert_eq!(vars.n, DEFAULT_N);
        assert_eq!(app.engine.revision(), revision, "sampling is read-only");
        assert_eq!(app.doc().pages, pages, "sampling leaves the pages alone");
    }

    #[test]
    fn refresh_follows_selection_page_and_document_switches() {
        let mut app = App::headless();
        let a = rect(&mut app);
        app.select(vec![a]);
        let mut vars = Variables::sample(&app).with_mm(2.5).with_n(4);
        assert_eq!(vars.selection, 1);
        assert_eq!(
            interpolate("{selection} {mm} {n}", &vars),
            Ok("1 2.5 4".to_owned())
        );

        let b = rect(&mut app);
        app.select(vec![a, b]);
        vars.refresh(&app);
        assert_eq!(vars.selection, 2);
        assert_eq!(
            interpolate("{selection} {mm} {n}", &vars),
            Ok("2 2.5 4".to_owned())
        );
        assert_eq!(vars.mm, 2.5, "refresh keeps the chosen distance");
        assert_eq!(vars.n, 4, "refresh keeps the chosen count");

        app.add_page();
        app.goto_page(0);
        vars.refresh(&app);
        assert_eq!(vars.selection, 0);
        assert_eq!(vars.page, 1);
        let two_pages = app.doc().pages.len();
        assert!(two_pages >= 2, "the drawing has a second page");
        assert_eq!(vars.pages, two_pages);

        app.goto_page(1);
        vars.refresh(&app);
        assert_eq!((vars.page, vars.pages), (2, two_pages));
        let shown = format!("2/{two_pages}");
        assert_eq!(interpolate("{page}/{pages}", &vars), Ok(shown));

        // Another document: the sampled values follow the active one,
        // while the caller's distance and count stay.
        app.new_document();
        vars.refresh(&app);
        assert_eq!(vars.selection, 0);
        assert_eq!(vars.page, app.page_index() + 1);
        assert_eq!(vars.pages, app.doc().pages.len());
        assert_eq!(vars.mm, 2.5);
        assert_eq!(vars.n, 4);

        // Back to the first document: its pages and page position come
        // back with it.
        app.switch_document(0);
        vars.refresh(&app);
        assert_eq!(vars.pages, two_pages);
        assert_eq!(vars.page, app.page_index() + 1);
    }

    #[test]
    fn errors_explain_themselves_in_english() {
        assert_eq!(
            VarError::UnknownVariable("width".to_owned()).to_string(),
            "unknown variable `width`"
        );
        assert_eq!(
            VarError::TemplateTooLong.to_string(),
            "the template is past 2048 bytes"
        );
        assert_eq!(
            VarError::OutputTooLong.to_string(),
            "the interpolated text is past 4096 bytes"
        );
        assert_eq!(VarError::UnclosedBrace.to_string(), "a `{` is not closed");
        assert_eq!(
            VarError::UnexpectedClose.to_string(),
            "a `}` is not escaped or opened"
        );
        assert_eq!(
            VarError::EmptyName.to_string(),
            "a placeholder has an empty name"
        );
        assert_eq!(
            VarError::InvalidDistance.to_string(),
            "`{mm}` is not a finite distance within 100000 mm"
        );
    }
}
