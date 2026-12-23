//! SVG import: parses with `usvg` (which resolves CSS, `use`, units and
//! nested transforms into a flat tree) and converts the result into
//! document shapes. Groups keep their structure, clip paths become
//! clip frames, images become bitmaps, text becomes editable text
//! objects (read by `svg_text`, since usvg is built without its text
//! engine and drops text elements).
//!
//! Coordinates: SVG is in user units at 96 dpi with Y down; the document is
//! in millimetres with Y up, origin at the bottom-left of the page.

use std::sync::Arc;

use tracedraw_core::{
    document::{Shape, ShapeKind},
    geometry::{Affine, BezPath, PathEl, Point, Rect, Size},
    id::IdSource,
    style::{Fountain, FountainKind, LineCap, LineJoin, Stop, Stroke},
    Color, Fill, ShapeId,
};

const PX_TO_MM: f64 = 25.4 / 96.0;

/// Result of an import: shapes in page space (mm, Y up) and the page size
/// the SVG declared.
pub struct Imported {
    pub shapes: Vec<Shape>,
    pub size: Size,
}

/// How deep elements may nest in an SVG file. The XML reader walks the
/// elements by calling itself once per level, with no bound of its own,
/// so a file of nothing but opening `<g>` tags (50 000 of them in
/// 350 KB) ran the stack out, which cannot be caught, and closed the
/// program. Drawings nest a few dozen levels at most; a file deeper
/// than this is refused with a clear error before it is read.
pub const MAX_ELEMENT_DEPTH: usize = 256;

/// How deep the elements of XML text nest: the most elements open at
/// once, counted from the text alone (comments, CDATA sections,
/// processing instructions and the document type skipped, self-closing
/// tags not counted). Text that is not XML gives some number; the XML
/// reader then says what is wrong with it.
fn element_depth(xml: &str) -> usize {
    let b = xml.as_bytes();
    let (mut depth, mut deepest) = (0usize, 0usize);
    let mut i = 0;
    // The end of the section starting at `i` with `open`, after `close`.
    let skip_to = |i: usize, close: &[u8]| -> usize {
        b[i..]
            .windows(close.len())
            .position(|w| w == close)
            .map_or(b.len(), |p| i + p + close.len())
    };
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &b[i..];
        if rest.starts_with(b"<!--") {
            i = skip_to(i + 4, b"-->");
        } else if rest.starts_with(b"<![CDATA[") {
            i = skip_to(i + 9, b"]]>");
        } else if rest.starts_with(b"<?") {
            i = skip_to(i + 2, b"?>");
        } else if rest.starts_with(b"<!") {
            // The document type, whose internal subset may hold `>`.
            let mut j = i + 2;
            let mut in_subset = false;
            while j < b.len() {
                match b[j] {
                    b'[' => in_subset = true,
                    b']' => in_subset = false,
                    b'>' if !in_subset => break,
                    _ => {}
                }
                j += 1;
            }
            i = j + 1;
        } else if rest.starts_with(b"</") {
            depth = depth.saturating_sub(1);
            i = skip_to(i + 2, b">");
        } else {
            // A start tag: to its `>` outside quoted attribute values;
            // `/>` closes the element at once.
            let mut j = i + 1;
            let mut quote: Option<u8> = None;
            let mut self_closing = false;
            while j < b.len() {
                match (quote, b[j]) {
                    (Some(q), c) if c == q => quote = None,
                    (Some(_), _) => {}
                    (None, c @ (b'"' | b'\'')) => quote = Some(c),
                    (None, b'>') => {
                        self_closing = j > 0 && b[j - 1] == b'/';
                        break;
                    }
                    _ => {}
                }
                j += 1;
            }
            if !self_closing {
                depth += 1;
                deepest = deepest.max(depth);
            }
            i = j + 1;
        }
    }
    deepest
}

/// The stack of the thread an SVG file is read on: groups nested up to
/// [`MAX_ELEMENT_DEPTH`] are read by recursion, whatever thread asks.
#[cfg(not(target_arch = "wasm32"))]
const PARSE_STACK: usize = 32 << 20;

/// Parse SVG text. `ids` allocates shape identifiers so the result can be
/// added to an existing document. Outside the browser the file is read on
/// a thread with a stack of its own ([`PARSE_STACK`]), so deeply nested
/// groups have a known room whatever thread asks for the import; when
/// that thread cannot be started the file is read here.
pub fn parse(svg: &str, ids: &mut IdSource) -> std::result::Result<Imported, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let spawned = std::thread::scope(|s| {
            let handle = std::thread::Builder::new()
                .name("svg-import".into())
                .stack_size(PARSE_STACK)
                .spawn_scoped(s, || parse_here(svg, ids))
                .ok()?;
            Some(
                handle
                    .join()
                    .unwrap_or_else(|_| Err("the SVG reader stopped unexpectedly".into())),
            )
        });
        if let Some(result) = spawned {
            return result;
        }
    }
    parse_here(svg, ids)
}

/// [`parse`] on the current thread.
fn parse_here(svg: &str, ids: &mut IdSource) -> std::result::Result<Imported, String> {
    let depth = element_depth(svg);
    if depth > MAX_ELEMENT_DEPTH {
        return Err(format!(
            "the file nests {depth} elements deep; at most {MAX_ELEMENT_DEPTH} are read"
        ));
    }
    let split = split_style_sheets(svg);
    let svg: &str = &split;
    let light = light_scheme_colours(svg);
    let svg: &str = &light;
    let opt = usvg::Options::default();
    let named = mark_names(svg);
    let svg: &str = &named.svg;
    // Text elements become marker paths that usvg places; should the
    // changed source not read, the file is read as it is, without text.
    let (prepared, mut texts) = crate::svg_text::prepare(svg);
    let (prepared, mut links) = mark_links(&prepared);
    let tree = match usvg::Tree::from_str(&prepared, &opt) {
        Ok(tree) => tree,
        Err(_) if prepared != svg => {
            texts.clear();
            links.clear();
            usvg::Tree::from_str(svg, &opt).map_err(|e| e.to_string())?
        }
        Err(e) => return Err(e.to_string()),
    };
    let size = tree.size();
    let height_px = size.height() as f64;
    // SVG px, Y down -> mm, Y up.
    let to_page = Affine::new([PX_TO_MM, 0.0, 0.0, -PX_TO_MM, 0.0, height_px * PX_TO_MM]);
    let cx = Cx {
        to_page,
        texts: &texts,
        links: &links,
        names: &named.names,
    };
    let mut shapes = Vec::new();
    top_level(tree.root(), &named.layers, &mut |node| {
        if let Some(s) = convert_node(node, &cx, ids) {
            shapes.push(s);
        }
    });
    crate::isolate_blends(&mut shapes, ids);
    Ok(Imported {
        shapes,
        size: Size::new(size.width() as f64 * PX_TO_MM, height_px * PX_TO_MM),
    })
}

/// Each CSS `light-dark(a, b)` colour of `svg` as its first colour, the
/// one for a light page: diagram editors write their fills and outlines
/// so, after the plain attribute, and the SVG reader took the value it
/// could not read as black, so white boxes behind labels came in black,
/// and an outline given only that way was lost (#6553). A source with
/// none is given back unchanged.
fn light_scheme_colours(svg: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    const CALL: &str = "light-dark(";
    if !svg.contains(CALL) {
        return Cow::Borrowed(svg);
    }
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    while let Some(at) = rest.find(CALL) {
        out.push_str(&rest[..at]);
        let args = &rest[at + CALL.len()..];
        // The call's end and its first argument's, past nested brackets
        // such as rgb(...).
        let mut depth = 0usize;
        let mut first_end = None;
        let mut end = None;
        for (i, c) in args.char_indices() {
            match c {
                '(' => depth += 1,
                ')' if depth == 0 => {
                    end = Some(i);
                    break;
                }
                ')' => depth -= 1,
                ',' if depth == 0 && first_end.is_none() => first_end = Some(i),
                '"' | '\'' | '<' | '>' | ';' => break,
                _ => {}
            }
        }
        match (first_end, end) {
            (Some(f), Some(e)) => {
                out.push_str(args[..f].trim());
                rest = &args[e + 1..];
            }
            _ => {
                out.push_str(CALL);
                rest = args;
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// Style sheets longer than this are cut into several (see
/// [`split_style_sheets`]).
const LONG_STYLE_SHEET: usize = 16 * 1024;

/// Cut each long `<style>` element of `svg` into several in a row, each
/// holding whole rules. The style sheet reader works out the line and
/// column of every place it gives up on a value, as it does at the end
/// of every declaration, by counting from the start of the sheet: a
/// sheet of 20 000 rules took 9 seconds to read, twice per import, and
/// one of 200 000 seemed to hang (#3341). Short sheets cost little, and
/// the rules keep their order, so the cascade is the same. A source
/// that cannot be read, or holds no long sheet, is given back unchanged.
fn split_style_sheets(svg: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    if svg.len() < LONG_STYLE_SHEET || !svg.contains("style") {
        return Cow::Borrowed(svg);
    }
    let opt = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let Ok(doc) = roxmltree::Document::parse_with_options(svg, opt) else {
        return Cow::Borrowed(svg);
    };
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for n in doc.descendants().filter(|n| n.has_tag_name("style")) {
        let mut kids = n.children();
        let (Some(text), None) = (kids.next(), kids.next()) else {
            continue;
        };
        let Some(css) = text
            .text()
            .filter(|t| text.is_text() && t.len() > LONG_STYLE_SHEET)
        else {
            continue;
        };
        let range = n.range();
        let element = &svg[range.clone()];
        let tag_from = n
            .attributes()
            .next_back()
            .map_or(range.start, |a| a.range_value().end);
        let (Some(open_end), Some(close_at)) = (svg[tag_from..].find('>'), element.rfind("</"))
        else {
            continue;
        };
        let open = &svg[range.start..tag_from + open_end + 1];
        let close = &element[close_at..];
        // About the square root of the sheet's length: each piece costs
        // its own length per declaration, and each also sorts the rules
        // read so far.
        let piece = ((2.0 * css.len() as f64).sqrt() as usize).max(4096);
        let mut out = String::with_capacity(element.len() + 64);
        for chunk in css_pieces(css, piece) {
            out.push_str(open);
            for c in chunk.chars() {
                match c {
                    '&' => out.push_str("&amp;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    c => out.push(c),
                }
            }
            out.push_str(close);
        }
        edits.push((range, out));
    }
    if edits.is_empty() {
        return Cow::Borrowed(svg);
    }
    let mut out = String::with_capacity(svg.len() + 1024);
    let mut at = 0;
    for (range, text) in edits {
        out.push_str(&svg[at..range.start]);
        out.push_str(&text);
        at = range.end;
    }
    out.push_str(&svg[at..]);
    Cow::Owned(out)
}

/// `css` cut after rules that close at the outermost level once a piece
/// is at least `piece` bytes long; braces in comments and strings do not
/// count.
fn css_pieces(css: &str, piece: usize) -> Vec<&str> {
    let b = css.as_bytes();
    let (mut pieces, mut start, mut depth, mut i) = (Vec::new(), 0, 0usize, 0);
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i = css[i + 2..].find("*/").map_or(b.len(), |e| i + 2 + e + 2);
                continue;
            }
            q @ (b'"' | b'\'') => {
                i += 1;
                while i < b.len() && b[i] != q {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 && i + 1 - start >= piece {
                    pieces.push(&css[start..i + 1]);
                    start = i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    if start < b.len() {
        pieces.push(&css[start..]);
    }
    pieces
}

/// What every node is converted with.
struct Cx<'a> {
    /// SVG px, Y down -> mm, Y up.
    to_page: Affine,
    /// The text elements, by the number their marker path carries.
    texts: &'a [crate::svg_text::SvgText],
    /// The links, by the id of the group their `<a>` element became.
    links: &'a std::collections::HashMap<String, Link>,
    /// The names (`data-name`) of elements, by the id [`mark_names`]
    /// gave them.
    names: &'a std::collections::HashMap<String, String>,
}

impl Cx<'_> {
    /// The name an element with `id` comes in with: its `data-name`, or
    /// the id itself.
    fn name_of<'b>(&'b self, id: &'b str) -> &'b str {
        self.names.get(id).map_or(id, String::as_str)
    }
}

/// The top-level nodes of `root`, handed to `each` in order. A layer of
/// a drawing this program wrote hands over its objects, each on its own,
/// as the other objects of the file come in (it came in as one group
/// round them all, named with a number); so does a plain group the
/// reader wraps round the drawing (no name, clip, mask, opacity or
/// blend; its transform is already in its members').
fn top_level(
    root: &usvg::Group,
    layers: &std::collections::HashSet<String>,
    each: &mut dyn FnMut(&usvg::Node),
) {
    for node in root.children() {
        if let usvg::Node::Group(g) = node {
            let plain = g.clip_path().is_none()
                && g.mask().is_none()
                && g.opacity().get() >= 1.0
                && g.blend_mode() == usvg::BlendMode::Normal
                && g.filters().is_empty();
            let wrapper = g.id().is_empty() && !layers.is_empty();
            if plain && (wrapper || layers.contains(g.id())) {
                top_level(g, layers, each);
                continue;
            }
        }
        each(node);
    }
}

/// The source with names and ids sorted out by [`mark_names`].
struct Named {
    svg: String,
    /// `data-name` by the element's id.
    names: std::collections::HashMap<String, String>,
    /// The ids of the layers of a drawing this program wrote.
    layers: std::collections::HashSet<String>,
}

/// Names and ids as a drawing writes them, this program's own above all:
/// an element's name in `data-name` (the id is the object's number there,
/// and the same number can stand on a layer and an object) comes in as
/// its name, and a bare number for an id that nothing refers to is no
/// name. Every object of a drawing exported and opened again came in
/// named with its number, and the wrapper round an object with effects
/// and each layer came in as groups of their own. A group straight under
/// the root with a number for its id and a name is such a layer.
fn mark_names(svg: &str) -> Named {
    let mut named = Named {
        svg: svg.to_string(),
        names: Default::default(),
        layers: Default::default(),
    };
    if !svg.contains("data-name") && !svg.contains(" id=\"") {
        return named;
    }
    let opt = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let Ok(doc) = roxmltree::Document::parse_with_options(svg, opt) else {
        return named;
    };
    // The ids something refers to (`url(#id)`, `href="#id"`): every
    // word after a `#`, gathered once (colours are words too, which only
    // keeps a few ids more).
    let referred: std::collections::HashSet<&str> = svg
        .match_indices('#')
        .map(|(at, _)| {
            let rest = &svg[at + 1..];
            let end = rest
                .find(|c: char| !(c.is_alphanumeric() || "-_.:".contains(c)))
                .unwrap_or(rest.len());
            &rest[..end]
        })
        .collect();
    let refers = |id: &str| referred.contains(id);
    let taken: std::collections::HashSet<&str> = doc
        .descendants()
        .filter_map(|n| n.attribute("id"))
        .collect();
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    let mut made = 0usize;
    let root = doc.root_element();
    for node in doc.descendants().filter(|n| n.is_element()) {
        let Some(attr) = node.attributes().find(|a| a.name() == "id" && a.namespace().is_none()) else {
            continue;
        };
        let id = attr.value();
        let number = !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
        let name = node
            .attribute("data-name")
            .map(str::trim)
            .filter(|n| !n.is_empty());
        let referred = refers(id);
        match name {
            Some(name) => {
                let new_id = if referred {
                    id.to_string()
                } else {
                    loop {
                        made += 1;
                        let id = format!("tracedraw-name-{made}");
                        if !taken.contains(id.as_str()) {
                            break id;
                        }
                    }
                };
                if new_id != id {
                    edits.push((attr.range_value(), new_id.clone()));
                }
                if number && node.tag_name().name() == "g" && node.parent_element() == Some(root) {
                    named.layers.insert(new_id.clone());
                }
                named.names.insert(new_id, name.to_string());
            }
            None if number && !referred => edits.push((attr.range(), String::new())),
            None => {}
        }
    }
    if edits.is_empty() {
        return named;
    }
    edits.sort_by_key(|(r, _)| r.start);
    let mut out = String::with_capacity(svg.len());
    let mut at = 0;
    for (range, rep) in &edits {
        out.push_str(&svg[at..range.start]);
        out.push_str(rep);
        at = range.end;
    }
    out.push_str(&svg[at..]);
    named.svg = out;
    named
}

/// A link of the file: an `<a>` element around objects.
struct Link {
    href: String,
    /// The element had no id: the one it carries was made here and is
    /// not a name.
    made_id: bool,
}

const XLINK_NS: &str = "http://www.w3.org/1999/xlink";
const SVG_NS: &str = "http://www.w3.org/2000/svg";

/// Turn the `<a>` elements of `svg` that link objects into groups with
/// an id, and give their addresses by that id (#2191). usvg reads an
/// `<a>` as a group but keeps neither its address nor its id, so the
/// links of a file were lost. Links inside text, clips, masks, patterns
/// and markers stay as they are, and so does an element not spelled
/// `<a ...> ... </a>`. A source that cannot be read is given back
/// unchanged.
fn mark_links(svg: &str) -> (String, std::collections::HashMap<String, Link>) {
    let mut links = std::collections::HashMap::new();
    let opt = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let Ok(doc) = roxmltree::Document::parse_with_options(svg, opt) else {
        return (svg.to_string(), links);
    };
    let named = |n: roxmltree::Node, name: &str| {
        n.is_element() && n.tag_name().name() == name && n.tag_name().namespace() == Some(SVG_NS)
    };
    let taken: std::collections::HashSet<&str> = doc
        .descendants()
        .filter_map(|n| n.attribute("id"))
        .collect();
    // What takes the place of which bytes of the source.
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    let mut made = 0usize;
    for node in doc.descendants().filter(|n| named(*n, "a")) {
        let Some(href) = node
            .attribute("href")
            .or_else(|| node.attribute((XLINK_NS, "href")))
            .map(str::trim)
            .filter(|h| !h.is_empty())
        else {
            continue;
        };
        if node.ancestors().skip(1).any(|a| {
            ["text", "clipPath", "mask", "pattern", "marker"]
                .iter()
                .any(|name| named(a, name))
        }) {
            continue;
        }
        let range = node.range();
        let Some(text) = svg.get(range.clone()) else {
            continue;
        };
        let opens = text
            .strip_prefix("<a")
            .and_then(|rest| rest.chars().next())
            .is_some_and(|c| c.is_whitespace() || c == '>');
        // The end tag: `</a`, blanks, `>` at the very end.
        let close = text
            .rfind("</a")
            .filter(|c| text.get(c + 3..).is_some_and(|rest| rest.trim() == ">"));
        let (true, Some(close)) = (opens, close) else {
            continue;
        };
        let own = node.attribute("id").filter(|id| !id.is_empty());
        let id = match own {
            Some(id) => id.to_string(),
            None => loop {
                made += 1;
                let id = format!("tracedraw-link-{made}");
                if !taken.contains(id.as_str()) {
                    break id;
                }
            },
        };
        let open = match own {
            Some(_) => "g".to_string(),
            None => format!("g id=\"{id}\""),
        };
        edits.push((range.start + 1..range.start + 2, open));
        edits.push((
            range.start + close + 2..range.start + close + 3,
            "g".to_string(),
        ));
        links.insert(
            id,
            Link {
                href: href.to_string(),
                made_id: own.is_none(),
            },
        );
    }
    if edits.is_empty() {
        return (svg.to_string(), links);
    }
    edits.sort_by_key(|(r, _)| r.start);
    let mut out = String::with_capacity(svg.len() + edits.len() * 24);
    let mut at = 0;
    for (range, rep) in &edits {
        out.push_str(&svg[at..range.start]);
        out.push_str(rep);
        at = range.end;
    }
    out.push_str(&svg[at..]);
    (out, links)
}

fn convert_node(node: &usvg::Node, cx: &Cx, ids: &mut IdSource) -> Option<Shape> {
    match node {
        usvg::Node::Group(g) => convert_group(g, cx, ids),
        _ => convert_leaf(node, cx, ids),
    }
}

/// A node that is not a group. Kept out of the recursion through
/// [`convert_node`] and [`convert_group`], so each level of nested groups
/// takes only a small stack frame (deep files read on small stacks).
#[inline(never)]
fn convert_leaf(node: &usvg::Node, cx: &Cx, ids: &mut IdSource) -> Option<Shape> {
    let to_page = cx.to_page;
    match node {
        usvg::Node::Group(_) => None,
        usvg::Node::Path(p) => match crate::svg_text::marker_index(p) {
            Some(n) => {
                let text = cx.texts.get(n)?;
                crate::svg_text::to_shape(text, to_page * to_affine(p.abs_transform()), ids)
            }
            None => convert_path(p, to_page, ids).map(|s| named_by(s, cx)),
        },
        usvg::Node::Image(img) => convert_image(img, to_page, ids).map(|s| named_by(s, cx)),
        // usvg is built without its text engine: text elements reach
        // the tree as marker paths (above), never as text nodes.
        usvg::Node::Text(_) => None,
    }
}

/// `shape` named by its element's `data-name` when it has one (it took
/// the id).
fn named_by(mut shape: Shape, cx: &Cx) -> Shape {
    if let Some(name) = shape.name.as_deref().and_then(|id| cx.names.get(id)) {
        shape.name = Some(name.clone());
    }
    shape
}

fn convert_group(g: &usvg::Group, cx: &Cx, ids: &mut IdSource) -> Option<Shape> {
    // usvg already pushed the group transform into the children's
    // absolute transforms, so children are converted with `to_page` only.
    let children: Vec<Shape> = g
        .children()
        .iter()
        .filter_map(|c| convert_node(c, cx, ids))
        .collect();
    if children.is_empty() {
        return None;
    }
    finish_group(g, children, cx, ids)
}

/// The group `g` made of its converted `children`: clip frame, opacity,
/// mask, name and link. Out of the recursion, as [`convert_leaf`] is.
#[inline(never)]
fn finish_group(
    g: &usvg::Group,
    mut children: Vec<Shape>,
    cx: &Cx,
    ids: &mut IdSource,
) -> Option<Shape> {
    let to_page = cx.to_page;
    // A link's group carries the address; an id made for it is no name.
    let link = cx.links.get(g.id());
    let name = match link {
        Some(l) if l.made_id => "",
        _ => cx.name_of(g.id()),
    };
    let opacity = g.opacity().get() as f64;
    let mut shape = if let Some(clip) = g.clip_path() {
        // Clip path -> ClipFrame with the union of the clip's paths as frame.
        // Clip content is in the user space of the clipped group: its
        // nodes' absolute transforms start at the clip's root, so the
        // group's own absolute transform and the clip's transform come
        // first.
        let mut frame_path = BezPath::new();
        collect_paths(clip.root(), &mut frame_path);
        let frame_path =
            to_page * to_affine(g.abs_transform()) * to_affine(clip.transform()) * frame_path;
        if frame_path.elements().is_empty() {
            group_of(children, ids)
        } else {
            let mut frame = Shape::new(
                ShapeId(ids.shape().0),
                ShapeKind::Path {
                    path: frame_path,
                    closed: true,
                },
            );
            frame.fill = Fill::None;
            frame.stroke = None;
            Shape::new(
                ShapeId(ids.shape().0),
                ShapeKind::ClipFrame {
                    frame: Box::new(frame),
                    contents: std::mem::take(&mut children),
                },
            )
        }
    } else if children.len() == 1 && name.is_empty() {
        children.pop().unwrap()
    } else {
        group_of(children, ids)
    };
    if opacity < 1.0 {
        shape.opacity *= opacity;
        // A group's opacity in SVG goes on the group drawn as one: its
        // members that overlap do not show through each other. On each
        // member, the overlap came in darker than the file shows it.
        if matches!(&shape.kind, ShapeKind::Group { children } if children.len() > 1) {
            shape.group_look = Some(tracedraw_core::document::GroupLook {
                as_one: true,
                knockout: false,
            });
        }
    }
    let mut pictured = false;
    if let Some(m) = g.mask() {
        pictured = mask_picture(m, &mut shape, to_page * to_affine(g.abs_transform()));
    }
    let mask = g.mask().filter(|_| !pictured).and_then(|m| {
        mask_fill(m, &shape, to_page * to_affine(g.abs_transform()))
            .or_else(|| mask_shapes(m, to_page * to_affine(g.abs_transform()), ids))
    });
    if let Some(mask) = mask {
        shape
            .effects
            .push(tracedraw_core::live::Effect::Transparency {
                mask,
                merge: Default::default(),
                target: 2,
            });
    }
    // A filter that blurs the object or casts a shadow from it comes in
    // as that effect; such filters were dropped, so a drop shadow or a
    // soft glow made with them came in as nothing. Other filters are
    // left out, as before.
    if let [filter] = g.filters() {
        shape
            .effects
            .extend(filter_effect(filter, to_page * to_affine(g.abs_transform())));
    }
    // `mix-blend-mode`: the group drawn over what lies beneath with that
    // merge, as a transparency that keeps it whole. It came in drawn
    // normally (a multiplied shadow came in as a flat dark shape).
    if let Some(merge) = merge_of(g.blend_mode()) {
        let set = shape.effects.iter_mut().find_map(|e| match e {
            tracedraw_core::live::Effect::Transparency { merge, .. } => Some(merge),
            _ => None,
        });
        match set {
            Some(m) => *m = merge,
            None => shape
                .effects
                .push(tracedraw_core::live::Effect::Transparency {
                    mask: Fill::Solid(tracedraw_core::Color::WHITE),
                    merge,
                    target: 2,
                }),
        }
    }
    if !name.is_empty() {
        shape.name = Some(name.to_string());
    }
    if let Some(link) = link {
        shape.link = Some(link.href.clone());
    }
    Some(shape)
}

/// The merge mode an SVG blend mode draws as; `None` for normal.
fn merge_of(blend: usvg::BlendMode) -> Option<tracedraw_core::live::MergeMode> {
    use tracedraw_core::live::MergeMode as M;
    use usvg::BlendMode as B;
    Some(match blend {
        B::Normal => return None,
        B::Multiply => M::Multiply,
        B::Screen => M::Screen,
        B::Overlay => M::Overlay,
        B::Darken => M::IfDarker,
        B::Lighten => M::IfLighter,
        B::ColorDodge => M::ColorDodge,
        B::ColorBurn => M::ColorBurn,
        B::HardLight => M::HardLight,
        B::SoftLight => M::SoftLight,
        B::Difference => M::Difference,
        B::Exclusion => M::Exclusion,
        B::Hue => M::Hue,
        B::Saturation => M::Saturation,
        B::Color => M::Color,
        B::Luminosity => M::Lightness,
    })
}

/// What a filter result holds, as [`filter_effect`] follows it.
#[derive(Clone)]
enum Fx {
    /// The object as drawn, blurred by `blur` (user units) and faded out
    /// towards its edge over `soft` (0: not).
    Graphic { blur: f64, soft: f64 },
    /// The object's shape (its alpha), or with `inner` the part outside
    /// it, painted in `color` at `opacity`, blurred by `blur` and moved
    /// by `offset` (user units); `doubled` its blurred edge made twice as
    /// strong (a glow), `cut` kept to the object's shape.
    Shade {
        blur: f64,
        offset: (f64, f64),
        color: tracedraw_core::Color,
        opacity: f64,
        inner: bool,
        doubled: bool,
        cut: bool,
    },
    /// The object's shape shrunk by `shrink` and blurred by `blur`.
    Edge { shrink: f64, blur: f64 },
    /// A flat colour.
    Flood(tracedraw_core::Color, f64),
}

impl Fx {
    const ALPHA: Fx = Fx::Shade {
        blur: 0.0,
        offset: (0.0, 0.0),
        color: tracedraw_core::Color::BLACK,
        opacity: 1.0,
        inner: false,
        doubled: false,
        cut: false,
    };
    const GRAPHIC: Fx = Fx::Graphic { blur: 0.0, soft: 0.0 };
}

/// The effects a filter draws, when they are ones this program has: a
/// blur of the object (`feGaussianBlur` on it), a soft edge (the object
/// kept through its eroded, blurred alpha), shadows and glows beneath it
/// (`feDropShadow`, or the object's alpha blurred, moved, coloured and
/// merged under the object, as drawing programs write a drop shadow) and
/// inner shadows and glows over it (the alpha turned round, blurred,
/// coloured and cut to the object), as TraceDraw writes them. Empty for
/// any other filter. `t` takes the filter's user space to the page.
fn filter_effect(filter: &usvg::filter::Filter, t: Affine) -> Vec<tracedraw_core::live::Effect> {
    use tracedraw_core::live::Effect;
    use usvg::filter::{
        ColorMatrixKind, CompositeOperator, Input, Kind, MorphologyOperator, TransferFunction,
    };
    let c = t.as_coeffs();
    let scale = (c[0] * c[3] - c[1] * c[2]).abs().sqrt();
    let rgb = |c: usvg::Color| tracedraw_core::Color::rgb8(c.red, c.green, c.blue);
    let mut results: std::collections::HashMap<&str, Fx> = Default::default();
    let count = filter.primitives().len();
    let mut out: Option<Vec<Fx>> = None;
    for (i, p) in filter.primitives().iter().enumerate() {
        let last = i + 1 == count;
        let get = |input: &Input| -> Option<Fx> {
            match input {
                Input::SourceGraphic => Some(Fx::GRAPHIC),
                Input::SourceAlpha => Some(Fx::ALPHA),
                Input::Reference(name) => results.get(name.as_str()).cloned(),
            }
        };
        let is_alpha = |input: &Input| matches!(input, Input::SourceAlpha);
        let step = (|| -> Option<Fx> {
            Some(match p.kind() {
                Kind::GaussianBlur(b) => {
                    let sigma = (b.std_dev_x().get() + b.std_dev_y().get()) as f64 / 2.0;
                    let add = |v: f64| (v * v + sigma * sigma).sqrt();
                    match get(b.input())? {
                        Fx::Graphic { blur, soft: 0.0 } => Fx::Graphic { blur: add(blur), soft: 0.0 },
                        Fx::Shade { blur, offset, color, opacity, inner, doubled: false, cut: false } => {
                            Fx::Shade { blur: add(blur), offset, color, opacity, inner, doubled: false, cut: false }
                        }
                        Fx::Edge { shrink, blur } => Fx::Edge { shrink, blur: add(blur) },
                        _ => return None,
                    }
                }
                Kind::Offset(o) => match get(o.input())? {
                    Fx::Shade { blur, offset, color, opacity, inner, doubled, cut: false } => Fx::Shade {
                        blur,
                        offset: (offset.0 + o.dx() as f64, offset.1 + o.dy() as f64),
                        color,
                        opacity,
                        inner,
                        doubled,
                        cut: false,
                    },
                    _ => return None,
                },
                Kind::Flood(f) => Fx::Flood(rgb(f.color()), f.opacity().get() as f64),
                // The alpha turned round (the part outside the object), or
                // a blurred alpha made twice as strong (a glow's edge).
                Kind::ComponentTransfer(ct) => {
                    let alpha_only = matches!(ct.func_r(), TransferFunction::Identity)
                        && matches!(ct.func_g(), TransferFunction::Identity)
                        && matches!(ct.func_b(), TransferFunction::Identity);
                    if !alpha_only {
                        return None;
                    }
                    match (ct.func_a(), get(ct.input())?) {
                        (TransferFunction::Table(v), Fx::Shade { blur: 0.0, inner: false, .. })
                            if v.len() == 2
                                && (v[0] - 1.0).abs() < 1e-4
                                && v[1].abs() < 1e-4 =>
                        {
                            Fx::Shade {
                                blur: 0.0,
                                offset: (0.0, 0.0),
                                color: tracedraw_core::Color::BLACK,
                                opacity: 1.0,
                                inner: true,
                                doubled: false,
                                cut: false,
                            }
                        }
                        (
                            TransferFunction::Linear { slope, intercept },
                            Fx::Shade { blur, offset, color, opacity, inner: false, doubled: false, cut: false },
                        ) if (slope - 2.0).abs() < 1e-3 && intercept.abs() < 1e-4 => Fx::Shade {
                            blur,
                            offset,
                            color,
                            opacity,
                            inner: false,
                            doubled: true,
                            cut: false,
                        },
                        _ => return None,
                    }
                }
                Kind::Morphology(m)
                    if m.operator() == MorphologyOperator::Erode && is_alpha(m.input()) =>
                {
                    Fx::Edge {
                        shrink: (m.radius_x().get() + m.radius_y().get()) as f64 / 2.0,
                        blur: 0.0,
                    }
                }
                Kind::Composite(cm) if cm.operator() == CompositeOperator::In => {
                    match (get(cm.input1())?, get(cm.input2())?) {
                        (Fx::Flood(color, o), Fx::Shade { blur, offset, opacity, inner, doubled, cut: false, .. }) => {
                            Fx::Shade { blur, offset, color, opacity: opacity * o, inner, doubled, cut: false }
                        }
                        // An inner shade kept to the object's shape.
                        (Fx::Shade { inner: true, cut: false, blur, offset, color, opacity, doubled }, _)
                            if is_alpha(cm.input2()) =>
                        {
                            Fx::Shade { blur, offset, color, opacity, inner: true, doubled, cut: true }
                        }
                        // A soft edge: the object kept through its eroded,
                        // blurred shape, the blur a sixth of the radius.
                        (Fx::Graphic { blur, soft: 0.0 }, Fx::Edge { shrink, blur: eb })
                            if shrink > 0.0 =>
                        {
                            let _ = eb;
                            Fx::Graphic { blur, soft: 2.0 * shrink }
                        }
                        _ => return None,
                    }
                }
                // A matrix that paints the alpha in one colour: no colour
                // taken from the source, the colour in the offsets column.
                Kind::ColorMatrix(cm) => match (cm.kind(), get(cm.input())?) {
                    (ColorMatrixKind::Matrix(m), Fx::Shade { blur, offset, inner: false, cut: false, doubled, .. })
                        if m.len() == 20
                            && [0, 1, 2, 3, 5, 6, 7, 8, 10, 11, 12, 13, 15, 16, 17, 19]
                                .iter()
                                .all(|&k| m[k].abs() < 1e-4) =>
                    {
                        let ch = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                        Fx::Shade {
                            blur,
                            offset,
                            color: tracedraw_core::Color::rgb8(ch(m[4]), ch(m[9]), ch(m[14])),
                            opacity: (m[18] as f64).clamp(0.0, 1.0),
                            inner: false,
                            doubled,
                            cut: false,
                        }
                    }
                    _ => return None,
                },
                // The object with shades beneath and over it.
                Kind::Merge(mg) if last => {
                    let parts: Vec<Fx> = mg.inputs().iter().map(get).collect::<Option<_>>()?;
                    let graphics = parts.iter().filter(|p| matches!(p, Fx::Graphic { .. })).count();
                    if graphics != 1 {
                        return None;
                    }
                    let at = parts.iter().position(|p| matches!(p, Fx::Graphic { .. }))?;
                    let fits = parts.iter().enumerate().all(|(k, p)| match p {
                        Fx::Shade { inner: false, .. } => k < at,
                        Fx::Shade { inner: true, cut: true, .. } => k > at,
                        Fx::Graphic { .. } => true,
                        _ => false,
                    });
                    if !fits {
                        return None;
                    }
                    out = Some(parts.clone());
                    Fx::GRAPHIC
                }
                Kind::DropShadow(d) if last => {
                    let Fx::Graphic { blur, soft } = get(d.input())? else {
                        return None;
                    };
                    out = Some(vec![
                        Fx::Shade {
                            blur: (d.std_dev_x().get() + d.std_dev_y().get()) as f64 / 2.0,
                            offset: (d.dx() as f64, d.dy() as f64),
                            color: rgb(d.color()),
                            opacity: d.opacity().get() as f64,
                            inner: false,
                            doubled: false,
                            cut: false,
                        },
                        Fx::Graphic { blur, soft },
                    ]);
                    Fx::GRAPHIC
                }
                _ => return None,
            })
        })();
        let Some(fx) = step else {
            return Vec::new();
        };
        if last && out.is_none() {
            out = Some(vec![fx.clone()]);
        }
        results.insert(p.result(), fx);
    }
    let Some(parts) = out else {
        return Vec::new();
    };
    let mut effects = Vec::new();
    let mut graphic = false;
    for part in parts {
        match part {
            Fx::Graphic { blur, soft } => {
                graphic = true;
                if blur > 0.0 {
                    effects.push(Effect::GaussianBlur { radius: blur * scale, pins: Vec::new() });
                }
                if soft > 0.0 {
                    effects.push(Effect::Feather { radius: soft * scale });
                }
            }
            Fx::Shade { blur, offset, color, opacity, inner, doubled, cut } => {
                if inner != cut {
                    return Vec::new();
                }
                let o = t * kurbo::Point::new(offset.0, offset.1) - t * kurbo::Point::ORIGIN;
                let still = o.hypot() < 1e-9;
                effects.push(if inner && still {
                    // An inner glow: an inner shadow that does not move,
                    // blurred over its softness.
                    Effect::Glow { inner: true, color, opacity, blur: blur * scale, merge: Default::default() }
                } else if inner {
                    Effect::InnerShadow {
                        offset: tracedraw_core::geometry::Vec2::new(o.x, o.y),
                        color,
                        opacity,
                        blur: blur * scale,
                        merge: Default::default(),
                        spread: 0.0,
                    }
                } else if doubled && still {
                    // An outer glow: its edge at full strength, fading
                    // out over twice the standard deviation.
                    Effect::Glow { inner: false, color, opacity, blur: 2.0 * blur * scale, merge: Default::default() }
                } else {
                    // A shadow's softness spreads about twice its standard
                    // deviation (its three blur passes are half as wide).
                    Effect::OuterShadow {
                        offset: tracedraw_core::geometry::Vec2::new(o.x, o.y),
                        color,
                        opacity,
                        blur: 2.0 * blur * scale,
                        merge: Default::default(),
                    }
                });
            }
            _ => return Vec::new(),
        }
    }
    if !graphic {
        return Vec::new();
    }
    effects
}

/// A luminance mask that paints one fill, a gradient or a flat colour, over
/// `shape` as that fill: it comes in as the shape's transparency, white
/// keeping it, black clearing it. The fill's frame is the shape's own box.
/// Any other mask is left out, as before.
fn mask_fill(mask: &usvg::Mask, shape: &Shape, to_page: Affine) -> Option<Fill> {
    if mask.kind() != usvg::MaskType::Luminance || mask.mask().is_some() {
        return None;
    }
    fn paths<'a>(g: &'a usvg::Group, out: &mut Vec<&'a usvg::Path>) -> bool {
        for n in g.children() {
            match n {
                usvg::Node::Path(p) => out.push(p),
                usvg::Node::Group(g)
                    if g.clip_path().is_none()
                        && g.mask().is_none()
                        && g.opacity().get() >= 1.0 =>
                {
                    if !paths(g, out) {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }
    let mut found = Vec::new();
    if !paths(mask.root(), &mut found) {
        return None;
    }
    let [p] = found.as_slice() else {
        return None;
    };
    if p.stroke().is_some() || !p.is_visible() {
        return None;
    }
    let f = p.fill()?;
    if f.opacity().get() < 1.0 {
        return None;
    }
    let fill = convert_paint(
        f.paint(),
        1.0,
        shape.bounds(),
        to_page * to_affine(p.abs_transform()),
    );
    matches!(fill, Fill::Solid(_) | Fill::Fountain(_)).then_some(fill)
}

/// A luminance mask that is one picture, laid exactly over the one
/// picture `shape` holds: the mask becomes the picture's transparency,
/// white keeping it and black clearing it. This is how a picture with
/// see-through parts is written by programs that keep the colours and
/// the transparency apart (a photograph and its mask); the picture came
/// in whole, its cut-out corners and background filled in (#5651). Any
/// other mask is left to [`mask_fill`].
fn mask_picture(mask: &usvg::Mask, shape: &mut Shape, to_page: Affine) -> bool {
    if mask.kind() != usvg::MaskType::Luminance || mask.mask().is_some() {
        return false;
    }
    fn sole_image(g: &usvg::Group) -> Option<&usvg::Image> {
        let [n] = g.children() else {
            return None;
        };
        match n {
            usvg::Node::Image(i) => Some(i),
            usvg::Node::Group(g)
                if g.clip_path().is_none() && g.mask().is_none() && g.opacity().get() >= 1.0 =>
            {
                sole_image(g)
            }
            _ => None,
        }
    }
    fn sole_bitmap(s: &mut Shape) -> Option<&mut Shape> {
        if s.opacity < 1.0 || !s.effects.is_empty() {
            return None;
        }
        match &s.kind {
            ShapeKind::Bitmap { .. } => Some(s),
            ShapeKind::Group { children } if children.len() == 1 && s.transform == Affine::IDENTITY => {
                let ShapeKind::Group { children } = &mut s.kind else {
                    return None;
                };
                sole_bitmap(children.first_mut()?)
            }
            _ => None,
        }
    }
    let Some(img) = sole_image(mask.root()) else {
        return false;
    };
    if !img.is_visible() {
        return false;
    }
    let Some(picture) = sole_bitmap(shape) else {
        return false;
    };
    let ShapeKind::Bitmap {
        rect,
        width_px,
        height_px,
        png,
        ..
    } = &picture.kind
    else {
        return false;
    };
    let (w, h) = (*width_px, *height_px);
    // The same place on the page: the corners of both, top left first.
    let sz = img.size();
    let t = to_page * to_affine(img.abs_transform());
    let mask_corners = [
        t * Point::new(0.0, 0.0),
        t * Point::new(sz.width() as f64, 0.0),
        t * Point::new(sz.width() as f64, sz.height() as f64),
        t * Point::new(0.0, sz.height() as f64),
    ];
    let upright = picture.transform == Affine::IDENTITY;
    let own = if upright {
        // The box on the page, Y up: its top row is at `y1`.
        [
            Point::new(rect.x0, rect.y1),
            Point::new(rect.x1, rect.y1),
            Point::new(rect.x1, rect.y0),
            Point::new(rect.x0, rect.y0),
        ]
    } else {
        // In its own box, top row up (see [`convert_image`]).
        let t = picture.transform;
        [
            t * Point::new(rect.x0, rect.y1),
            t * Point::new(rect.x1, rect.y1),
            t * Point::new(rect.x1, rect.y0),
            t * Point::new(rect.x0, rect.y0),
        ]
    };
    let near = (rect.width().abs() + rect.height().abs()).max(1e-6) * 1e-3;
    if mask_corners
        .iter()
        .zip(own.iter())
        .any(|(a, b)| (*a - *b).hypot() > near)
    {
        return false;
    }
    let data: &[u8] = match img.kind() {
        usvg::ImageKind::PNG(d)
        | usvg::ImageKind::JPEG(d)
        | usvg::ImageKind::GIF(d)
        | usvg::ImageKind::WEBP(d) => d,
        usvg::ImageKind::SVG(_) => return false,
    };
    let Some((mask_png, mw, mh)) = decoded_png(data) else {
        return false;
    };
    let (Ok(mask_px), Ok(own_px)) = (
        image::load_from_memory_with_format(&mask_png, image::ImageFormat::Png),
        image::load_from_memory_with_format(png, image::ImageFormat::Png),
    ) else {
        return false;
    };
    // How much each pixel keeps: the mask's brightness times its own
    // opacity, at the picture's size.
    let mut keep = mask_px.to_luma_alpha8();
    if (mw, mh) != (w, h) {
        keep = image::imageops::resize(&keep, w, h, image::imageops::FilterType::Triangle);
    }
    let mut out = own_px.to_rgba8();
    if out.dimensions() != (w, h) {
        return false;
    }
    for (px, k) in out.pixels_mut().zip(keep.pixels()) {
        let share = u32::from(k[0]) * u32::from(k[1]);
        px[3] = ((u32::from(px[3]) * share + 32_512) / 65_025) as u8;
    }
    let new_png = crate::svg::encode_png(w, h, out.as_raw());
    if new_png.is_empty() {
        return false;
    }
    if let ShapeKind::Bitmap { png, .. } = &mut picture.kind {
        *png = new_png.into();
    }
    true
}

/// A luminance mask of any other drawing (shapes, text as outlines,
/// pictures): its objects as a vector pattern, one tile over the mask's
/// area, which the masked object takes as its transparency, white
/// keeping it and black clearing it (a rectangle with a black circle on
/// it cut a hole). Such masks were dropped and the object came in whole.
/// `element` takes the masked element's user space (where the mask's
/// area and objects are given) to the page.
fn mask_shapes(mask: &usvg::Mask, element: Affine, ids: &mut IdSource) -> Option<Fill> {
    if mask.kind() != usvg::MaskType::Luminance || mask.mask().is_some() {
        return None;
    }
    let r = mask.rect();
    let area = kurbo::Shape::bounding_box(&(element
        * kurbo::Shape::to_path(
            &kurbo::Rect::new(
                r.x() as f64,
                r.y() as f64,
                (r.x() + r.width()) as f64,
                (r.y() + r.height()) as f64,
            ),
            0.1,
        )));
    if !(area.width() > 1e-9 && area.height() > 1e-9) {
        return None;
    }
    // The mask's objects on the page, then in the tile (its bottom left
    // corner on the page's Y up is the origin).
    fn collect(g: &usvg::Group, to_page: Affine, ids: &mut IdSource, out: &mut Vec<Shape>) {
        for node in g.children() {
            match node {
                usvg::Node::Group(cg) => {
                    let start = out.len();
                    collect(cg, to_page, ids, out);
                    let opacity = cg.opacity().get() as f64;
                    if opacity < 1.0 {
                        for s in &mut out[start..] {
                            s.opacity *= opacity;
                        }
                    }
                }
                usvg::Node::Path(p) => out.extend(convert_path(p, to_page, ids)),
                usvg::Node::Image(img) => out.extend(convert_image(img, to_page, ids)),
                usvg::Node::Text(t) => collect(t.flattened(), to_page, ids, out),
            }
        }
    }
    let to_tile = Affine::translate((-area.x0, -area.y0)) * element;
    let mut shapes = Vec::new();
    collect(mask.root(), to_tile, ids, &mut shapes);
    if shapes.is_empty() {
        return None;
    }
    Some(Fill::Pattern(tracedraw_core::Pattern::Vector {
        shapes,
        tile: Size::new(
            area.width().max(tracedraw_core::Pattern::MIN_TILE_MM),
            area.height().max(tracedraw_core::Pattern::MIN_TILE_MM),
        ),
        placement: tracedraw_core::style::PatternPlacement {
            offset_x: area.x0,
            offset_y: area.y0,
            ..Default::default()
        },
    }))
}

fn group_of(children: Vec<Shape>, ids: &mut IdSource) -> Shape {
    Shape::new(ShapeId(ids.shape().0), ShapeKind::Group { children })
}

fn collect_paths(group: &usvg::Group, out: &mut BezPath) {
    for n in group.children() {
        match n {
            usvg::Node::Path(p) => {
                let t = p.abs_transform();
                let path = bez_path(p.data(), to_affine(t));
                out.extend(path.elements().iter().copied());
            }
            usvg::Node::Group(g) => collect_paths(g, out),
            _ => {}
        }
    }
}

fn to_affine(t: usvg::Transform) -> Affine {
    Affine::new([
        t.sx as f64,
        t.ky as f64,
        t.kx as f64,
        t.sy as f64,
        t.tx as f64,
        t.ty as f64,
    ])
}

fn bez_path(data: &usvg::tiny_skia_path::Path, t: Affine) -> BezPath {
    use usvg::tiny_skia_path::PathSegment;
    let mut out = BezPath::new();
    for seg in data.segments() {
        match seg {
            PathSegment::MoveTo(p) => out.move_to(t * Point::new(p.x as f64, p.y as f64)),
            PathSegment::LineTo(p) => out.line_to(t * Point::new(p.x as f64, p.y as f64)),
            PathSegment::QuadTo(a, p) => out.quad_to(
                t * Point::new(a.x as f64, a.y as f64),
                t * Point::new(p.x as f64, p.y as f64),
            ),
            PathSegment::CubicTo(a, b, p) => out.curve_to(
                t * Point::new(a.x as f64, a.y as f64),
                t * Point::new(b.x as f64, b.y as f64),
                t * Point::new(p.x as f64, p.y as f64),
            ),
            PathSegment::Close => out.close_path(),
        }
    }
    out
}

fn convert_path(p: &usvg::Path, to_page: Affine, ids: &mut IdSource) -> Option<Shape> {
    if !p.is_visible() {
        return None;
    }
    let t = to_page * to_affine(p.abs_transform());
    let mut path = bez_path(p.data(), t);
    if path.elements().is_empty() {
        return None;
    }
    // A filled path with no outline whose shapes are left open is filled
    // all the same, as if each were closed: schematic programs write the
    // filled pin shapes so, which came in with no fill (#3322). With an
    // outline the open ends stay open, the outline not drawn across them.
    if p.fill().is_some() && p.stroke().is_none() {
        path = crate::closed_subpaths(&path);
    }
    let closed = path
        .elements()
        .iter()
        .any(|e| matches!(e, PathEl::ClosePath));
    let bounds = bbox(&path);
    let mut shape = Shape::new(ShapeId(ids.shape().0), ShapeKind::Path { path, closed });
    shape.fill = match p.fill() {
        // A pattern: its tile's own objects repeated as a vector
        // pattern (it came in as a flat grey).
        Some(f) => match f.paint() {
            usvg::Paint::Pattern(patt) => convert_pattern(patt, t, ids)
                .unwrap_or(Fill::Solid(Color::rgb8(128, 128, 128))),
            // A gradient's points are in the path's user space: placed on
            // the page by the path's own transform as well (the viewBox
            // scale and the groups'), not by the page flip alone.
            paint => convert_paint(paint, f.opacity().get() as f64, bounds, t),
        },
        None => Fill::None,
    };
    shape.stroke = p.stroke().map(|s| convert_stroke(s, t, bounds));
    if !p.id().is_empty() {
        shape.name = Some(p.id().to_string());
    }
    // The fill's and the outline's own opacity (fill-opacity and
    // stroke-opacity): the object's when only one of them is painted;
    // with both, the fill and the outline as two objects, each with its
    // own, as SVG paints them one over the other (one object's opacity
    // would hide the fill under the outline's inner half). They were
    // left out, so see-through shapes came in solid.
    let fill_opacity = p.fill().map(|f| f.opacity().get() as f64);
    let stroke_opacity = p.stroke().map(|s| s.opacity().get() as f64);
    match (fill_opacity, stroke_opacity) {
        (Some(f), Some(s)) if f < 1.0 || s < 1.0 => {
            let mut outline = shape.clone();
            outline.id = ShapeId(ids.shape().0);
            outline.fill = Fill::None;
            outline.opacity = s;
            shape.stroke = None;
            shape.opacity = f;
            return Some(group_of(vec![shape, outline], ids));
        }
        (Some(o), _) | (None, Some(o)) => shape.opacity = o,
        (None, None) => {}
    }
    Some(shape)
}

fn bbox(path: &BezPath) -> Rect {
    use tracedraw_core::geometry::Shape as _;
    path.bounding_box()
}

fn rgb(c: usvg::Color) -> Color {
    Color::rgb8(c.red, c.green, c.blue)
}

fn convert_paint(paint: &usvg::Paint, opacity: f64, bounds: Rect, to_page: Affine) -> Fill {
    // The fill's own opacity goes on the object (see `convert_path`).
    let _ = opacity;
    match paint {
        usvg::Paint::Color(c) => Fill::Solid(rgb(*c)),
        usvg::Paint::LinearGradient(g) => {
            let stops = convert_stops(g.stops());
            // Angle from the gradient vector, mapped through the SVG transform
            // and the page flip (which negates the Y component).
            let t = to_page * to_affine(g.transform());
            let a = t * Point::new(g.x1() as f64, g.y1() as f64);
            let b = t * Point::new(g.x2() as f64, g.y2() as f64);
            let angle = (b - a).atan2().to_degrees();
            // Where the gradient's line lies, not only its angle: a line
            // across part of the object came in spread over all of it.
            let (p1, p2) = (
                Point::new(g.x1() as f64, g.y1() as f64),
                Point::new(g.x2() as f64, g.y2() as f64),
            );
            let mut across =
                t * (p1 + tracedraw_core::geometry::Vec2::new(-(p2.y - p1.y), p2.x - p1.x));
            // Reflect or repeat beyond the line: the line stretched over
            // the whole object, the colours run there that many times.
            let d = p2 - p1;
            let along = |u: Point| (u - p1).dot(d) / d.hypot2();
            let (mut a, mut b) = (a, b);
            let mut cycles = None;
            if let Some((k0, k1, repeat)) = spread_cycles(g.spread_method(), bounds, t, along) {
                let (sa, sb, sk) = (a, b, across);
                a = sa + (sb - sa) * k0;
                b = sa + (sb - sa) * k1;
                across = a + (sk - sa) * (k1 - k0);
                cycles = Some((repeat, (k1 - k0) as u32));
            }
            let mut f = Fountain {
                kind: FountainKind::Linear,
                stops,
                angle,
                offset: Point::ZERO,
                edge_pad: 0.0,
                ..Default::default()
            };
            if let Some((repeat, n)) = cycles {
                f.repeat = repeat;
                f.repeats = n;
            }
            crate::place_fountain(Fill::Fountain(f), Some([a, b, across]), bounds)
        }
        usvg::Paint::RadialGradient(g) => {
            let stops = convert_stops(g.stops());
            let t = to_page * to_affine(g.transform());
            let c = t * Point::new(g.cx() as f64, g.cy() as f64);
            let centre = bounds.center();
            let off = if bounds.width() > 0.0 && bounds.height() > 0.0 {
                Point::new(
                    ((c.x - centre.x) / (bounds.width() / 2.0)).clamp(-1.0, 1.0),
                    ((c.y - centre.y) / (bounds.height() / 2.0)).clamp(-1.0, 1.0),
                )
            } else {
                Point::ZERO
            };
            // The circle where it lies, with its size (only its centre
            // was kept, the circle then as big as the object).
            let mut r = g.r().get() as f64;
            let centre = Point::new(g.cx() as f64, g.cy() as f64);
            // Reflect or repeat beyond the circle: the circle grown over
            // the whole object, the colours run there that many times.
            let mut f = Fountain {
                kind: FountainKind::Radial,
                stops,
                angle: 0.0,
                offset: off,
                edge_pad: 0.0,
                ..Default::default()
            };
            if r > 0.0 {
                let out = |u: Point| (u - centre).hypot() / r;
                if let Some((_, k1, repeat)) = spread_cycles(g.spread_method(), bounds, t, out) {
                    r *= k1;
                    f.repeat = repeat;
                    f.repeats = k1 as u32;
                }
            }
            let frame = (r > 0.0).then(|| {
                [
                    c,
                    t * (centre + tracedraw_core::geometry::Vec2::new(r, 0.0)),
                    t * (centre + tracedraw_core::geometry::Vec2::new(0.0, r)),
                ]
            });
            crate::place_fountain(Fill::Fountain(f), frame, bounds)
        }
        usvg::Paint::Pattern(_) => Fill::Solid(Color::rgb8(128, 128, 128)),
    }
}

/// An SVG pattern as a vector pattern: the objects of its tile in the
/// tile's millimetres (Y up, from its bottom left corner) and the tiles
/// placed, turned and slanted on the page as the pattern's transform and
/// `t` (the painted object's user space to the page) put them. `None`
/// when the tile holds nothing that converts or cannot be placed so.
fn convert_pattern(patt: &usvg::Pattern, t: Affine, ids: &mut IdSource) -> Option<Fill> {
    let r = patt.rect();
    let (x, y, w, h) = (r.x() as f64, r.y() as f64, r.width() as f64, r.height() as f64);
    // The tile's content (origin at the tile's top left corner, Y down)
    // to the page.
    let content = t * to_affine(patt.transform()) * Affine::translate((x, y));
    // Content to the tile's own space with Y up, unless the pattern is
    // mirrored on the page, where the content's Y down is already up.
    let flip = Affine::translate((0.0, h)) * Affine::scale_non_uniform(1.0, -1.0);
    let local = if (content * flip.inverse()).determinant() > 0.0 {
        flip
    } else {
        Affine::IDENTITY
    };
    // The tile's space to the page: offset, turn, slant and scale.
    let n = content * local.inverse();
    let [a, b, c, d, e, f] = n.as_coeffs();
    let sx = a.hypot(b);
    if sx < 1e-12 || n.determinant() <= 0.0 {
        return None;
    }
    let turn = b.atan2(a);
    let (cos, sin) = (turn.cos(), turn.sin());
    let along = c * cos + d * sin;
    let sy = -c * sin + d * cos;
    let slant = (along / sy).atan().to_degrees();
    if !(sy > 1e-12 && slant.abs() < 89.0) {
        return None;
    }
    let to_tile = Affine::scale_non_uniform(sx, sy) * local;
    let mut shapes = Vec::new();
    pattern_shapes(
        patt.root(),
        to_affine(patt.root().transform()),
        to_tile,
        ids,
        &mut shapes,
    );
    if shapes.is_empty() {
        return None;
    }
    let tile = Size::new(
        (w * sx).max(tracedraw_core::Pattern::MIN_TILE_MM),
        (h * sy).max(tracedraw_core::Pattern::MIN_TILE_MM),
    );
    Some(Fill::Pattern(tracedraw_core::Pattern::Vector {
        shapes,
        tile,
        placement: tracedraw_core::style::PatternPlacement {
            offset_x: e,
            offset_y: f,
            rotation: turn.to_degrees(),
            skew: slant,
            ..Default::default()
        },
    }))
}

/// The objects of a pattern's tile under `g`, `acc` the transform of the
/// groups above them from the tile's content and `to_tile` the content to
/// the tile's millimetres. The groups' transforms are followed here, not
/// the absolute ones the parser keeps: those miss the scale it puts on a
/// tile's content for a view box or the object's box.
fn pattern_shapes(
    g: &usvg::Group,
    acc: Affine,
    to_tile: Affine,
    ids: &mut IdSource,
    out: &mut Vec<Shape>,
) {
    for node in g.children() {
        match node {
            usvg::Node::Group(cg) => {
                let start = out.len();
                pattern_shapes(cg, acc * to_affine(cg.transform()), to_tile, ids, out);
                let opacity = cg.opacity().get() as f64;
                if opacity < 1.0 {
                    for s in &mut out[start..] {
                        s.opacity *= opacity;
                    }
                }
            }
            usvg::Node::Path(p) => {
                let own = to_affine(p.abs_transform());
                if own.determinant().abs() > 1e-12 {
                    out.extend(convert_path(p, to_tile * acc * own.inverse(), ids));
                }
            }
            usvg::Node::Image(img) => {
                let own = to_affine(img.abs_transform());
                if own.determinant().abs() > 1e-12 {
                    out.extend(convert_image(img, to_tile * acc * own.inverse(), ids));
                }
            }
            usvg::Node::Text(_) => {}
        }
    }
}

/// For a gradient that reflects or repeats past its line or circle
/// (`spreadMethod`), the stretch of the gradient that covers the object
/// whose box on the page is `bounds`: the first and last cycle (`k0` not
/// after 0, `k1` not before 1, as many cycles as [`Fountain::MAX_REPEATS`]
/// at most) and how the colours repeat. `t` places the gradient's space
/// on the page and `param` is where a point of that space falls on the
/// gradient (0 at its start, 1 at its end). `None` when the gradient pads
/// or already covers the object: it then keeps its line, its end colours
/// beyond it.
fn spread_cycles(
    spread: usvg::SpreadMethod,
    bounds: Rect,
    t: Affine,
    param: impl Fn(Point) -> f64,
) -> Option<(f64, f64, tracedraw_core::style::FountainRepeat)> {
    use tracedraw_core::style::FountainRepeat;
    let repeat = match spread {
        usvg::SpreadMethod::Pad => return None,
        usvg::SpreadMethod::Reflect => FountainRepeat::Mirror,
        usvg::SpreadMethod::Repeat => FountainRepeat::Repeat,
    };
    if t.determinant().abs() < 1e-12 {
        return None;
    }
    let inv = t.inverse();
    let corners = [
        Point::new(bounds.x0, bounds.y0),
        Point::new(bounds.x1, bounds.y0),
        Point::new(bounds.x0, bounds.y1),
        Point::new(bounds.x1, bounds.y1),
    ];
    let ts: Vec<f64> = corners.iter().map(|c| param(inv * *c)).collect();
    let lo = ts.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = ts.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if !(lo.is_finite() && hi.is_finite()) || (lo >= -1e-9 && hi <= 1.0 + 1e-9) {
        return None;
    }
    let mut k0 = lo.floor().min(0.0);
    let k1 = hi.ceil().max(1.0);
    // A reflected run starts each even cycle forward, as the first one.
    if repeat == FountainRepeat::Mirror && (k0 as i64) % 2 != 0 {
        k0 -= 1.0;
    }
    (k1 - k0 <= f64::from(Fountain::MAX_REPEATS)).then_some((k0, k1, repeat))
}

fn convert_stops(stops: &[usvg::Stop]) -> Vec<Stop> {
    let mut out: Vec<Stop> = stops
        .iter()
        .map(|s| Stop {
            opacity: s.opacity().get(),
            ..Stop::new(s.offset().get() as f64, rgb(s.color()))
        })
        .collect();
    if out.len() < 2 {
        let c = out.first().map(|s| s.color).unwrap_or(Color::BLACK);
        out = vec![Stop::new(0.0, c), Stop::new(1.0, c)];
    }
    out
}

fn convert_stroke(s: &usvg::Stroke, t: Affine, bounds: Rect) -> Stroke {
    // A gradient outline keeps its gradient as the outline's own fill,
    // placed as a fill's (it came in as its first colour alone).
    let fill = match s.paint() {
        usvg::Paint::LinearGradient(_) | usvg::Paint::RadialGradient(_) => {
            match convert_paint(s.paint(), 1.0, bounds, t) {
                f @ Fill::Fountain(_) => Some(Box::new(f)),
                _ => None,
            }
        }
        _ => None,
    };
    let color = match s.paint() {
        usvg::Paint::Color(c) => rgb(*c),
        usvg::Paint::LinearGradient(g) => g
            .stops()
            .first()
            .map(|st| rgb(st.color()))
            .unwrap_or(Color::BLACK),
        usvg::Paint::RadialGradient(g) => g
            .stops()
            .first()
            .map(|st| rgb(st.color()))
            .unwrap_or(Color::BLACK),
        usvg::Paint::Pattern(_) => Color::BLACK,
    };
    // Uniform scale of the transform, for the stroke width.
    let scale = (t.as_coeffs()[0].abs() * t.as_coeffs()[3].abs()).sqrt();
    let width = (s.width().get() as f64 * scale).max(Stroke::HAIRLINE);
    let cap = match s.linecap() {
        usvg::LineCap::Butt => LineCap::Butt,
        usvg::LineCap::Round => LineCap::Round,
        usvg::LineCap::Square => LineCap::Square,
    };
    // The dash offset (`stroke-dashoffset`) goes into the pattern.
    let dash = s
        .dasharray()
        .map(|d| {
            let w = s.width().get() as f64;
            let dash: Vec<f64> = d.iter().map(|v| *v as f64 / w).collect();
            crate::dash_from_offset(&dash, s.dashoffset() as f64 / w, cap == LineCap::Butt)
        })
        .unwrap_or_default();
    Stroke {
        color,
        width,
        cap,
        join: match s.linejoin() {
            usvg::LineJoin::Miter | usvg::LineJoin::MiterClip => LineJoin::Miter,
            usvg::LineJoin::Round => LineJoin::Round,
            usvg::LineJoin::Bevel => LineJoin::Bevel,
        },
        dash,
        miter_limit: Stroke::miter_angle_from_ratio(s.miterlimit().get() as f64),
        fill,
        ..Default::default()
    }
}

fn convert_image(img: &usvg::Image, to_page: Affine, ids: &mut IdSource) -> Option<Shape> {
    if !img.is_visible() {
        return None;
    }
    let (png, width_px, height_px) = match img.kind() {
        usvg::ImageKind::PNG(data) => {
            let data: Arc<Vec<u8>> = data.clone();
            let (w, h) = png_size(&data)?;
            // A wrong chunk checksum, which browsers pass over, is
            // written again; the picture went missing.
            let png = tracedraw_core::png_repair::with_sound_checksums(&data)
                .unwrap_or_else(|| data.as_ref().clone());
            (png, w, h)
        }
        // A JPEG, GIF or WebP picture becomes a PNG, as the document
        // keeps its bitmaps; they were left out, so a drawing with
        // photographs in it opened without them (#5651).
        usvg::ImageKind::JPEG(data) | usvg::ImageKind::GIF(data) | usvg::ImageKind::WEBP(data) => {
            decoded_png(data)?
        }
        // A drawing inside the drawing is not read.
        usvg::ImageKind::SVG(_) => return None,
    };
    let t = to_page * to_affine(img.abs_transform());
    let sz = img.size();
    let (w, h) = (sz.width() as f64, sz.height() as f64);
    let r = Rect::new(0.0, 0.0, w, h);
    // Upright (the page's Y flip and scales alone): the box on the page.
    // Turned, slanted or mirrored: the picture in its own box, placed by
    // the transform, top row up; the box round it lost the turn.
    let c = t.as_coeffs();
    let upright = c[1].abs() < 1e-9 && c[2].abs() < 1e-9 && c[0] > 0.0 && c[3] < 0.0;
    let (rect, place) = if upright {
        (t.transform_rect_bbox(r), Affine::IDENTITY)
    } else {
        (r, t * Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, h]))
    };
    let mut shape = Shape::new(
        ShapeId(ids.shape().0),
        ShapeKind::Bitmap {
            rect,
            width_px,
            height_px,
            png: png.into(),
            fx: None,
        },
    );
    shape.transform = place;
    shape.stroke = None;
    if !img.id().is_empty() {
        shape.name = Some(img.id().to_string());
    }
    Some(shape)
}

/// The most pixels a picture of an SVG file may have to be decoded.
const MAX_PICTURE_PIXELS: u64 = 120_000_000;

/// A JPEG, GIF (its first frame) or WebP picture as a PNG with its size
/// in pixels; `None` when it does not decode or is too large.
fn decoded_png(data: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let reader = || {
        image::ImageReader::new(std::io::Cursor::new(data))
            .with_guessed_format()
            .ok()
    };
    let (w, h) = reader()?.into_dimensions().ok()?;
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PICTURE_PIXELS {
        return None;
    }
    let img = reader()?.decode().ok()?.to_rgba8();
    let png = crate::svg::encode_png(w, h, img.as_raw());
    (!png.is_empty()).then_some((png, w, h))
}

/// Width and height from a PNG header (IHDR).
fn png_size(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 24 || &data[1..4] != b"PNG" {
        return None;
    }
    let w = u32::from_be_bytes([data[16], data[17], data[18], data[19]]);
    let h = u32::from_be_bytes([data[20], data[21], data[22], data[23]]);
    Some((w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PNG whose image data fails its checksum, which browsers draw,
    /// comes in with the checksum written again; it went missing.
    #[test]
    fn a_picture_with_a_wrong_checksum_comes_in() {
        use base64::Engine as _;
        let mut png = crate::svg::encode_png(2, 2, &[255, 0, 0, 255].repeat(4));
        let idat = png.windows(4).position(|w| w == b"IDAT").expect("data chunk");
        let len = u32::from_be_bytes(png[idat - 4..idat].try_into().unwrap()) as usize;
        png[idat + 4 + len] ^= 0xff;
        let b64 = base64::engine::general_purpose::STANDARD.encode(&png);
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><image href="data:image/png;base64,{b64}" width="10" height="10"/></svg>"#);
        let mut ids = IdSource::default();
        let out = parse(&svg, &mut ids).expect("parses");
        let pic = out.shapes.iter().find_map(|s| match &s.kind {
            ShapeKind::Bitmap { png, .. } => Some(png.clone()),
            _ => None,
        });
        let pic = pic.expect("the picture comes in");
        assert_eq!(tracedraw_core::png_repair::with_sound_checksums(&pic), None);
        assert!(image::load_from_memory(&pic).is_ok());
    }

    /// #6553: colours given as `light-dark(light, dark)` in a style, as
    /// diagram editors write them over the plain attribute, come in as
    /// their light colour; the reader took them as black, so white label
    /// boxes came in black and an outline given only so was lost.
    #[test]
    fn light_dark_colours_come_in_as_their_light_colour() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="80" viewBox="0 0 100 80"><rect x="10" y="10" width="30" height="20" fill="#FFFFFF" style="fill: light-dark(rgb(255, 255, 255), rgb(18, 18, 18));"/><path d="M10 50 H90" fill="none" style="stroke: light-dark(rgb(0, 176, 80), rgb(11, 162, 80)); stroke-width: 5"/></svg>"##;
        let mut ids = IdSource::default();
        let out = parse(svg, &mut ids).expect("parses");
        assert_eq!(out.shapes.len(), 2);
        let rgb = |c: tracedraw_core::Color| c.to_rgb8();
        match &out.shapes[0].fill {
            tracedraw_core::Fill::Solid(c) => assert_eq!(rgb(*c), [255, 255, 255]),
            f => panic!("a white fill, not {f:?}"),
        }
        let st = out.shapes[1].stroke.as_ref().expect("the green outline");
        assert_eq!(rgb(st.color), [0, 176, 80]);
        assert_eq!(
            light_scheme_colours("a light-dark(red, blue) b light-dark(x"),
            "a red b light-dark(x"
        );
    }

    /// `stroke-dashoffset` starts the dashes that far along the pattern;
    /// it was dropped, so they started at its start.
    #[test]
    fn a_dash_offset_goes_into_the_pattern() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="80" viewBox="0 0 100 80"><path d="M10 20 H90" stroke="black" stroke-width="2" stroke-dasharray="8 4" stroke-dashoffset="5"/></svg>"#;
        let mut ids = IdSource::default();
        let out = parse(svg, &mut ids).expect("parses");
        let st = out.shapes[0].stroke.as_ref().expect("an outline");
        assert_eq!(st.dash, vec![1.5, 2.0, 2.5, 0.0]);
    }

    /// #5651: pictures stored as JPEG, GIF or WebP come in as bitmaps,
    /// in their place and at their size, like PNG ones.
    #[test]
    fn jpeg_gif_and_webp_pictures_are_read() {
        use base64::Engine as _;
        let px = image::RgbImage::from_fn(8, 4, |x, _| image::Rgb([if x < 4 { 250 } else { 10 }, 20, 30]));
        for (format, mime) in [
            (image::ImageFormat::Jpeg, "image/jpeg"),
            (image::ImageFormat::Gif, "image/gif"),
            (image::ImageFormat::WebP, "image/webp"),
        ] {
            let mut bytes = std::io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgb8(px.clone())
                .write_to(&mut bytes, format)
                .expect("encodes");
            let b64 = base64::engine::general_purpose::STANDARD.encode(bytes.into_inner());
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="96" height="96" viewBox="0 0 96 96"><image id="photo" x="24" y="48" width="48" height="24" xlink:href="data:{mime};base64,{b64}"/></svg>"#
            );
            let mut ids = IdSource::default();
            let out = parse(&svg, &mut ids).expect("parses");
            assert_eq!(out.shapes.len(), 1, "{mime}");
            // The picture, in the group its id makes.
            let picture = match &out.shapes[0].kind {
                ShapeKind::Group { children } => &children[0],
                _ => &out.shapes[0],
            };
            let ShapeKind::Bitmap { rect, width_px, height_px, png, .. } = &picture.kind else {
                panic!("{mime}: not a bitmap");
            };
            assert_eq!((*width_px, *height_px), (8, 4), "{mime}");
            let mm = 25.4 / 96.0;
            assert!((rect.x0 - 24.0 * mm).abs() < 1e-6 && (rect.width() - 48.0 * mm).abs() < 1e-6);
            assert!((rect.y1 - 48.0 * mm).abs() < 1e-6 && (rect.height() - 24.0 * mm).abs() < 1e-6);
            let back = image::load_from_memory(png).expect("a PNG").to_rgba8();
            assert!(back.get_pixel(1, 1)[0] > 200 && back.get_pixel(6, 1)[0] < 60, "{mime}");
        }
        // A picture that does not decode is left out, the rest is read.
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96"><image width="10" height="10" href="data:image/jpeg;base64,/9j/4AAQSkZJRg=="/><rect width="10" height="10"/></svg>"#;
        let mut ids = IdSource::default();
        let out = parse(svg, &mut ids).expect("parses");
        assert!(out.shapes.iter().all(|s| !matches!(s.kind, ShapeKind::Bitmap { .. })));
    }

    /// #5651: a picture under a mask that is a picture of the same place
    /// (colours and transparency kept apart) comes in with the mask as
    /// its transparency.
    #[test]
    fn a_picture_mask_becomes_the_pictures_transparency() {
        use base64::Engine as _;
        let b64 = |img: image::DynamicImage, format| {
            let mut bytes = std::io::Cursor::new(Vec::new());
            img.write_to(&mut bytes, format).expect("encodes");
            base64::engine::general_purpose::STANDARD.encode(bytes.into_inner())
        };
        let photo = image::RgbImage::from_pixel(8, 4, image::Rgb([200, 30, 30]));
        let mask = image::GrayImage::from_fn(8, 4, |x, _| image::Luma([if x < 4 { 255 } else { 0 }]));
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="96" height="96" viewBox="0 0 96 96"><defs><mask id="m"><g transform="matrix(3,0,0,3,24,48)"><image width="8" height="4" xlink:href="data:image/png;base64,{}"/></g></mask></defs><g mask="url(#m)"><g transform="matrix(3,0,0,3,24,48)"><image id="photo" width="8" height="4" xlink:href="data:image/jpeg;base64,{}"/></g></g></svg>"#,
            b64(image::DynamicImage::ImageLuma8(mask), image::ImageFormat::Png),
            b64(image::DynamicImage::ImageRgb8(photo), image::ImageFormat::Jpeg),
        );
        let mut ids = IdSource::default();
        let out = parse(&svg, &mut ids).expect("parses");
        fn bitmap(s: &Shape) -> Option<&Shape> {
            match &s.kind {
                ShapeKind::Bitmap { .. } => Some(s),
                ShapeKind::Group { children } => children.iter().find_map(bitmap),
                _ => None,
            }
        }
        let picture = out.shapes.iter().find_map(bitmap).expect("the picture");
        let ShapeKind::Bitmap { png, .. } = &picture.kind else {
            unreachable!()
        };
        let px = image::load_from_memory(png).expect("a PNG").to_rgba8();
        assert_eq!(px.get_pixel(1, 1)[3], 255, "kept where the mask is white");
        assert_eq!(px.get_pixel(6, 2)[3], 0, "cleared where it is black");
        assert!(px.get_pixel(1, 1)[0] > 150);
    }

    #[test]
    fn rect_and_gradient_round_trip_to_page_space() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="96" height="192" viewBox="0 0 96 192">
            <defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="#f00"/><stop offset="1" stop-color="#00f"/></linearGradient></defs>
            <g id="layer"><rect id="r" x="0" y="0" width="48" height="48" fill="url(#g)" stroke="#000" stroke-width="2"/>
            <circle cx="48" cy="144" r="24" fill="#0f0"/></g>
        </svg>"##;
        let mut ids = IdSource::default();
        let out = parse(svg, &mut ids).unwrap();
        assert!((out.size.width - 25.4).abs() < 1e-6 && (out.size.height - 50.8).abs() < 1e-6);
        assert_eq!(out.shapes.len(), 1);
        let ShapeKind::Group { children } = &out.shapes[0].kind else {
            panic!("expected a group");
        };
        assert_eq!(children.len(), 2);
        // The rect sits at the top-left of the SVG: in page space its top is at y = 50.8.
        let b = children[0].bounds();
        assert!((b.x0).abs() < 1e-6 && (b.y1 - 50.8).abs() < 1e-6, "{b:?}");
        assert!((b.width() - 12.7).abs() < 1e-6);
        assert!(matches!(children[0].fill, Fill::Fountain(_)));
        let st = children[0].stroke.as_ref().unwrap();
        assert!((st.width - 2.0 * PX_TO_MM).abs() < 1e-6);
        assert_eq!(children[0].name.as_deref(), Some("r"));
        assert_eq!(children[1].fill, Fill::Solid(Color::rgb8(0, 255, 0)));
    }

    /// A radial gradient centred on its object comes in centred, in a
    /// file measured in millimetres and in one whose object is moved by
    /// a transform: the centre was placed without the viewBox scale and
    /// the transforms, and landed in a corner of the object.
    #[test]
    fn a_radial_gradient_keeps_its_centre() {
        let grad = r##"<defs><radialGradient id="g" gradientUnits="userSpaceOnUse" cx="50" cy="40" r="30"><stop offset="0" stop-color="#ff0"/><stop offset="1" stop-color="#080"/></radialGradient></defs>"##;
        for body in [
            r##"<path d="M20 60L80 60L80 20L20 20Z" fill="url(#g)"/>"##,
            r##"<g transform="translate(30 10) scale(0.5 2)"><path d="M20 60L80 60L80 20L20 20Z" fill="url(#g)"/></g>"##,
        ] {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="150mm" viewBox="0 0 200 150">{grad}{body}</svg>"##
            );
            let mut ids = IdSource::default();
            let out = parse(&svg, &mut ids).unwrap();
            let mut s = &out.shapes[0];
            while let ShapeKind::Group { children } = &s.kind {
                s = &children[0];
            }
            let Fill::Fountain(f) = &s.fill else {
                panic!("{:?}", s.fill);
            };
            assert_eq!(f.kind, FountainKind::Radial);
            assert!(
                f.offset.x.abs() < 0.01 && f.offset.y.abs() < 0.01,
                "{body}: centre off by {:?}",
                f.offset
            );
        }
        // Off centre: a quarter of the width to the right of the middle.
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="150mm" viewBox="0 0 200 150">{}<path d="M5 60L65 60L65 20L5 20Z" fill="url(#g)"/></svg>"##,
            grad
        );
        let mut ids = IdSource::default();
        let out = parse(&svg, &mut ids).unwrap();
        let Fill::Fountain(f) = &out.shapes[0].fill else {
            panic!("{:?}", out.shapes[0].fill);
        };
        assert!(
            (f.offset.x - 0.5).abs() < 0.01 && f.offset.y.abs() < 0.01,
            "{:?}",
            f.offset
        );
    }

    /// Objects inside `<a>` come in with the link's address, a lone
    /// object carrying it itself, several as a linked group; what the
    /// SVG export writes for linked objects reads back (#2191).
    #[test]
    fn links_around_objects_are_read() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="96" height="96">
            <a href="https://example.com/one"><rect x="0" y="0" width="10" height="10" fill="#f00"/></a>
            <a xlink:href="mailto:a@b.c" id="mail">
              <rect x="20" y="0" width="10" height="10" fill="#0f0"/>
              <rect x="40" y="0" width="10" height="10" fill="#00f"/>
            </a >
            <rect x="60" y="0" width="10" height="10" fill="#000"/>
        </svg>"##;
        let mut ids = IdSource::default();
        let out = parse(svg, &mut ids).unwrap();
        assert_eq!(out.shapes.len(), 3);
        let one = &out.shapes[0];
        assert!(matches!(one.kind, ShapeKind::Path { .. }), "{:?}", one.kind);
        assert_eq!(one.link.as_deref(), Some("https://example.com/one"));
        assert_eq!(one.name, None, "no name from the id made for the link");
        let two = &out.shapes[1];
        assert!(matches!(&two.kind, ShapeKind::Group { children } if children.len() == 2));
        assert_eq!(two.link.as_deref(), Some("mailto:a@b.c"));
        assert_eq!(two.name.as_deref(), Some("mail"));
        assert_eq!(out.shapes[2].link, None);
    }

    /// A file of 50 000 nested groups is refused before the XML reader
    /// sees it: the reader's recursion ran the stack out, which cannot
    /// be caught, and closed the program. Drawings nested a hundred
    /// deep are read whole, and the count skips what is not an element.
    #[test]
    fn deeply_nested_elements_are_refused_not_a_crash() {
        let nested = |depth: usize| {
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">{}<rect x="1" y="1" width="10" height="10"/>{}</svg>"#,
                "<g>".repeat(depth),
                "</g>".repeat(depth)
            )
        };
        let mut ids = IdSource::default();
        let Err(err) = parse(&nested(50_000), &mut ids) else {
            panic!("a file nested 50 000 deep was read");
        };
        assert!(err.contains("50001 elements deep"), "{err}");
        let imp = parse(&nested(100), &mut ids).expect("a hundred deep is fine");
        let mut shape = &imp.shapes[0];
        while let ShapeKind::Group { children } = &shape.kind {
            shape = &children[0];
        }
        assert!(
            matches!(shape.kind, ShapeKind::Path { .. }),
            "{:?}",
            shape.kind
        );
        // Comments, CDATA, the prologue, the document type, attribute
        // values and self-closing tags hold no elements.
        let text = r#"<?xml version="1.0"?><!DOCTYPE svg [ <!ENTITY a "<g><g>"> ]>
<!-- <g><g><g> --><svg title="<g><g>" xmlns="http://www.w3.org/2000/svg"><g><![CDATA[<g><g><g>]]><rect/><path d='M 0 0'/></g></svg>"#;
        assert_eq!(element_depth(text), 2);
        // The svg, three groups and a self-closing rect.
        assert_eq!(element_depth(&nested(3)), 4);
    }

    /// A turned, slanted or mirrored picture comes in turned: it came in
    /// upright, stretched over the box round it. An upright one keeps
    /// its box on the page with no transform.
    #[test]
    fn a_turned_picture_keeps_its_turn() {
        use tracedraw_core::Document;
        let png = crate::svg::encode_png(
            2,
            2,
            &[
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
            ],
        );
        for place in [
            Affine::IDENTITY,
            Affine::rotate_about(0.4, Point::new(60.0, 55.0)),
            Affine::new([1.0, 0.0, 0.5, 1.0, 0.0, 0.0]),
            Affine::new([-1.0, 0.0, 0.0, 1.0, 150.0, 0.0]),
        ] {
            let mut doc = Document::new("t", tracedraw_core::Size::new(200.0, 150.0));
            let mut b = Shape::new(
                ShapeId(1),
                ShapeKind::Bitmap {
                    rect: Rect::new(30.0, 30.0, 90.0, 80.0),
                    width_px: 2,
                    height_px: 2,
                    png: png.clone().into(),
                    fx: None,
                },
            );
            b.stroke = None;
            b.transform = place;
            let want = b.page_path();
            doc.pages[0].layers[0].shapes.push(b);
            let svg = crate::svg::page_to_svg(&doc, 0);
            let mut ids = IdSource::default();
            let out = parse(&svg, &mut ids).unwrap();
            let mut s = &out.shapes[0];
            while let ShapeKind::Group { children } = &s.kind {
                s = &children[0];
            }
            assert!(matches!(s.kind, ShapeKind::Bitmap { .. }), "{:?}", s.kind);
            if place == Affine::IDENTITY {
                assert_eq!(s.transform, Affine::IDENTITY);
            }
            // The same corners, the picture's top-left one first.
            let corners = |p: &BezPath| -> Vec<Point> {
                p.elements()
                    .iter()
                    .filter_map(|e| e.end_point())
                    .take(4)
                    .collect()
            };
            let got = s.page_path();
            let (a, g) = (corners(&want), corners(&got));
            let near = |p: &Point| g.iter().any(|q| (*p - *q).hypot() < 0.01);
            assert!(a.iter().all(near), "{place:?}: {a:?} vs {g:?}");
            // The top-left pixel (red) where it was: the corner the
            // picture's local top-left goes to.
            let top_left = |s: &Shape| {
                let ShapeKind::Bitmap { rect, .. } = &s.kind else {
                    unreachable!()
                };
                s.transform * Point::new(rect.x0, rect.y1)
            };
            let tl = (top_left(s) - place * Point::new(30.0, 80.0)).hypot();
            assert!(tl < 0.01, "{place:?}: top-left off by {tl}");
        }
    }

    /// A long style sheet reads in a moment and still styles the drawing:
    /// it is read in pieces of whole rules, in order, so a later rule
    /// still beats an earlier one. A sheet of 20 000 rules took 9 seconds
    /// to read, twice per import.
    #[test]
    fn a_long_style_sheet_reads_quickly_and_keeps_its_cascade() {
        let mut css = String::from("@media print { .c1 { fill: #ff0000 } }\n/* } { */\n");
        for i in 0..20_000 {
            css += &format!(".c{i} {{ fill: #{:06x} }}\n", i * 7);
        }
        css += "svg > rect.k { fill: #abcdef }\n.c5 { fill: #123456 }\n";
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><style><![CDATA[{css}]]></style>
            <rect class="c5" width="10" height="10"/><rect class="c19999" x="20" width="10" height="10"/>
            <rect class="c1" x="40" width="10" height="10"/><rect class="k" x="60" width="10" height="10"/></svg>"#
        );
        let t = std::time::Instant::now();
        let out = parse(&svg, &mut IdSource::default()).unwrap();
        assert!(t.elapsed().as_secs() < 30, "{:?}", t.elapsed());
        let fills: Vec<&Fill> = out.shapes.iter().map(|s| &s.fill).collect();
        assert_eq!(
            fills,
            [
                &Fill::Solid(Color::rgb8(0x12, 0x34, 0x56)),
                &Fill::Solid(Color::rgb8(0x02, 0x22, 0xd9)),
                &Fill::Solid(Color::rgb8(0, 0, 7)),
                &Fill::Solid(Color::rgb8(0xab, 0xcd, 0xef)),
            ]
        );
    }

    /// Style sheets are cut only after rules that close at the outermost
    /// level, never inside a block, a comment or a string.
    #[test]
    fn style_sheets_are_cut_between_whole_rules() {
        let css = "a { x: 1 } @media p { b { y: 2 } } /* } */ c[d=\"}\"] { z: 3 } e { w: 4 }";
        let pieces = css_pieces(css, 1);
        assert_eq!(pieces.concat(), css);
        assert_eq!(
            pieces,
            [
                "a { x: 1 }",
                " @media p { b { y: 2 } }",
                " /* } */ c[d=\"}\"] { z: 3 }",
                " e { w: 4 }"
            ]
        );
        assert_eq!(css_pieces(css, 1000), [css]);
        let short = "<svg xmlns=\"http://www.w3.org/2000/svg\"><style>a{fill:red}</style></svg>";
        assert!(matches!(
            split_style_sheets(short),
            std::borrow::Cow::Borrowed(_)
        ));
    }
}

#[cfg(test)]
mod clip_tests {
    use super::*;
    use tracedraw_core::document::ShapeKind;

    #[test]
    fn clip_paths_follow_the_root_scale_and_become_clip_frames() {
        // Millimetre page with a mm viewBox: the root scale is 96/25.4.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="50mm" viewBox="0 0 100 50">
            <defs><clipPath id="c"><path d="M 60 10 H 80 V 30 H 60 Z"/></clipPath></defs>
            <g clip-path="url(#c)"><rect x="0" y="0" width="100" height="50" fill="#f00"/></g>
        </svg>"##;
        let mut ids = IdSource::default();
        let imp = parse(svg, &mut ids).expect("parse");
        assert_eq!(imp.shapes.len(), 1);
        match &imp.shapes[0].kind {
            ShapeKind::ClipFrame { frame, .. } => {
                let b = frame.bounds();
                // y is flipped: SVG y 10..30 on a 50 mm page is 20..40 up.
                assert!(
                    (b.x0 - 60.0).abs() < 1e-4 && (b.x1 - 80.0).abs() < 1e-4,
                    "{b:?}"
                );
                assert!(
                    (b.y0 - 20.0).abs() < 1e-4 && (b.y1 - 40.0).abs() < 1e-4,
                    "{b:?}"
                );
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_filled_open_path_with_no_outline_is_closed() {
        // The pin shapes of the schematic attached to #3322: filled, no
        // outline, no `Z`.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M0 0V5H3L5 2.5 3 0" fill="#ff0000"/><path d="M0 0L5 5" fill="#00ff00" stroke="#000"/></svg>"##;
        let out = parse(svg, &mut IdSource::default()).unwrap();
        assert_eq!(out.shapes.len(), 2);
        let ShapeKind::Path { path, closed } = &out.shapes[0].kind else {
            panic!("expected a path");
        };
        assert!(*closed);
        assert!(matches!(path.elements().last(), Some(PathEl::ClosePath)));
        assert_eq!(out.shapes[0].fill, Fill::Solid(Color::rgb8(255, 0, 0)));
        // With an outline the open end stays open.
        let ShapeKind::Path { path, .. } = &out.shapes[1].kind else {
            panic!("expected a path");
        };
        assert!(!path.elements().iter().any(|e| matches!(e, PathEl::ClosePath)));
    }
}

#[cfg(test)]
mod mask_tests {
    use super::*;
    use tracedraw_core::live::Effect;

    fn faded(imp: &Imported) -> &Shape {
        let [first] = imp.shapes.as_slice() else {
            panic!("{:#?}", imp.shapes);
        };
        let mut s = first;
        // The export's group round an object with effects.
        while let ShapeKind::Group { children } = &s.kind {
            let [c] = children.as_slice() else {
                panic!("{:#?}", imp.shapes);
            };
            s = c;
        }
        s
    }

    /// A mask drawn with shapes (a white rectangle with a black circle,
    /// a hole) comes in as the object's transparency: its shapes as a
    /// vector pattern, one tile over the mask's area, in the same place
    /// on the page. Such a mask was dropped and the object came in whole.
    #[test]
    fn a_mask_of_shapes_comes_in_as_the_transparency() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="80mm" viewBox="0 0 100 80"><defs><mask id="m"><rect x="0" y="0" width="100" height="80" fill="white"/><circle cx="50" cy="40" r="20" fill="black"/></mask></defs><rect x="10" y="10" width="80" height="60" fill="navy" mask="url(#m)"/></svg>"#;
        let mut ids = IdSource::default();
        let out = parse(svg, &mut ids).expect("parses");
        assert_eq!(out.shapes.len(), 1);
        let mask = out.shapes[0].effects.iter().find_map(|e| match e {
            tracedraw_core::live::Effect::Transparency { mask, .. } => Some(mask),
            _ => None,
        });
        let Some(Fill::Pattern(tracedraw_core::Pattern::Vector { shapes, tile, placement })) =
            mask
        else {
            panic!("{:?}", out.shapes[0].effects);
        };
        assert_eq!(shapes.len(), 2);
        // The mask's area: the whole picture, 100 by 80 mm (its default
        // area, a tenth more round the object, reaches past it).
        assert!(tile.width >= 96.0 && tile.height >= 72.0, "{tile:?}");
        // The circle in its place on the page: centred 50 mm across and
        // 40 mm up, 40 mm wide.
        let b = kurbo::Shape::bounding_box(&shapes[1].page_path());
        let (cx, cy) = (b.center().x + placement.offset_x, b.center().y + placement.offset_y);
        assert!((cx - 50.0).abs() < 1e-3 && (cy - 40.0).abs() < 1e-3, "{b:?} {placement:?}");
        assert!((b.width() - 40.0).abs() < 1e-3, "{b:?}");
        assert_eq!(shapes[1].fill, Fill::Solid(Color::BLACK));
    }

    /// A luminance mask painted with a gradient fades the object it
    /// masks: it comes in as the object's transparency. The object came
    /// in solid, the mask left out.
    #[test]
    fn a_gradient_mask_comes_in_as_a_transparency() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="50mm" viewBox="0 0 100 50">
            <defs>
              <linearGradient id="g" gradientUnits="userSpaceOnUse" x1="10" y1="0" x2="90" y2="0">
                <stop offset="0" stop-color="#fff"/><stop offset="1" stop-color="#000"/>
              </linearGradient>
              <mask id="m" maskUnits="userSpaceOnUse" x="-100" y="-100" width="300" height="300">
                <rect x="-100" y="-100" width="300" height="300" fill="url(#g)"/>
              </mask>
            </defs>
            <g mask="url(#m)"><rect x="10" y="10" width="80" height="30" fill="#c81e1e"/></g>
        </svg>"##;
        let mut ids = IdSource::default();
        let imp = parse(svg, &mut ids).expect("parse");
        let s = faded(&imp);
        let Some(Effect::Transparency { mask, target, .. }) = s.effects.first() else {
            panic!("{:?}", s.effects);
        };
        assert_eq!(*target, 2);
        let Fill::Fountain(f) = mask else {
            panic!("{mask:?}");
        };
        assert!(f.angle.abs() < 1.0, "{}", f.angle);
        assert_eq!(f.stops.first().unwrap().color.to_rgb8(), [255, 255, 255]);
        assert_eq!(f.stops.last().unwrap().color.to_rgb8(), [0, 0, 0]);
    }

    /// A transparency that fades across an object goes out to SVG as a
    /// mask, not as one flat opacity, and comes back as the same fade.
    #[test]
    fn a_fading_transparency_goes_out_and_back() {
        let mut doc = tracedraw_core::Document::default();
        let mut sq = Shape::new(
            ShapeId(1),
            ShapeKind::Rect {
                rect: Rect::new(20.0, 20.0, 120.0, 80.0),
                radius: 0.0,
                corners: None,
            },
        );
        sq.fill = Fill::Solid(tracedraw_core::Color::rgb8(200, 30, 30));
        sq.stroke = None;
        sq.effects.push(Effect::Transparency {
            mask: Fill::Fountain(Fountain {
                kind: FountainKind::Linear,
                stops: vec![
                    tracedraw_core::Stop::new(0.0, tracedraw_core::Color::rgb8(255, 255, 255)),
                    tracedraw_core::Stop::new(1.0, tracedraw_core::Color::rgb8(0, 0, 0)),
                ],
                angle: 90.0,
                ..Default::default()
            }),
            merge: Default::default(),
            target: 2,
        });
        doc.pages[0].layers[0].shapes.push(sq);
        let svg = crate::svg::page_to_svg(&doc, 0);
        assert!(svg.contains("<mask id=\"tmask"), "{svg}");
        assert!(!svg.contains("opacity=\"0.5"), "{svg}");
        let mut ids = IdSource::default();
        let imp = parse(&svg, &mut ids).expect("parse");
        let s = faded(&imp);
        assert_eq!(
            s.fill,
            Fill::Solid(tracedraw_core::Color::rgb8(200, 30, 30))
        );
        assert!((s.opacity - 1.0).abs() < 1e-9, "{}", s.opacity);
        let Some(Effect::Transparency {
            mask: Fill::Fountain(f),
            ..
        }) = s.effects.first()
        else {
            panic!("{:?}", s.effects);
        };
        assert!((f.angle - 90.0).abs() < 1.0, "{}", f.angle);
        assert_eq!(f.stops.first().unwrap().color.to_rgb8(), [255, 255, 255]);
        assert_eq!(f.stops.last().unwrap().color.to_rgb8(), [0, 0, 0]);
    }
}

#[cfg(test)]
mod paint_tests {
    use super::*;
    use tracedraw_core::style::FountainRepeat;

    fn shapes(body: &str) -> Vec<Shape> {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="80" viewBox="0 0 100 80">{body}</svg>"#
        );
        parse(&svg, &mut IdSource::default()).expect("parses").shapes
    }

    /// A drawing this program wrote, opened again: objects take their
    /// `data-name`, a bare number is no name, the wrapper round an object
    /// with effects and the layer bring no groups of their own, and a
    /// number something refers to keeps working. A group with a name
    /// from another program stays a named group.
    #[test]
    fn names_and_layers_of_an_exported_drawing_come_back() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="50mm" viewBox="0 0 100 50">
  <defs><linearGradient id="5" x1="0" x2="1"><stop offset="0" stop-color="red"/><stop offset="1" stop-color="blue"/></linearGradient></defs>
  <g id="2" data-name="Layer 1">
    <path id="2" data-name="Logo" d="M0 0H10V10H0Z" fill="url(#5)"/>
    <g id="6" data-effects="1"><g style="opacity:0.5"><path id="6" d="M20 0H30V10H20Z" fill="red"/></g></g>
    <path id="7" d="M40 0H50V10H40Z" fill="blue"/>
    <g id="Group_1" data-name="Group 1"><path d="M60 0H70V10H60Z"/><path d="M80 0H90V10H80Z"/></g>
  </g>
</svg>"##;
        let mut ids = IdSource::default();
        let out = parse(svg, &mut ids).expect("parses");
        let s = &out.shapes;
        assert_eq!(s.len(), 4, "{s:#?}");
        assert_eq!(s[0].name.as_deref(), Some("Logo"));
        assert!(matches!(s[0].fill, Fill::Fountain(_)), "{:?}", s[0].fill);
        assert!(matches!(s[1].kind, ShapeKind::Path { .. }), "{:?}", s[1].kind);
        assert_eq!(s[1].name, None);
        assert!((s[1].opacity - 0.5).abs() < 1e-6);
        assert_eq!(s[2].name, None);
        assert!(matches!(s[3].kind, ShapeKind::Group { .. }));
        assert_eq!(s[3].name.as_deref(), Some("Group 1"));
    }

    /// The page point of an SVG point of these drawings (px, Y down).
    fn page(x: f64, y: f64) -> Point {
        Point::new(x * PX_TO_MM, (80.0 - y) * PX_TO_MM)
    }

    /// `fill-opacity` and `stroke-opacity` were left out, so see-through
    /// shapes came in solid. One painted part: the object's opacity; both:
    /// the fill and the outline apart, each with its own, as SVG paints
    /// them one over the other.
    #[test]
    fn fill_and_stroke_opacity_are_kept() {
        let s = shapes(r#"<rect x="10" y="10" width="40" height="30" fill="red" fill-opacity="0.4"/>"#);
        assert_eq!(s.len(), 1);
        assert!((s[0].opacity - 0.4).abs() < 1e-6, "{}", s[0].opacity);
        let s = shapes(
            r#"<rect x="10" y="10" width="40" height="30" fill="red" fill-opacity="0.5" stroke="blue" stroke-width="4" stroke-opacity="0.25"/>"#,
        );
        let ShapeKind::Group { children } = &s[0].kind else {
            panic!("{:?}", s[0].kind);
        };
        assert_eq!(children.len(), 2);
        let (fill, outline) = (&children[0], &children[1]);
        assert!(fill.stroke.is_none() && matches!(fill.fill, Fill::Solid(_)));
        assert!((fill.opacity - 0.5).abs() < 1e-6, "{}", fill.opacity);
        assert!(outline.stroke.is_some() && matches!(outline.fill, Fill::None));
        assert!((outline.opacity - 0.25).abs() < 1e-6, "{}", outline.opacity);
        // Opaque, one object as before.
        let s = shapes(r#"<rect x="10" y="10" width="40" height="30" fill="red" stroke="blue"/>"#);
        assert!(matches!(s[0].kind, ShapeKind::Path { .. }) && s[0].opacity == 1.0);
    }

    /// A group's opacity goes on the group drawn as one, as SVG draws it:
    /// on each member, two overlapping members showed through each other.
    #[test]
    fn a_groups_opacity_is_drawn_on_the_whole_group() {
        let s = shapes(
            r#"<g opacity="0.5"><rect x="10" y="10" width="40" height="40" fill="red"/><rect x="30" y="30" width="40" height="40" fill="blue"/></g>"#,
        );
        assert_eq!(s.len(), 1);
        assert!((s[0].opacity - 0.5).abs() < 1e-6);
        assert!(s[0].group_look.is_some_and(|l| l.as_one), "{:?}", s[0].group_look);
    }

    /// Filters were left out, so blurred objects and drop shadows came in
    /// sharp and without the shadow. A blur of the object comes in as a
    /// blur, `feDropShadow` and the usual alpha-blur-offset-flood chain
    /// merged under the object as a shadow; other filters as before.
    #[test]
    fn blur_and_drop_shadow_filters_come_in_as_effects() {
        use tracedraw_core::live::Effect;
        let s = shapes(
            r#"<filter id="b"><feGaussianBlur stdDeviation="4"/></filter><rect x="10" y="10" width="40" height="30" fill="red" filter="url(#b)"/>"#,
        );
        let [Effect::GaussianBlur { radius, .. }] = s[0].effects.as_slice() else {
            panic!("{:?}", s[0].effects);
        };
        assert!((radius - 4.0 * PX_TO_MM).abs() < 1e-6, "{radius}");
        let s = shapes(
            r#"<filter id="d"><feDropShadow dx="3" dy="5" stdDeviation="2" flood-color="blue" flood-opacity="0.5"/></filter><rect x="10" y="10" width="40" height="30" fill="red" filter="url(#d)"/>"#,
        );
        let [Effect::OuterShadow { offset, color, opacity, blur, .. }] = s[0].effects.as_slice() else {
            panic!("{:?}", s[0].effects);
        };
        assert!((offset.x - 3.0 * PX_TO_MM).abs() < 1e-6 && (offset.y + 5.0 * PX_TO_MM).abs() < 1e-6, "{offset:?}");
        assert_eq!(color.to_rgb8(), [0, 0, 255]);
        assert!((opacity - 0.5).abs() < 1e-6 && (blur - 4.0 * PX_TO_MM).abs() < 1e-6);
        let s = shapes(
            r##"<filter id="c"><feGaussianBlur in="SourceAlpha" stdDeviation="3"/><feOffset dx="4" dy="4" result="o"/><feFlood flood-color="#008000" flood-opacity="0.6"/><feComposite in2="o" operator="in"/><feMerge><feMergeNode/><feMergeNode in="SourceGraphic"/></feMerge></filter><rect x="10" y="10" width="40" height="30" fill="red" filter="url(#c)"/>"##,
        );
        let [Effect::OuterShadow { offset, color, opacity, blur, .. }] = s[0].effects.as_slice() else {
            panic!("{:?}", s[0].effects);
        };
        assert!((offset.x - 4.0 * PX_TO_MM).abs() < 1e-6 && (offset.y + 4.0 * PX_TO_MM).abs() < 1e-6, "{offset:?}");
        assert_eq!(color.to_rgb8(), [0, 128, 0]);
        assert!((opacity - 0.6).abs() < 1e-6 && (blur - 6.0 * PX_TO_MM).abs() < 1e-6);
        // A filter this program has no effect for: nothing, as before.
        let s = shapes(
            r#"<filter id="t"><feTurbulence baseFrequency="0.1"/></filter><rect x="10" y="10" width="40" height="30" fill="red" filter="url(#t)"/>"#,
        );
        assert!(s.iter().all(|s| s.effects.is_empty()), "{:?}", s.iter().map(|s| &s.effects).collect::<Vec<_>>());
    }

    /// Shadows, glows, a blur and a soft edge written to SVG come back
    /// as they were: inner shadows and glows, outer glows and soft edges
    /// were left out on the way back in.
    #[test]
    fn exported_shadows_glows_and_soft_edges_come_back() {
        use tracedraw_core::geometry::Vec2;
        use tracedraw_core::live::Effect;
        let blue = Color::rgb8(0, 0, 255);
        let cases = vec![
            vec![Effect::OuterShadow { offset: Vec2::new(2.0, -1.0), color: blue, opacity: 0.5, blur: 3.0, merge: Default::default() }],
            vec![Effect::InnerShadow { offset: Vec2::new(1.0, -1.0), color: blue, opacity: 0.7, blur: 2.0, merge: Default::default(), spread: 0.0 }],
            vec![Effect::Glow { inner: false, color: blue, opacity: 0.8, blur: 3.0, merge: Default::default() }],
            vec![Effect::Glow { inner: true, color: blue, opacity: 0.8, blur: 3.0, merge: Default::default() }],
            vec![Effect::GaussianBlur { radius: 1.5, pins: Vec::new() }],
            vec![Effect::Feather { radius: 3.0 }],
        ];
        for effects in cases {
            let mut doc = tracedraw_core::Document::default();
            let layer = doc.pages[0].layers[0].id;
            let id = doc.ids_mut().shape();
            let mut s = Shape::new(
                id,
                ShapeKind::Rect { rect: Rect::new(20.0, 20.0, 60.0, 50.0), radius: 0.0, corners: None },
            );
            s.fill = Fill::Solid(Color::rgb8(255, 0, 0));
            s.stroke = None;
            s.effects = effects.clone();
            doc.layer_mut(layer).unwrap().shapes.push(s);
            let svg = crate::svg::page_to_svg(&doc, 0);
            let back = parse(&svg, &mut IdSource::default()).expect("parses");
            let mut found = Vec::new();
            fn walk(s: &Shape, out: &mut Vec<Effect>) {
                out.extend(s.effects.iter().cloned());
                if let ShapeKind::Group { children } = &s.kind {
                    children.iter().for_each(|c| walk(c, out));
                }
            }
            back.shapes.iter().for_each(|s| walk(s, &mut found));
            assert_eq!(found.len(), 1, "{effects:?} came back as {found:?}");
            let close = |a: f64, b: f64| (a - b).abs() < 1e-3;
            let same = match (&effects[0], &found[0]) {
                (Effect::OuterShadow { offset: a, blur: b, opacity: o, .. }, Effect::OuterShadow { offset: a2, blur: b2, opacity: o2, color, .. })
                | (Effect::InnerShadow { offset: a, blur: b, opacity: o, .. }, Effect::InnerShadow { offset: a2, blur: b2, opacity: o2, color, .. }) => {
                    close(a.x, a2.x) && close(a.y, a2.y) && close(*b, *b2) && close(*o, *o2) && *color == blue
                }
                (Effect::Glow { inner: i, blur: b, opacity: o, .. }, Effect::Glow { inner: i2, blur: b2, opacity: o2, color, .. }) => {
                    i == i2 && close(*b, *b2) && close(*o, *o2) && *color == blue
                }
                (Effect::GaussianBlur { radius: a, .. }, Effect::GaussianBlur { radius: b, .. }) => close(*a, *b),
                (Effect::Feather { radius: a }, Effect::Feather { radius: b }) => close(*a, *b),
                _ => false,
            };
            assert!(same, "{effects:?} came back as {found:?}");
        }
    }

    /// `spreadMethod` reflect and repeat: the colours run again past the
    /// gradient's line or circle, over the whole object (they held the
    /// end colours there).
    #[test]
    fn reflected_and_repeated_gradients_run_over_the_object() {
        for (method, repeat) in [("reflect", FountainRepeat::Mirror), ("repeat", FountainRepeat::Repeat)] {
            let s = shapes(&format!(
                r#"<defs><linearGradient id="g" gradientUnits="userSpaceOnUse" x1="30" y1="0" x2="40" y2="0" spreadMethod="{method}"><stop offset="0" stop-color="black"/><stop offset="1" stop-color="white"/></linearGradient></defs><rect x="5" y="5" width="80" height="60" fill="url(#g)"/>"#
            ));
            let Fill::Fountain(f) = &s[0].fill else {
                panic!("{method}: {:?}", s[0].fill);
            };
            assert_eq!(f.repeat, repeat, "{method}");
            let b = bbox(&s[0].page_path());
            let grey = |x: f64| {
                let t = f.param_at(b, page(x, 30.0)).expect("a linear run");
                f64::from(f.color_at(t).to_rgb8()[0])
            };
            // Inside the line, as before; past it, the run again.
            assert!((grey(35.0) - 127.0).abs() < 12.0, "{method}: {}", grey(35.0));
            let (past, before) = match method {
                // 42 is 2 past the white end, 26 is 4 before the black one.
                "reflect" => (204.0, 102.0),
                _ => (51.0, 153.0),
            };
            assert!((grey(42.0) - past).abs() < 12.0, "{method}: {}", grey(42.0));
            assert!((grey(26.0) - before).abs() < 12.0, "{method}: {}", grey(26.0));
        }
        let s = shapes(
            r#"<defs><radialGradient id="g" gradientUnits="userSpaceOnUse" cx="45" cy="35" r="10" spreadMethod="repeat"><stop offset="0" stop-color="black"/><stop offset="1" stop-color="white"/></radialGradient></defs><rect x="5" y="5" width="80" height="60" fill="url(#g)"/>"#,
        );
        let Fill::Fountain(f) = &s[0].fill else {
            panic!("{:?}", s[0].fill);
        };
        assert_eq!(f.repeat, FountainRepeat::Repeat);
        let b = bbox(&s[0].page_path());
        let t = f.param_at(b, page(60.0, 35.0)).expect("a radial run");
        // 15 from the centre: half way through the second ring.
        assert!((f64::from(f.color_at(t).to_rgb8()[0]) - 127.0).abs() < 12.0);
    }

    /// A gradient outline keeps its gradient as the outline's own fill
    /// (it came in as its first colour).
    #[test]
    fn a_gradient_outline_keeps_its_gradient() {
        let s = shapes(
            r#"<defs><linearGradient id="g"><stop offset="0" stop-color="red"/><stop offset="1" stop-color="blue"/></linearGradient></defs><path d="M10 40 Q50 0 90 40" fill="none" stroke="url(#g)" stroke-width="6"/>"#,
        );
        let stroke = s[0].stroke.as_ref().expect("an outline");
        let Some(Fill::Fountain(f)) = stroke.fill.as_deref() else {
            panic!("{:?}", stroke.fill);
        };
        assert_eq!(f.first_color().to_rgb8(), [255, 0, 0]);
        assert_eq!(f.last_color().to_rgb8(), [0, 0, 255]);
    }

    /// A pattern comes in as a vector pattern of its tile's objects,
    /// placed and turned as the file has it (it came in a flat grey).
    #[test]
    fn a_pattern_becomes_a_vector_pattern() {
        let s = shapes(
            r#"<defs><pattern id="p" width="10" height="8" patternUnits="userSpaceOnUse" patternTransform="translate(3 2) rotate(30)"><rect width="5" height="8" fill="black"/></pattern></defs><rect x="10" y="10" width="80" height="60" fill="url(#p)"/>"#,
        );
        let Fill::Pattern(tracedraw_core::Pattern::Vector { shapes, tile, placement }) = &s[0].fill else {
            panic!("{:?}", s[0].fill);
        };
        assert_eq!(shapes.len(), 1);
        assert!((tile.width - 10.0 * PX_TO_MM).abs() < 1e-6, "{tile:?}");
        assert!((tile.height - 8.0 * PX_TO_MM).abs() < 1e-6, "{tile:?}");
        // Turned 30 degrees clockwise on the screen: -30 with Y up.
        assert!((placement.rotation + 30.0).abs() < 1e-6, "{}", placement.rotation);
        assert!(placement.skew.abs() < 1e-6, "{}", placement.skew);
        // The tile's bottom left corner: (0, 8) of the pattern's space.
        let corner = page(3.0, 2.0)
            + (Affine::rotate((-30f64).to_radians()) * Point::new(0.0, -8.0 * PX_TO_MM)).to_vec2();
        assert!(
            (placement.offset_x - corner.x).abs() < 1e-6 && (placement.offset_y - corner.y).abs() < 1e-6,
            "{placement:?} {corner:?}"
        );
        // The bar fills the tile's left half, all of its height.
        let bar = bbox(&shapes[0].page_path());
        assert!(bar.x0.abs() < 1e-6 && (bar.x1 - 5.0 * PX_TO_MM).abs() < 1e-6, "{bar:?}");
        assert!(bar.y0.abs() < 1e-6 && (bar.y1 - 8.0 * PX_TO_MM).abs() < 1e-6, "{bar:?}");
    }

    /// Screen over the empty page leaves the object as it is, as SVG
    /// draws on a clear page: the page's objects up to the blended one
    /// come in as one group drawn as one, and the objects above it stay
    /// apart; a page with no blend mode is left as it is (#5887: the
    /// part over the empty page came out white).
    #[test]
    fn a_screen_object_over_the_empty_page_keeps_its_colour() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200"><rect x="20" y="20" width="100" height="100" fill="#ff0000"/><rect x="80" y="80" width="100" height="100" fill="#0000ff" style="mix-blend-mode:screen"/><circle cx="20" cy="20" r="5"/></svg>"##;
        let mut ids = IdSource::default();
        let out = parse(svg, &mut ids).expect("parses");
        assert_eq!(out.shapes.len(), 2);
        assert!(out.shapes[0].group_look.is_some_and(|l| l.as_one));
        let ShapeKind::Group { children } = &out.shapes[0].kind else {
            panic!("{:?}", out.shapes[0].kind);
        };
        assert_eq!(children.len(), 2);
        assert!(matches!(
            out.shapes[1].kind,
            ShapeKind::Ellipse { .. } | ShapeKind::Path { .. }
        ));
        let plain = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200"><rect width="10" height="10"/><rect x="20" width="10" height="10" style="mix-blend-mode:multiply"/></svg>"##;
        let out = parse(plain, &mut ids).expect("parses");
        assert_eq!(out.shapes.len(), 2, "Multiply over white: as it is");
    }

    /// `mix-blend-mode` goes in as the merge of a transparency that keeps
    /// the object whole, on a group too; it was left out.
    #[test]
    fn a_blend_mode_comes_in_as_the_merge() {
        use tracedraw_core::live::{Effect, MergeMode};
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50"><rect width="100" height="50" fill="blue"/><circle cx="20" cy="25" r="10" fill="yellow" style="mix-blend-mode:multiply"/><g style="mix-blend-mode:luminosity"><rect x="50" width="10" height="10" fill="red"/><rect x="70" width="10" height="10" fill="lime"/></g></svg>"#;
        let mut ids = IdSource::default();
        let out = parse(svg, &mut ids).expect("parses");
        let merge_of = |s: &Shape| {
            s.effects.iter().find_map(|e| match e {
                Effect::Transparency { merge, mask, target } => {
                    assert_eq!(*mask, Fill::Solid(tracedraw_core::Color::WHITE));
                    assert_eq!(*target, 2);
                    Some(*merge)
                }
                _ => None,
            })
        };
        // The page up to its last blended object is one group drawn as
        // one: the blends mix with what lies beneath only (#5887).
        assert_eq!(out.shapes.len(), 1);
        assert!(out.shapes[0].group_look.is_some_and(|l| l.as_one));
        let ShapeKind::Group { children: s } = &out.shapes[0].kind else {
            panic!("{:?}", out.shapes[0].kind);
        };
        assert_eq!(s.len(), 3, "{s:?}");
        assert_eq!(merge_of(&s[0]), None);
        assert_eq!(merge_of(&s[1]), Some(MergeMode::Multiply));
        assert!(matches!(s[2].kind, ShapeKind::Group { .. }));
        assert_eq!(merge_of(&s[2]), Some(MergeMode::Lightness));
    }
}
