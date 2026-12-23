//! Equations pasted from an equation editor (#5573): the MathML or the
//! backslash-syntax source it puts on the clipboard becomes a formula
//! object (Object > Insert > Formula), drawn as curves at the text size
//! and editable again in the Formula dialog. An option, off at first.

#[cfg(not(test))]
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether pasted equations become formulas (the option, read by the
/// clipboard code off the interface's thread).
#[cfg(not(test))]
static ON: AtomicBool = AtomicBool::new(false);

// The tests run side by side: each thread keeps its own setting.
#[cfg(test)]
thread_local! {
    static ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Follow the option.
pub fn set_enabled(on: bool) {
    #[cfg(not(test))]
    ON.store(on, Ordering::Relaxed);
    #[cfg(test)]
    ON.with(|c| c.set(on));
}

pub fn enabled() -> bool {
    #[cfg(not(test))]
    return ON.load(Ordering::Relaxed);
    #[cfg(test)]
    ON.with(|c| c.get())
}

/// The formula source of clipboard text that holds an equation: MathML
/// (`<math>...</math>`, with or without a namespace prefix), or the
/// backslash syntax between `$...$`, `$$...$$`, `\[...\]` or `\(...\)`.
/// `None` for other text.
pub fn formula_source(text: &str) -> Option<String> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    if looks_like_mathml(t) {
        return mathml_to_source(t).filter(|s| !s.trim().is_empty());
    }
    let inner = [("$$", "$$"), ("\\[", "\\]"), ("\\(", "\\)"), ("$", "$")]
        .iter()
        .find_map(|(a, b)| {
            let rest = t.strip_prefix(a)?.strip_suffix(b)?;
            (!rest.trim().is_empty()).then_some(rest)
        })?;
    // Plain prices ("$5 and $6") are not equations: the source must hold
    // a command, a script or a brace.
    let mathy = inner.contains('\\') || inner.contains('^') || inner.contains('_') || inner.contains('{');
    (mathy && !inner.contains('$')).then(|| inner.trim().to_string())
}

fn looks_like_mathml(t: &str) -> bool {
    let start = t.trim_start_matches('\u{feff}');
    let lower = start.get(..start.len().min(400)).unwrap_or(start).to_ascii_lowercase();
    lower.contains("<math") || lower.contains(":math")
}

/// MathML made into the formula syntax. The annotation in the backslash
/// syntax that some editors add beside the MathML wins when there is one.
pub fn mathml_to_source(xml: &str) -> Option<String> {
    // The XML declaration and anything before the root element.
    let start = xml.find('<')?;
    let doc = roxmltree::Document::parse(&xml[start..]).ok()?;
    let root = doc.root_element();
    let math = if local(&root) == "math" {
        root
    } else {
        root.descendants().find(|n| n.is_element() && local(n) == "math")?
    };
    if let Some(tex) = math.descendants().find(|n| {
        n.is_element()
            && local(n) == "annotation"
            && n.attribute("encoding").is_some_and(|e| {
                let e = e.to_ascii_lowercase();
                e.contains("tex")
            })
    }) {
        let t = tex.text().unwrap_or("").trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    }
    let mut out = String::new();
    row(&math, &mut out);
    Some(tidy(&out))
}

fn local<'a>(n: &roxmltree::Node<'a, '_>) -> &'a str {
    n.tag_name().name()
}

fn kids<'a, 'i>(n: &roxmltree::Node<'a, 'i>) -> Vec<roxmltree::Node<'a, 'i>> {
    n.children().filter(|c| c.is_element()).collect()
}

/// Every child of `n` one after another.
fn row(n: &roxmltree::Node, out: &mut String) {
    for k in kids(n) {
        node(&k, out);
    }
}

/// `n` as one group: in braces unless it is one sign.
fn group(n: Option<&roxmltree::Node>, out: &mut String) {
    let mut s = String::new();
    if let Some(n) = n {
        node(n, &mut s);
    }
    let s = s.trim();
    out.push('{');
    out.push_str(s);
    out.push('}');
}

fn node(n: &roxmltree::Node, out: &mut String) {
    let k = kids(n);
    match local(n) {
        "mi" => {
            let t = text_of(n);
            let normal = n.attribute("mathvariant") == Some("normal");
            let bold = n.attribute("mathvariant").is_some_and(|v| v.contains("bold"));
            let count = t.chars().count();
            if count > 1 && FUNCTIONS.contains(&t.as_str()) {
                out.push('\\');
                out.push_str(&t);
                out.push(' ');
            } else if bold {
                out.push_str(&format!("\\mathbf{{{}}}", escape(&t)));
            } else if count > 1 || (normal && t.chars().all(|c| c.is_ascii_alphabetic())) {
                out.push_str(&format!("\\mathrm{{{}}}", escape(&t)));
            } else {
                out.push_str(&sign(&t));
            }
        }
        "mn" => out.push_str(&escape(&text_of(n))),
        "mo" => {
            let t = text_of(n);
            out.push_str(&sign(&t));
        }
        "mtext" | "ms" => {
            let t = text_of(n);
            if !t.trim().is_empty() {
                out.push_str(&format!("\\text{{{}}}", escape(&t)));
            } else if !t.is_empty() {
                out.push_str("\\ ");
            }
        }
        "mspace" => out.push_str("\\,"),
        "mfrac" => {
            out.push_str("\\frac");
            group(k.first(), out);
            group(k.get(1), out);
        }
        "msqrt" => {
            out.push_str("\\sqrt{");
            row(n, out);
            out.push('}');
        }
        "mroot" => {
            out.push_str("\\sqrt[");
            if let Some(i) = k.get(1) {
                node(i, out);
            }
            out.push(']');
            group(k.first(), out);
        }
        "msup" => {
            group(k.first(), out);
            out.push('^');
            group(k.get(1), out);
        }
        "msub" => {
            group(k.first(), out);
            out.push('_');
            group(k.get(1), out);
        }
        "msubsup" => {
            group(k.first(), out);
            out.push('_');
            group(k.get(1), out);
            out.push('^');
            group(k.get(2), out);
        }
        "munder" | "mover" | "munderover" => {
            let name = local(n);
            let base = k.first();
            let accent = (name == "mover")
                .then(|| k.get(1).map(text_of))
                .flatten()
                .and_then(|a| accent_command(a.trim()));
            if let (Some(cmd), Some(b)) = (accent, base) {
                out.push_str(cmd);
                group(Some(b), out);
                return;
            }
            // A big operator or anything else: limits as scripts.
            if let Some(b) = base {
                let mut s = String::new();
                node(b, &mut s);
                if s.trim_start().starts_with('\\') && !s.contains('{') {
                    out.push_str(s.trim());
                } else {
                    out.push('{');
                    out.push_str(s.trim());
                    out.push('}');
                }
            }
            match name {
                "munder" => {
                    out.push('_');
                    group(k.get(1), out);
                }
                "mover" => {
                    out.push('^');
                    group(k.get(1), out);
                }
                _ => {
                    out.push('_');
                    group(k.get(1), out);
                    out.push('^');
                    group(k.get(2), out);
                }
            }
        }
        "mfenced" => {
            let open = n.attribute("open").unwrap_or("(");
            let close = n.attribute("close").unwrap_or(")");
            let sep = n.attribute("separators").unwrap_or(",");
            out.push_str("\\left");
            out.push_str(&delimiter(open));
            for (i, c) in k.iter().enumerate() {
                if i > 0 {
                    let s = sep.chars().nth(i - 1).or_else(|| sep.chars().last()).unwrap_or(',');
                    out.push(s);
                }
                node(c, out);
            }
            out.push_str("\\right");
            out.push_str(&delimiter(close));
        }
        "mtable" => {
            let rows: Vec<String> = k
                .iter()
                .map(|r| {
                    let cells: Vec<String> = kids(r)
                        .iter()
                        .filter(|c| local(c) != "mlabeledtr")
                        .map(|c| {
                            let mut s = String::new();
                            node(c, &mut s);
                            s.trim().to_string()
                        })
                        .collect();
                    cells.join("\\quad ")
                })
                .collect();
            out.push_str(&rows.join(" \\\\ "));
        }
        "mtr" | "mlabeledtr" | "mtd" => row(n, out),
        "menclose" => {
            if n.attribute("notation").is_some_and(|v| v.contains("top")) {
                out.push_str("\\overline{");
                row(n, out);
                out.push('}');
            } else {
                row(n, out);
            }
        }
        "mphantom" | "annotation" | "annotation-xml" | "none" | "mprescripts" => {}
        "semantics" => {
            if let Some(first) = k.first() {
                node(first, out);
            }
        }
        // mrow, mstyle, mpadded, merror, math and the rest: their children.
        _ => row(n, out),
    }
}

fn text_of(n: &roxmltree::Node) -> String {
    let t: String = n
        .descendants()
        .filter(|d| d.is_text())
        .filter_map(|d| d.text())
        .collect();
    t.trim().to_string()
}

/// Functions written upright that the formula syntax names.
const FUNCTIONS: &[&str] = &[
    "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh",
    "tanh", "log", "ln", "lg", "exp", "lim", "max", "min", "sup", "inf", "det", "deg", "dim",
    "gcd", "arg", "ker", "hom", "Pr",
];

/// One operator or identifier: big operators and the signs the syntax
/// treats specially by their command, other characters as they are.
fn sign(t: &str) -> String {
    let cmd = match t {
        "∑" => "\\sum ",
        "∏" => "\\prod ",
        "∐" => "\\coprod ",
        "⋃" => "\\bigcup ",
        "⋂" => "\\bigcap ",
        "∫" => "\\int ",
        "∬" => "\\iint ",
        "∭" => "\\iiint ",
        "∮" => "\\oint ",
        "\u{2061}" | "\u{2062}" | "\u{2063}" | "\u{2064}" => "",
        "{" => "\\{",
        "}" => "\\}",
        _ => return escape(t),
    };
    cmd.to_string()
}

fn delimiter(d: &str) -> String {
    match d {
        "" => ".".into(),
        "{" => "\\{".into(),
        "}" => "\\}".into(),
        other => other.to_string(),
    }
}

fn accent_command(a: &str) -> Option<&'static str> {
    Some(match a {
        "¯" | "‾" | "\u{0304}" | "\u{0305}" | "_" => "\\overline",
        "^" | "ˆ" | "\u{0302}" => "\\hat",
        "~" | "˜" | "\u{0303}" => "\\tilde",
        "→" | "\u{20d7}" => "\\vec",
        "˙" | "\u{0307}" => "\\dot",
        "¨" | "\u{0308}" => "\\ddot",
        _ => return None,
    })
}

/// Characters the syntax reads as commands, escaped.
fn escape(t: &str) -> String {
    let mut s = String::new();
    for c in t.chars() {
        match c {
            '{' | '}' | '%' | '$' | '&' | '#' | '_' => {
                s.push('\\');
                s.push(c);
            }
            '\\' => s.push_str("\\backslash "),
            _ => s.push(c),
        }
    }
    s
}

/// One space where several came together.
fn tidy(s: &str) -> String {
    let mut out = String::new();
    let mut space = false;
    for c in s.chars() {
        if c == ' ' {
            if !space {
                out.push(c);
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mathml_of_the_quadratic_formula_becomes_the_syntax() {
        let xml = r#"<?xml version="1.0"?>
<math xmlns="http://www.w3.org/1998/Math/MathML" display="block">
 <mi>x</mi><mo>=</mo>
 <mfrac>
  <mrow><mo>-</mo><mi>b</mi><mo>±</mo>
   <msqrt><msup><mi>b</mi><mn>2</mn></msup><mo>-</mo><mn>4</mn><mi>a</mi><mi>c</mi></msqrt>
  </mrow>
  <mrow><mn>2</mn><mi>a</mi></mrow>
 </mfrac>
</math>"#;
        let s = formula_source(xml).expect("an equation");
        assert_eq!(s, r"x=\frac{-b±\sqrt{{b}^{2}-4ac}}{2a}");
        let laid = crate::formula::layout(&crate::formula::FormulaSpec {
            source: s,
            ..Default::default()
        });
        assert!(laid.unknown.is_empty(), "{:?}", laid.unknown);
        assert!(!laid.path.elements().is_empty());
    }

    /// A prefixed namespace (as editors copy it), a sum with limits, a
    /// function name, fences and an accent.
    #[test]
    fn prefixed_mathml_with_limits_fences_and_accents() {
        let xml = r#"<mml:math xmlns:mml="http://www.w3.org/1998/Math/MathML">
<mml:munderover><mml:mo>∑</mml:mo><mml:mrow><mml:mi>i</mml:mi><mml:mo>=</mml:mo><mml:mn>1</mml:mn></mml:mrow><mml:mi>n</mml:mi></mml:munderover>
<mml:mi>sin</mml:mi><mml:mfenced><mml:mi>x</mml:mi><mml:mi>y</mml:mi></mml:mfenced>
<mml:mover accent="true"><mml:mi>v</mml:mi><mml:mo>→</mml:mo></mml:mover>
<mml:mroot><mml:mi>z</mml:mi><mml:mn>3</mml:mn></mml:mroot>
</mml:math>"#;
        let s = formula_source(xml).expect("an equation");
        assert!(s.starts_with(r"\sum_{i=1}^{n}"), "{s}");
        assert!(s.contains(r"\sin "), "{s}");
        assert!(s.contains(r"\left(x,y\right)"), "{s}");
        assert!(s.contains(r"\vec{v}"), "{s}");
        assert!(s.contains(r"\sqrt[3]{z}"), "{s}");
        let laid = crate::formula::layout(&crate::formula::FormulaSpec {
            source: s,
            ..Default::default()
        });
        assert!(laid.unknown.is_empty(), "{:?}", laid.unknown);
    }

    /// #5573: with the option on, MathML on the clipboard (with the
    /// picture an editor puts beside it) pastes as one formula object at
    /// the text size; with it off, as text, as before.
    #[test]
    fn pasted_mathml_makes_a_formula_object_with_the_option_on() {
        use crate::app::App;
        use crate::clipboard::ClipboardContent;
        let xml = "<math><msup><mi>x</mi><mn>2</mn></msup></math>";
        let paste = |on: bool| -> tracedraw_core::Shape {
            let mut app = App::headless();
            app.settings.paste_equations = on;
            set_enabled(on);
            app.text_size_pt = 18.0;
            app.paste_from(ClipboardContent {
                text: Some(xml.into()),
                image: Some(image::RgbaImage::new(4, 4)),
                ..Default::default()
            });
            app.doc().find_shape(app.selection[0]).expect("pasted").clone()
        };
        let s = paste(true);
        let spec = crate::formula::FormulaSpec::of_shape(&s).expect("a formula");
        assert_eq!(spec.source, "{x}^{2}");
        assert_eq!(spec.size_pt, 18.0);
        assert!(matches!(s.kind, tracedraw_core::ShapeKind::Path { .. }));
        let s = paste(false);
        assert!(crate::formula::FormulaSpec::of_shape(&s).is_none());
        set_enabled(false);
    }

    #[test]
    fn a_tex_annotation_wins_and_delimited_tex_is_taken() {
        let xml = r#"<math><semantics><mi>x</mi><annotation encoding="application/x-tex">x^{2}+1</annotation></semantics></math>"#;
        assert_eq!(formula_source(xml).as_deref(), Some("x^{2}+1"));
        assert_eq!(formula_source(r"$\frac{1}{2}$").as_deref(), Some(r"\frac{1}{2}"));
        assert_eq!(formula_source(r"\[ a^2 + b^2 = c^2 \]").as_deref(), Some("a^2 + b^2 = c^2"));
        assert_eq!(formula_source("$5 and $6"), None);
        assert_eq!(formula_source("plain words"), None);
        assert_eq!(formula_source("$x$"), None, "no command, script or brace");
    }
}
