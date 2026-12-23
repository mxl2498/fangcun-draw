//! Cells copied in a spreadsheet app, pasted with their look (#5600):
//! besides the plain cells, a spreadsheet puts the copy on the clipboard
//! as an HTML table, each cell with its background, its text's font,
//! size, colour, weight and slant, its alignment, the columns' widths and
//! the merged cells. The paste reads that table, so the table made on the
//! page looks like the cells copied, not only holds their text.
//!
//! The reader is small and forgiving: spreadsheet HTML is rarely
//! well-formed (unquoted attributes, unclosed cells), styles come inline
//! and from classes in a `<style>` block, and anything it does not know
//! is left out.

use std::collections::HashMap;
use tracedraw_core::document::{Table, TextAlign, TextSpan, VerticalAlign};
use tracedraw_core::style::Fill;
use tracedraw_core::Color;

/// One cell of the copied table, as its HTML gives it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HtmlCell {
    pub text: String,
    pub col_span: u32,
    pub row_span: u32,
    pub background: Option<Color>,
    pub color: Option<Color>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: bool,
    pub font: Option<String>,
    pub size_pt: Option<f64>,
    pub align: Option<TextAlign>,
    pub valign: Option<VerticalAlign>,
    /// The cell's own width, in points, when it gives one.
    pub width_pt: Option<f64>,
}

/// The copied table: its rows of cells and the widths its columns ask
/// for (points), and each row's height when given.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HtmlTable {
    pub rows: Vec<Vec<HtmlCell>>,
    pub col_widths_pt: Vec<Option<f64>>,
    pub row_heights_pt: Vec<Option<f64>>,
}

/// A CSS length in points: "48pt", "64px", "1.5cm", "12mm", "1in", or a
/// bare number (pixels, as HTML width attributes are).
fn length_pt(v: &str) -> Option<f64> {
    let v = v.trim().trim_matches(|c| c == '"' || c == '\'');
    let num_end = v
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .unwrap_or(v.len());
    let n: f64 = v[..num_end].parse().ok()?;
    let unit = v[num_end..].trim().to_ascii_lowercase();
    let pt = match unit.as_str() {
        "pt" => n,
        "" | "px" => n * 0.75,
        "cm" => n * 72.0 / 2.54,
        "mm" => n * 72.0 / 25.4,
        "in" => n * 72.0,
        "em" => n * 12.0,
        _ => return None,
    };
    (pt.is_finite() && pt > 0.0).then_some(pt)
}

/// A CSS colour: "#rgb", "#rrggbb", "rgb(r, g, b)", or a common name.
pub fn css_color(v: &str) -> Option<Color> {
    let v = v.trim().trim_matches(|c| c == '"' || c == '\'').to_ascii_lowercase();
    // The first word, or a whole "rgb( … )" with its spaces.
    let v = match (v.starts_with("rgb"), v.find(')')) {
        (true, Some(close)) => &v[..=close],
        _ => v.split_whitespace().next().unwrap_or(""),
    };
    if let Some(h) = v.strip_prefix('#') {
        let h: String = if h.len() == 3 {
            h.chars().flat_map(|c| [c, c]).collect()
        } else {
            h.to_string()
        };
        if h.len() == 6 {
            let n = u32::from_str_radix(&h, 16).ok()?;
            return Some(Color::rgb8((n >> 16) as u8, (n >> 8) as u8, n as u8));
        }
        return None;
    }
    if let Some(inner) = v.strip_prefix("rgb(").or_else(|| v.strip_prefix("rgba(")) {
        let parts: Vec<u8> = inner
            .trim_end_matches(')')
            .split(',')
            .take(3)
            .filter_map(|p| p.trim().parse::<f32>().ok())
            .map(|p| p.clamp(0.0, 255.0) as u8)
            .collect();
        return (parts.len() == 3).then(|| Color::rgb8(parts[0], parts[1], parts[2]));
    }
    let named = match v {
        "black" | "windowtext" => (0, 0, 0),
        "white" | "window" => (255, 255, 255),
        "red" => (255, 0, 0),
        "lime" => (0, 255, 0),
        "green" => (0, 128, 0),
        "blue" => (0, 0, 255),
        "yellow" => (255, 255, 0),
        "aqua" | "cyan" => (0, 255, 255),
        "fuchsia" | "magenta" => (255, 0, 255),
        "silver" => (192, 192, 192),
        "gray" | "grey" => (128, 128, 128),
        "maroon" => (128, 0, 0),
        "olive" => (128, 128, 0),
        "navy" => (0, 0, 128),
        "purple" => (128, 0, 128),
        "teal" => (0, 128, 128),
        "orange" => (255, 165, 0),
        _ => return None,
    };
    Some(Color::rgb8(named.0, named.1, named.2))
}

/// `name: value; ...` pairs, names lower case.
fn declarations(css: &str) -> Vec<(String, String)> {
    css.split(';')
        .filter_map(|d| {
            let (k, v) = d.split_once(':')?;
            Some((k.trim().to_ascii_lowercase(), v.trim().to_string()))
        })
        .collect()
}

/// The rules of `<style>` blocks by selector (".xl65", "td", "td.xl65"),
/// each selector of a list on its own.
fn style_rules(html: &str) -> HashMap<String, Vec<(String, String)>> {
    let mut rules: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let lower = html.to_ascii_lowercase();
    let mut at = 0;
    while let Some(s) = lower[at..].find("<style") {
        let open = at + s;
        let Some(gt) = lower[open..].find('>') else { break };
        let body_start = open + gt + 1;
        let end = lower[body_start..].find("</style").map_or(html.len(), |e| body_start + e);
        let body = html[body_start..end].replace("<!--", "").replace("-->", "");
        // Comments left out.
        let mut css = String::new();
        let mut rest = body.as_str();
        while let Some(i) = rest.find("/*") {
            css.push_str(&rest[..i]);
            rest = rest[i..].find("*/").map_or("", |j| &rest[i + j + 2..]);
        }
        css.push_str(rest);
        for block in css.split('}') {
            let Some((sel, decl)) = block.split_once('{') else { continue };
            let decls = declarations(decl);
            for one in sel.split(',') {
                let key = one.trim().to_ascii_lowercase();
                if !key.is_empty() && !key.starts_with('@') {
                    rules.entry(key).or_default().extend(decls.iter().cloned());
                }
            }
        }
        at = end;
    }
    rules
}

/// A tag's name (lower case), whether it closes, and its attributes.
fn parse_tag(tag: &str) -> (String, bool, HashMap<String, String>) {
    let t = tag.trim().trim_end_matches('/').trim();
    let (closing, t) = match t.strip_prefix('/') {
        Some(rest) => (true, rest.trim_start()),
        None => (false, t),
    };
    let name_end = t.find(|c: char| c.is_whitespace()).unwrap_or(t.len());
    let name = t[..name_end].to_ascii_lowercase();
    let mut attrs = HashMap::new();
    let chars: Vec<char> = t[name_end..].chars().collect();
    let mut i = 0;
    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        let k0 = i;
        while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '=' {
            i += 1;
        }
        let key: String = chars[k0..i].iter().collect::<String>().to_ascii_lowercase();
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < chars.len() && chars[i] == '=' {
            i += 1;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            if i < chars.len() && (chars[i] == '"' || chars[i] == '\'') {
                let q = chars[i];
                i += 1;
                let v0 = i;
                while i < chars.len() && chars[i] != q {
                    i += 1;
                }
                value = chars[v0..i].iter().collect();
                i += 1;
            } else {
                let v0 = i;
                while i < chars.len() && !chars[i].is_whitespace() {
                    i += 1;
                }
                value = chars[v0..i].iter().collect();
            }
        }
        if !key.is_empty() {
            attrs.insert(key, value);
        }
    }
    (name, closing, attrs)
}

/// Text with its character references read.
fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(semi) = tail[..tail.len().min(12)].find(';') else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let name = &tail[1..semi];
        let ch = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => name
                .strip_prefix("#x")
                .or_else(|| name.strip_prefix("#X"))
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| name.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &tail[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// What a list of declarations says about a cell's look.
fn apply_css(cell: &mut HtmlCell, decls: &[(String, String)]) {
    for (k, v) in decls {
        let lv = v.to_ascii_lowercase();
        match k.as_str() {
            "background" | "background-color" => {
                if let Some(c) = css_color(v) {
                    cell.background = Some(c);
                }
            }
            "color" => cell.color = css_color(v).or(cell.color),
            "font-weight" => {
                cell.bold = Some(lv.contains("bold") || lv.trim().parse::<u32>().is_ok_and(|w| w >= 600));
            }
            "font-style" => cell.italic = Some(lv.contains("italic") || lv.contains("oblique")),
            "text-decoration" | "text-decoration-line" => cell.underline |= lv.contains("underline"),
            "text-underline-style" => cell.underline |= !lv.contains("none"),
            "font-family" => {
                let f = v.split(',').next().unwrap_or("").trim().trim_matches(|c| c == '"' || c == '\'');
                if !f.is_empty() {
                    cell.font = Some(f.to_string());
                }
            }
            "font-size" => cell.size_pt = length_pt(v).or(cell.size_pt),
            "text-align" => {
                cell.align = match lv.trim() {
                    "left" | "start" => Some(TextAlign::Left),
                    "center" | "centre" => Some(TextAlign::Center),
                    "right" | "end" => Some(TextAlign::Right),
                    "justify" => Some(TextAlign::Justify),
                    _ => cell.align,
                }
            }
            "vertical-align" => {
                cell.valign = match lv.trim() {
                    "top" => Some(VerticalAlign::Top),
                    "middle" => Some(VerticalAlign::Center),
                    "bottom" => Some(VerticalAlign::Bottom),
                    _ => cell.valign,
                }
            }
            "width" => cell.width_pt = length_pt(v).or(cell.width_pt),
            _ => {}
        }
    }
}

/// The first table of `html` (a spreadsheet's copy), or none.
pub fn parse(html: &str) -> Option<HtmlTable> {
    let rules = style_rules(html);
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<table")?;
    let end = lower[start..].find("</table").map_or(html.len(), |e| start + e);
    let body = &html[start..end];
    let mut table = HtmlTable::default();
    let mut cell: Option<HtmlCell> = None;
    let mut row: Option<Vec<HtmlCell>> = None;
    let mut row_height: Option<f64> = None;
    let mut in_style = false;
    let mut rest = body;
    let base = |tag: &str, attrs: &HashMap<String, String>| -> Vec<(String, String)> {
        let mut decls = rules.get(tag).cloned().unwrap_or_default();
        if let Some(classes) = attrs.get("class") {
            for c in classes.split_whitespace() {
                let c = c.to_ascii_lowercase();
                if let Some(d) = rules.get(&format!(".{c}")) {
                    decls.extend(d.iter().cloned());
                }
                if let Some(d) = rules.get(&format!("{tag}.{c}")) {
                    decls.extend(d.iter().cloned());
                }
            }
        }
        if let Some(style) = attrs.get("style") {
            decls.extend(declarations(style));
        }
        decls
    };
    let finish_cell = |cell: &mut Option<HtmlCell>, row: &mut Option<Vec<HtmlCell>>| {
        if let Some(mut c) = cell.take() {
            c.text = decode_entities(&c.text)
                .lines()
                .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
                .collect::<Vec<_>>()
                .join("\n")
                .trim_matches('\n')
                .to_string();
            row.get_or_insert_with(Vec::new).push(c);
        }
    };
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            if let Some(c) = cell.as_mut() {
                c.text.push_str(rest);
            }
            break;
        };
        if lt > 0 && !in_style {
            if let Some(c) = cell.as_mut() {
                c.text.push_str(&rest[..lt].replace(['\r', '\n'], " "));
            }
        }
        let after = &rest[lt..];
        if after.starts_with("<!--") {
            rest = after.find("-->").map_or("", |e| &after[e + 3..]);
            continue;
        }
        let Some(gt) = after.find('>') else { break };
        let (name, closing, attrs) = parse_tag(&after[1..gt]);
        rest = &after[gt + 1..];
        match (name.as_str(), closing) {
            ("style", c) => in_style = !c,
            ("tr", false) => {
                finish_cell(&mut cell, &mut row);
                if let Some(r) = row.take() {
                    table.rows.push(r);
                    table.row_heights_pt.push(row_height);
                }
                row = Some(Vec::new());
                let decls = base("tr", &attrs);
                row_height = decls
                    .iter()
                    .rev()
                    .find(|(k, _)| k == "height")
                    .and_then(|(_, v)| length_pt(v))
                    .or_else(|| attrs.get("height").and_then(|h| length_pt(h)));
            }
            ("tr", true) => {
                finish_cell(&mut cell, &mut row);
                if let Some(r) = row.take() {
                    table.rows.push(r);
                    table.row_heights_pt.push(row_height);
                }
                row_height = None;
            }
            ("td" | "th", false) => {
                finish_cell(&mut cell, &mut row);
                let mut c = HtmlCell {
                    col_span: attrs.get("colspan").and_then(|v| v.trim().parse().ok()).unwrap_or(1).clamp(1, 1000),
                    row_span: attrs.get("rowspan").and_then(|v| v.trim().parse().ok()).unwrap_or(1).clamp(1, 1000),
                    ..Default::default()
                };
                if name == "th" {
                    c.bold = Some(true);
                }
                apply_css(&mut c, &base(&name, &attrs));
                if let Some(bg) = attrs.get("bgcolor").and_then(|v| css_color(v)) {
                    c.background.get_or_insert(bg);
                }
                if let Some(w) = attrs.get("width").and_then(|v| length_pt(v)) {
                    c.width_pt.get_or_insert(w);
                }
                c.align = c.align.or(match attrs.get("align").map(|a| a.to_ascii_lowercase()).as_deref() {
                    Some("left") => Some(TextAlign::Left),
                    Some("center") => Some(TextAlign::Center),
                    Some("right") => Some(TextAlign::Right),
                    _ => None,
                });
                c.valign = c.valign.or(match attrs.get("valign").map(|a| a.to_ascii_lowercase()).as_deref() {
                    Some("top") => Some(VerticalAlign::Top),
                    Some("middle") | Some("center") => Some(VerticalAlign::Center),
                    Some("bottom") => Some(VerticalAlign::Bottom),
                    _ => None,
                });
                cell = Some(c);
            }
            ("td" | "th", true) => finish_cell(&mut cell, &mut row),
            ("col", false) => {
                let span: usize = attrs.get("span").and_then(|v| v.trim().parse().ok()).unwrap_or(1).clamp(1, 1000);
                let mut probe = HtmlCell::default();
                apply_css(&mut probe, &base("col", &attrs));
                let w = probe.width_pt.or_else(|| attrs.get("width").and_then(|v| length_pt(v)));
                for _ in 0..span {
                    table.col_widths_pt.push(w);
                }
            }
            ("br", _) => {
                if let Some(c) = cell.as_mut() {
                    c.text.push('\n');
                }
            }
            ("p" | "div", true) => {
                if let Some(c) = cell.as_mut() {
                    c.text.push('\n');
                }
            }
            ("b" | "strong" | "i" | "em" | "u" | "font" | "span", false) => {
                if let Some(c) = cell.as_mut() {
                    // Formatting inside a cell counts for the whole cell
                    // when the cell holds nothing else yet.
                    if c.text.trim().is_empty() {
                        match name.as_str() {
                            "b" | "strong" => c.bold = Some(true),
                            "i" | "em" => c.italic = Some(true),
                            "u" => c.underline = true,
                            _ => {}
                        }
                        if let Some(col) = attrs.get("color").and_then(|v| css_color(v)) {
                            c.color = Some(col);
                        }
                        if let Some(face) = attrs.get("face") {
                            c.font = Some(face.split(',').next().unwrap_or("").trim().to_string());
                        }
                        let decls = base(&name, &attrs);
                        let keep_width = c.width_pt;
                        apply_css(c, &decls);
                        c.width_pt = keep_width;
                    }
                }
            }
            _ => {}
        }
    }
    finish_cell(&mut cell, &mut row);
    if let Some(r) = row.take() {
        if !r.is_empty() {
            table.rows.push(r);
            table.row_heights_pt.push(row_height);
        }
    }
    table.rows.retain(|r| !r.is_empty());
    (!table.rows.is_empty()).then_some(table)
}

impl HtmlTable {
    /// Each cell's place in the grid, merged cells counted: the anchors
    /// (row, column, cell) and the grid's size.
    pub fn placed(&self) -> (Vec<(u32, u32, &HtmlCell)>, u32, u32) {
        let mut taken: Vec<Vec<bool>> = Vec::new();
        let mut out = Vec::new();
        let mut cols = 0u32;
        for (r, row) in self.rows.iter().enumerate() {
            if taken.len() <= r {
                taken.resize(r + 1, Vec::new());
            }
            let mut c = 0usize;
            for cell in row {
                while taken[r].get(c).copied().unwrap_or(false) {
                    c += 1;
                }
                let (rs, cs) = (cell.row_span as usize, cell.col_span as usize);
                for rr in r..r + rs.min(self.rows.len() - r) {
                    if taken.len() <= rr {
                        taken.resize(rr + 1, Vec::new());
                    }
                    if taken[rr].len() < c + cs {
                        taken[rr].resize(c + cs, false);
                    }
                    for t in &mut taken[rr][c..c + cs] {
                        *t = true;
                    }
                }
                out.push((r as u32, c as u32, cell));
                c += cs;
                cols = cols.max(c as u32);
            }
        }
        (out, self.rows.len() as u32, cols.max(1))
    }

    /// The table made on the page: the cells' text, look and merges, the
    /// columns as wide as the copy asked where it said so.
    pub fn to_table(&self) -> Table {
        let (cells, nrows, ncols) = self.placed();
        let mut texts = vec![vec![String::new(); ncols as usize]; nrows as usize];
        for (r, c, cell) in &cells {
            texts[*r as usize][*c as usize] = cell.text.clone();
        }
        let mut t = crate::spreadsheet_import::table_of(&texts, tracedraw_core::geometry::Point::ZERO, 10.0);
        // The look of each cell.
        for (r, c, cell) in &cells {
            let Some(i) = t.cell_index(*r, *c) else { continue };
            let tc = &mut t.cells[i];
            if let Some(bg) = cell.background {
                tc.fill = Some(Fill::Solid(bg));
            }
            if let Some(a) = cell.align {
                tc.align = a;
            }
            if let Some(v) = cell.valign {
                tc.valign = v;
            }
            if !cell.text.is_empty() {
                let mut span = TextSpan::new(
                    cell.text.as_str(),
                    cell.font.clone().unwrap_or_else(|| "Arial".into()),
                    cell.size_pt.unwrap_or(10.0).clamp(1.0, 400.0),
                );
                span.bold = cell.bold.unwrap_or(false);
                span.italic = cell.italic.unwrap_or(false);
                if cell.underline {
                    span.underline = tracedraw_core::document::LineStyle::SingleThin;
                }
                if let Some(col) = cell.color {
                    span.fill = Some(Fill::Solid(col));
                }
                tc.text = vec![span];
            }
            tc.col_span = cell.col_span.min(ncols - c).max(1);
            tc.row_span = cell.row_span.min(nrows - r).max(1);
        }
        // Cells a merge covers go.
        let spans: Vec<(u32, u32, u32, u32)> = t
            .cells
            .iter()
            .filter(|c| c.row_span > 1 || c.col_span > 1)
            .map(|c| (c.row, c.col, c.row_span, c.col_span))
            .collect();
        t.cells.retain(|c| {
            !spans.iter().any(|&(r, k, rs, cs)| {
                (c.row, c.col) != (r, k) && (r..r + rs).contains(&c.row) && (k..k + cs).contains(&c.col)
            })
        });
        // Text sizes taken: the rows grow to hold them.
        crate::table::fit_columns_to_text(&mut t);
        // Widths the copy asked for (columns, or single cells).
        let mm = |pt: f64| pt * 25.4 / 72.0;
        let mut widths: Vec<Option<f64>> = (0..ncols as usize)
            .map(|k| self.col_widths_pt.get(k).copied().flatten())
            .collect();
        for (_, c, cell) in &cells {
            if cell.col_span == 1 {
                if let (Some(w), Some(slot)) = (cell.width_pt, widths.get_mut(*c as usize)) {
                    slot.get_or_insert(w);
                }
            }
        }
        if widths.iter().any(Option::is_some) {
            for (k, w) in widths.iter().enumerate() {
                if let (Some(w), Some(cw)) = (w, t.col_widths.get_mut(k)) {
                    *cw = mm(*w).max(2.0);
                }
            }
        }
        for (k, h) in self.row_heights_pt.iter().enumerate() {
            if let (Some(h), Some(rh)) = (h, t.row_heights.get_mut(k)) {
                *rh = rh.max(mm(*h));
            }
        }
        let w: f64 = t.col_widths.iter().sum();
        let h: f64 = t.row_heights.iter().sum();
        t.rect = tracedraw_core::geometry::Rect::new(t.rect.x0, t.rect.y1 - h, t.rect.x0 + w, t.rect.y1);
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHEET: &str = r#"Version:0.9
StartHTML:0000000105
<html xmlns:o="urn:schemas-microsoft-com:office:office">
<head><style>
<!--table
	{mso-displayed-decimal-separator:"\.";}
td {font-size:11.0pt; font-family:Calibri, sans-serif; color:black;}
.xl65 {font-weight:700; background:#FFFF00; mso-pattern:black none;}
.xl66 {color:#C00000; font-style:italic; text-align:center;}
-->
</style></head><body>
<!--StartFragment-->
<table border=0 cellpadding=0 cellspacing=0 width=192>
 <col width=64 style='width:48pt'>
 <col width=128 span=2 style='width:96pt'>
 <tr height=20 style='height:15.0pt'>
  <td class=xl65 height=20 width=64>Item</td>
  <td class=xl65 colspan=2>Price &amp; tax</td>
 </tr>
 <tr height=20 style='height:15.0pt'>
  <td rowspan=2>Pen</td>
  <td class=xl66 align=right>1,50</td>
  <td style='background:rgb(0, 112, 192)'><b>blue</b></td>
 </tr>
 <tr><td>2</td><td>&nbsp;</td></tr>
</table>
<!--EndFragment-->
</body></html>"#;

    #[test]
    fn a_spreadsheet_copy_keeps_its_look() {
        let t = parse(SHEET).expect("table");
        assert_eq!(t.rows.len(), 3);
        assert_eq!(t.col_widths_pt, vec![Some(48.0), Some(96.0), Some(96.0)]);
        let head = &t.rows[0][0];
        assert_eq!(head.text, "Item");
        assert_eq!(head.bold, Some(true));
        assert_eq!(head.background, Some(Color::rgb8(255, 255, 0)));
        assert_eq!(head.font.as_deref(), Some("Calibri"));
        assert_eq!(head.size_pt, Some(11.0));
        assert_eq!(t.rows[0][1].text, "Price & tax");
        assert_eq!(t.rows[0][1].col_span, 2);
        let price = &t.rows[1][1];
        assert_eq!(price.color, Some(Color::rgb8(0xC0, 0, 0)));
        assert_eq!(price.italic, Some(true));
        assert_eq!(price.align, Some(TextAlign::Center), "the class wins over align=");
        let blue = &t.rows[1][2];
        assert_eq!(blue.background, Some(Color::rgb8(0, 112, 192)));
        assert_eq!(blue.bold, Some(true));
        assert_eq!(blue.text, "blue");
    }

    #[test]
    fn merged_cells_and_widths_make_the_table() {
        let t = parse(SHEET).expect("table").to_table();
        assert_eq!((t.rows(), t.cols()), (3, 3));
        // "Price & tax" spans two columns, "Pen" two rows.
        let price = t.cells.iter().find(|c| c.row == 0 && c.col == 1).expect("cell");
        assert_eq!(price.col_span, 2);
        assert!(t.cells.iter().all(|c| !(c.row == 0 && c.col == 2)));
        let pen = t.cells.iter().find(|c| c.row == 1 && c.col == 0).expect("cell");
        assert_eq!(pen.row_span, 2);
        assert!(t.cells.iter().all(|c| !(c.row == 2 && c.col == 0)));
        // "2" lands in the second column of the last row.
        let two = t.cells.iter().find(|c| c.row == 2 && c.col == 1).expect("cell");
        assert_eq!(two.text[0].text, "2");
        let head = t.cells.iter().find(|c| c.row == 0 && c.col == 0).expect("cell");
        assert_eq!(head.fill, Some(Fill::Solid(Color::rgb8(255, 255, 0))));
        assert!(head.text[0].bold);
        assert_eq!(head.text[0].font_family, "Calibri");
        assert!((t.col_widths[0] - 48.0 * 25.4 / 72.0).abs() < 1e-6);
        assert!((t.col_widths[1] - 96.0 * 25.4 / 72.0).abs() < 1e-6);
        assert!((t.rect.width() - t.col_widths.iter().sum::<f64>()).abs() < 1e-9);
    }

    #[test]
    fn colours_lengths_and_entities_read() {
        assert_eq!(css_color("#0f0"), Some(Color::rgb8(0, 255, 0)));
        assert_eq!(css_color("white"), Some(Color::rgb8(255, 255, 255)));
        assert_eq!(css_color("nonsense"), None);
        assert_eq!(length_pt("64px"), Some(48.0));
        assert_eq!(length_pt("1in"), Some(72.0));
        assert_eq!(decode_entities("a&lt;b&#65;&#x42;&bogus"), "a<bAB&bogus");
        assert!(parse("<p>no table</p>").is_none());
        // Broken markup does not panic.
        assert!(parse("<table><tr><td colspan=999999>x<td rowspan=-3>y").is_some());
    }
}
