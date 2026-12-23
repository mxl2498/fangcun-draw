//! Colour palettes: the built-in ones (generated, no licensed libraries),
//! palette files (.tdpal JSON, Adobe .ase, GIMP .gpl, Adobe .aco, XML
//! palettes) and the document palette.

use tracedraw_core::Color;

#[derive(Debug, Clone)]
pub struct Palette {
    pub name: String,
    /// i18n key when built in; empty for user palettes.
    pub key: &'static str,
    pub colors: Vec<(String, Color)>,
    pub builtin: bool,
    pub path: Option<std::path::PathBuf>,
}

impl Palette {
    pub fn name_key(&self) -> &str {
        if self.key.is_empty() {
            &self.name
        } else {
            self.key
        }
    }

    pub fn display_name(&self) -> String {
        if self.key.is_empty() {
            self.name.clone()
        } else {
            crate::i18n::tr(self.key)
        }
    }
}

/// The default CMYK palette (95 swatches), in this order:
///
/// 1. The basics (22): Black, 90% to 10% Black, White, the six process
///    colours (Blue, Cyan, Green, Yellow, Red, Magenta), then Purple,
///    Orange, Pink, Dark Brown and Powder Blue.
/// 2. The mixes after them, in the classic order: the blues, the greens,
///    the yellows and browns, the reds and pinks, the violets and
///    purples, ending with the deep blues. They are tints, shades and
///    muted mixes in 20% steps of the inks, and every one has a plain
///    descriptive name ("Dusty Blue", "Olive Green").
///
/// Among the first 50 swatches, after the basics, every fourth or fifth
/// swatch (4 kept, 1 left out, 5 kept, 1 left out and so on) is left out
/// of that order, five in all, so the mixes end at the 94th.
///
/// 3. Last, Registration Black: all four inks at 100%, the black that
///    prints on every CMYK plate, for registration and other marks
///    (#3666). Built-in palettes cannot be edited, so it had to be mixed
///    by hand every time.
///
/// Every value is a whole percentage. Documents keep the colours they
/// store, so changing the palette changes nothing in a saved drawing.
pub fn default_cmyk() -> Vec<(String, Color)> {
    let mut v: Vec<(String, Color)> = Vec::with_capacity(95);
    let mut add = |n: &str, c: u32, m: u32, y: u32, k: u32| {
        v.push((
            n.to_string(),
            Color::cmyk_pct(c as f32, m as f32, y as f32, k as f32),
        ));
    };
    add("Black", 0, 0, 0, 100);
    add("90% Black", 0, 0, 0, 90);
    add("80% Black", 0, 0, 0, 80);
    add("70% Black", 0, 0, 0, 70);
    add("60% Black", 0, 0, 0, 60);
    add("50% Black", 0, 0, 0, 50);
    add("40% Black", 0, 0, 0, 40);
    add("30% Black", 0, 0, 0, 30);
    add("20% Black", 0, 0, 0, 20);
    add("10% Black", 0, 0, 0, 10);
    add("White", 0, 0, 0, 0);
    add("Blue", 100, 100, 0, 0);
    add("Cyan", 100, 0, 0, 0);
    add("Green", 100, 0, 100, 0);
    add("Yellow", 0, 0, 100, 0);
    add("Red", 0, 100, 100, 0);
    add("Magenta", 0, 100, 0, 0);
    add("Purple", 20, 80, 0, 20);
    add("Orange", 0, 60, 100, 0);
    add("Pink", 0, 40, 20, 0);
    add("Dark Brown", 0, 20, 20, 60);
    add("Powder Blue", 20, 20, 0, 0);
    add("Pastel Blue", 40, 40, 0, 0);
    add("Baby Blue", 60, 40, 0, 0);
    add("Bright Blue", 60, 60, 0, 0);
    add("Dusty Blue", 40, 40, 0, 20);
    add("Dark Navy Blue", 40, 40, 0, 60);
    add("Slate Blue", 40, 20, 0, 40);
    add("Sky Blue", 100, 20, 0, 0);
    add("Ice Blue", 40, 0, 0, 0);
    add("Pale Slate", 20, 0, 0, 20);
    add("Moss Green", 20, 0, 0, 60);
    add("Dark Green", 20, 0, 0, 80);
    add("Forest Green", 40, 0, 20, 60);
    add("Grass Green", 60, 0, 40, 40);
    add("Light Green", 60, 0, 40, 20);
    add("Spring Green", 60, 0, 60, 20);
    add("Turquoise", 60, 0, 20, 0);
    add("Sea Green", 60, 0, 20, 20);
    add("Grey Green", 20, 0, 20, 20);
    add("Mint Green", 40, 0, 40, 0);
    add("Dark Grey Green", 20, 0, 20, 40);
    add("Olive Green", 20, 0, 40, 40);
    add("Lime", 20, 0, 60, 20);
    add("Chartreuse", 40, 0, 100, 0);
    add("Pale Lime", 20, 0, 60, 0);
    add("Dark Olive", 0, 0, 20, 80);
    add("Olive Drab", 0, 0, 20, 60);
    add("Khaki", 0, 0, 20, 40);
    add("Olive", 0, 0, 40, 40);
    add("Soft Yellow", 0, 0, 60, 20);
    add("Light Yellow", 0, 0, 60, 0);
    add("Cream", 0, 0, 40, 0);
    add("Pale Yellow", 0, 0, 20, 0);
    add("Brown", 0, 20, 40, 40);
    add("Red Brown", 0, 40, 60, 20);
    add("Gold", 0, 20, 60, 20);
    add("Dark Orange", 0, 60, 80, 0);
    add("Light Orange", 0, 40, 80, 0);
    add("Peach", 0, 40, 60, 0);
    add("Deep Yellow", 0, 20, 100, 0);
    add("Sand", 0, 20, 40, 0);
    add("Dark Tan", 0, 20, 40, 60);
    add("Maroon", 0, 60, 60, 40);
    add("Brick Red", 0, 60, 80, 20);
    add("Salmon", 0, 60, 60, 0);
    add("Soft Pink", 0, 40, 40, 0);
    add("Faded Pink", 0, 20, 20, 0);
    add("Crimson", 0, 100, 60, 20);
    add("Dark Red", 0, 100, 100, 20);
    add("Deep Rose", 0, 100, 60, 0);
    add("Bright Red", 0, 100, 80, 0);
    add("Deep Pink", 0, 60, 40, 0);
    add("Hot Pink", 0, 80, 40, 0);
    add("Dusty Rose", 0, 40, 20, 20);
    add("Plum", 0, 60, 0, 40);
    add("Deep Violet", 0, 60, 0, 60);
    add("Light Violet", 0, 40, 0, 0);
    add("Violet", 0, 40, 0, 20);
    add("Dusty Plum", 0, 20, 0, 20);
    add("Pale Purple", 0, 20, 0, 0);
    add("Medium Purple", 20, 60, 0, 20);
    add("Bright Purple", 20, 80, 0, 0);
    add("Light Purple", 20, 60, 0, 0);
    add("Dusty Violet", 20, 40, 0, 20);
    add("Lilac", 20, 40, 0, 0);
    add("Deep Purple", 20, 40, 0, 60);
    add("Dark Violet", 20, 40, 0, 40);
    add("Blue Violet", 40, 60, 0, 0);
    add("Blue Purple", 40, 100, 0, 0);
    add("Royal Blue", 60, 60, 0, 20);
    add("Dark Blue", 60, 60, 0, 40);
    add("Steel Blue", 40, 40, 0, 40);
    add("Deep Blue", 60, 60, 0, 60);
    add(REGISTRATION_BLACK, 100, 100, 100, 100);
    v
}

/// The name `name` shown in the interface's language when it is a
/// built-in default palette's name for `c` ("White" reads "Branco" in
/// Portuguese, #6395). Names of the user's, of the document palette given
/// by hand and of spot inks stay as they are, and so does every name kept
/// in a file: only what is shown changes.
pub fn shown_color_name(name: &str, c: Color) -> String {
    if !is_default_swatch(name, c) {
        return name.to_string();
    }
    if let Some(n) = name
        .strip_suffix("% Black")
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    {
        return crate::i18n::trf("palette_color.pct_black", &[("n", n)]);
    }
    let key = format!("palette_color.{}", color_name_slug(name));
    let shown = crate::i18n::tr(&key);
    if shown == key {
        name.to_string()
    } else {
        shown
    }
}

/// "Dark Navy Blue" as the end of its i18n key: "dark_navy_blue".
fn color_name_slug(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_matches('_').to_string()
}

/// Whether `name` and `c` are a swatch of the default CMYK or RGB palette.
fn is_default_swatch(name: &str, c: Color) -> bool {
    static SWATCHES: std::sync::OnceLock<Vec<(String, Color)>> = std::sync::OnceLock::new();
    SWATCHES
        .get_or_init(|| {
            let mut v = default_cmyk();
            v.extend(default_rgb());
            v
        })
        .iter()
        .any(|(n, sc)| n == name && *sc == c)
}

/// The last swatch of [`default_cmyk`]: C100 M100 Y100 K100 (#3666).
pub const REGISTRATION_BLACK: &str = "Registration Black";

/// The default palette of an RGB drawing: the same colours as
/// [`default_cmyk`] up to Deep Blue, in the same order and with the same
/// names, as clean
/// RGB values defined directly (multiples of 17 and 10% greys), not
/// converted from the inks: each channel of a colour is the plain ink
/// formula (255 times one minus the ink plus black, to 1) rounded to the
/// nearest multiple of 17 (#620). No two swatches have the same value:
/// Deep Blue is set to 0 0 68, a step darker than the formula gives,
/// which is also the value of Dark Navy Blue. Registration Black, an ink
/// mix, has no twin here: an RGB drawing's strip shows it as the plain
/// black of its inks.
pub fn default_rgb() -> Vec<(String, Color)> {
    DEFAULT_RGB
        .iter()
        .map(|&(n, v)| {
            (
                n.to_string(),
                Color::rgb8((v >> 16) as u8, (v >> 8) as u8, v as u8),
            )
        })
        .collect()
}

/// [`default_rgb`]'s names and 0xRRGGBB values.
const DEFAULT_RGB: [(&str, u32); 94] = [
    ("Black", 0x000000),
    ("90% Black", 0x1A1A1A),
    ("80% Black", 0x333333),
    ("70% Black", 0x4D4D4D),
    ("60% Black", 0x666666),
    ("50% Black", 0x808080),
    ("40% Black", 0x999999),
    ("30% Black", 0xB3B3B3),
    ("20% Black", 0xCCCCCC),
    ("10% Black", 0xE6E6E6),
    ("White", 0xFFFFFF),
    ("Blue", 0x0000FF),
    ("Cyan", 0x00FFFF),
    ("Green", 0x00FF00),
    ("Yellow", 0xFFFF00),
    ("Red", 0xFF0000),
    ("Magenta", 0xFF00FF),
    ("Purple", 0x9900CC),
    ("Orange", 0xFF6600),
    ("Pink", 0xFF99CC),
    ("Dark Brown", 0x663333),
    ("Powder Blue", 0xCCCCFF),
    ("Pastel Blue", 0x9999FF),
    ("Baby Blue", 0x6699FF),
    ("Bright Blue", 0x6666FF),
    ("Dusty Blue", 0x6666CC),
    ("Dark Navy Blue", 0x000066),
    ("Slate Blue", 0x336699),
    ("Sky Blue", 0x00CCFF),
    ("Ice Blue", 0x99FFFF),
    ("Pale Slate", 0x99CCCC),
    ("Moss Green", 0x336666),
    ("Dark Green", 0x003333),
    ("Forest Green", 0x006633),
    ("Grass Green", 0x009933),
    ("Light Green", 0x33CC66),
    ("Spring Green", 0x33CC33),
    ("Turquoise", 0x66FFCC),
    ("Sea Green", 0x33CC99),
    ("Grey Green", 0x99CC99),
    ("Mint Green", 0x99FF99),
    ("Dark Grey Green", 0x669966),
    ("Olive Green", 0x669933),
    ("Lime", 0x99CC33),
    ("Chartreuse", 0x99FF00),
    ("Pale Lime", 0xCCFF66),
    ("Dark Olive", 0x333300),
    ("Olive Drab", 0x666633),
    ("Khaki", 0x999966),
    ("Olive", 0x999933),
    ("Soft Yellow", 0xCCCC33),
    ("Light Yellow", 0xFFFF66),
    ("Cream", 0xFFFF99),
    ("Pale Yellow", 0xFFFFCC),
    ("Brown", 0x996633),
    ("Red Brown", 0xCC6633),
    ("Gold", 0xCC9933),
    ("Dark Orange", 0xFF6633),
    ("Light Orange", 0xFF9933),
    ("Peach", 0xFF9966),
    ("Deep Yellow", 0xFFCC00),
    ("Sand", 0xFFCC99),
    ("Dark Tan", 0x663300),
    ("Maroon", 0x990000),
    ("Brick Red", 0xCC3300),
    ("Salmon", 0xFF6666),
    ("Soft Pink", 0xFF9999),
    ("Faded Pink", 0xFFCCCC),
    ("Crimson", 0xCC0033),
    ("Dark Red", 0xCC0000),
    ("Deep Rose", 0xFF0066),
    ("Bright Red", 0xFF0033),
    ("Deep Pink", 0xFF6699),
    ("Hot Pink", 0xFF3399),
    ("Dusty Rose", 0xCC6699),
    ("Plum", 0x990099),
    ("Deep Violet", 0x660066),
    ("Light Violet", 0xFF99FF),
    ("Violet", 0xCC66CC),
    ("Dusty Plum", 0xCC99CC),
    ("Pale Purple", 0xFFCCFF),
    ("Medium Purple", 0x9933CC),
    ("Bright Purple", 0xCC33FF),
    ("Light Purple", 0xCC66FF),
    ("Dusty Violet", 0x9966CC),
    ("Lilac", 0xCC99FF),
    ("Deep Purple", 0x330066),
    ("Dark Violet", 0x663399),
    ("Blue Violet", 0x9966FF),
    ("Blue Purple", 0x9900FF),
    ("Royal Blue", 0x3333CC),
    ("Dark Blue", 0x000099),
    ("Steel Blue", 0x333399),
    ("Deep Blue", 0x000044),
];

/// Process colours in 10% steps of C, M, Y and K combinations (a subset).
pub fn process_palette() -> Vec<(String, Color)> {
    let mut v = Vec::new();
    for &c in &[0.0f32, 20.0, 40.0, 60.0, 80.0, 100.0] {
        for &m in &[0.0f32, 20.0, 40.0, 60.0, 80.0, 100.0] {
            for &y in &[0.0f32, 40.0, 100.0] {
                v.push((
                    format!("C{c:.0} M{m:.0} Y{y:.0} K0"),
                    Color::cmyk_pct(c, m, y, 0.0),
                ));
            }
        }
    }
    v
}

pub fn gray_palette() -> Vec<(String, Color)> {
    (0..=20)
        .map(|i| {
            let p = i as f32 * 5.0;
            (format!("{p:.0}% Black"), Color::Gray { v: 1.0 - p / 100.0 })
        })
        .collect()
}

/// The open spot palette (D#1600): spot inks made by a formula, not
/// taken from any colour book, so anyone can rebuild, share and embed
/// it. Each ink is a CIE L*a*b* colour on a grid of lightness (L 30 to
/// 90), chroma (C 20 to 80) and hue (every 30 degrees), kept only when it
/// fits the screen's colours, plus a row of neutral grays. The name holds
/// the exact values ("OS L60 C40 H120"), the process stand-in comes from
/// them.
pub fn open_spot_palette() -> Vec<(String, Color)> {
    let mut v = Vec::new();
    for l in [20u32, 30, 40, 50, 60, 70, 80, 90] {
        let name = format!("OS L{l} C0 H0");
        v.push((name.clone(), spot_color(&name, Color::Lab { l: l as f32, a: 0.0, b: 0.0 })));
    }
    for h in (0..360u32).step_by(30) {
        for l in [30u32, 45, 60, 75, 90] {
            for c in [20u32, 40, 60, 80] {
                let (a, b) = open_spot_ab(c as f32, h as f32);
                let lab = Color::Lab { l: l as f32, a, b };
                if !lab_fits_screen(l as f32, a, b) {
                    continue;
                }
                let name = format!("OS L{l} C{c} H{h}");
                v.push((name.clone(), spot_color(&name, lab)));
            }
        }
    }
    v
}

/// a* and b* of chroma `c` at hue `h` degrees.
fn open_spot_ab(c: f32, h: f32) -> (f32, f32) {
    let r = h.to_radians();
    ((c * r.cos() * 100.0).round() / 100.0, (c * r.sin() * 100.0).round() / 100.0)
}

/// Whether a Lab colour comes back from sRGB within half a unit.
fn lab_fits_screen(l: f32, a: f32, b: f32) -> bool {
    let [r, g, bb] = tracedraw_core::color::lab_to_rgb(l, a, b);
    match (Color::Rgb { r, g, b: bb }).convert_to("Lab") {
        Color::Lab { l: l2, a: a2, b: b2 } => {
            (l - l2).abs() < 0.5 && (a - a2).abs() < 0.5 && (b - b2).abs() < 0.5
        }
        _ => false,
    }
}

pub fn builtin_palettes() -> Vec<Palette> {
    vec![
        Palette {
            name: "Default CMYK".into(),
            key: "palette.default_cmyk",
            colors: default_cmyk(),
            builtin: true,
            path: None,
        },
        Palette {
            name: "Default RGB".into(),
            key: "palette.default_rgb",
            colors: default_rgb(),
            builtin: true,
            path: None,
        },
        Palette {
            name: "Process".into(),
            key: "palette.process",
            colors: process_palette(),
            builtin: true,
            path: None,
        },
        Palette {
            name: "Grayscale".into(),
            key: "palette.grayscale",
            colors: gray_palette(),
            builtin: true,
            path: None,
        },
        Palette {
            name: "Open Spot Colors".into(),
            key: "palette.open_spot",
            colors: open_spot_palette(),
            builtin: true,
            path: None,
        },
    ]
}

// ----- palette files ---------------------------------------------------------

/// The extensions Open Palette accepts, in the order its filter lists them.
pub const PALETTE_EXTENSIONS: &[&str] =
    &["tdpal", "xml", "gpl", "ase", "aco", "acb", "cpl", "json"];

/// The folder Import Palette Library keeps palettes in (`palettes` in
/// the settings folder); every palette file there is listed at start.
pub fn library_dir() -> Option<std::path::PathBuf> {
    if crate::files::WEB {
        return None;
    }
    crate::settings::config_dir().map(|d| d.join("palettes"))
}

/// A file filter label naming its extensions, "Palettes (*.tdpal, *.xml)":
/// some file dialogs show only the label, so the label lists them (#882).
pub fn filter_label(name: &str, extensions: &[&str]) -> String {
    let list: Vec<String> = extensions.iter().map(|e| format!("*.{e}")).collect();
    format!("{name} ({})", list.join(", "))
}

/// Load a palette from .tdpal (JSON), .xml, .gpl, .ase, .aco, .acb or
/// .cpl.
pub fn load_palette(path: &std::path::Path) -> Result<Palette, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut name = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Palette".into());
    let colors = match ext.as_str() {
        "gpl" => {
            let src = crate::files::read_to_string(path).map_err(|e| e.to_string())?;
            if let Some(n) = stored_name(&src) {
                name = n;
            }
            parse_gpl(&src)
        }
        "ase" => parse_ase(&crate::files::read(path).map_err(|e| e.to_string())?),
        "aco" => parse_aco(&crate::files::read(path).map_err(|e| e.to_string())?),
        "acb" | "cpl" => {
            let bytes = crate::files::read(path).map_err(|e| e.to_string())?;
            let (title, colors) = if ext == "acb" {
                parse_acb(&bytes)
            } else {
                parse_cpl(&bytes)
            };
            if colors.is_empty() {
                return Err(format!("no colours could be read from {}", path.display()));
            }
            if let Some(t) = title.filter(|t| !t.trim().is_empty()) {
                name = t.trim().to_string();
            }
            colors
        }
        "xml" => parse_xml(&crate::files::read(path).map_err(|e| e.to_string())?)?,
        "tdpal" | "json" => {
            let src = crate::files::read_to_string(path).map_err(|e| e.to_string())?;
            if let Some(n) = stored_name(&src) {
                name = n;
            }
            parse_tdpal(&src)?
        }
        other => return Err(format!("unsupported palette format: {other}")),
    };
    Ok(Palette {
        name,
        key: "",
        colors,
        builtin: false,
        path: Some(path.to_path_buf()),
    })
}

/// The name a palette file keeps for its palette: a GIMP palette's
/// `Name:` line or the `name` of a TraceDraw palette; None when it keeps
/// none (or an empty one).
pub fn stored_name(src: &str) -> Option<String> {
    let name = if src.trim_start().starts_with('{') {
        serde_json::from_str::<serde_json::Value>(src)
            .ok()?
            .get("name")?
            .as_str()?
            .to_string()
    } else {
        src.lines()
            .take(8)
            .find_map(|l| l.trim().strip_prefix("Name:"))?
            .to_string()
    };
    let name: String = name.trim().chars().take(120).collect();
    (!name.is_empty()).then_some(name)
}

pub fn save_palette(p: &Palette, path: &std::path::Path) -> Result<(), String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let data = match ext.as_str() {
        "ase" => write_ase(&p.colors),
        "gpl" => {
            let mut s = format!("GIMP Palette\nName: {}\nColumns: 8\n#\n", p.name);
            for (n, c) in &p.colors {
                let [r, g, b] = c.to_rgb8();
                s.push_str(&format!("{r:3} {g:3} {b:3}\t{n}\n"));
            }
            s.into_bytes()
        }
        "tdpal" | "json" | "" => {
            let entries: Vec<serde_json::Value> = p
                .colors
                .iter()
                .map(|(n, c)| serde_json::json!({"name": n, "color": c}))
                .collect();
            serde_json::to_vec_pretty(&serde_json::json!({"name": p.name, "colors": entries}))
                .map_err(|e| e.to_string())?
        }
        // A colour book, a .cpl, .aco or .xml palette is read but never
        // written over: a TraceDraw palette in its place would make the
        // file unreadable to the program it came from.
        other => return Err(format!("palettes are not written as .{other}; use Save As")),
    };
    crate::files::write(path, data).map_err(|e| e.to_string())
}

fn parse_tdpal(src: &str) -> Result<Vec<(String, Color)>, String> {
    let v: serde_json::Value = serde_json::from_str(src).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    if let Some(arr) = v.get("colors").and_then(|c| c.as_array()) {
        for e in arr {
            let name = e
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or("")
                .to_string();
            if let Some(c) = e.get("color") {
                if let Ok(c) = serde_json::from_value::<Color>(c.clone()) {
                    // A spot colour's ink goes by its name, whatever
                    // number the file kept (a name edited by hand).
                    let c = match c {
                        Color::Spot {
                            tint, c, m, y, k, ..
                        } => Color::Spot {
                            ink: spot_ink_id(&name),
                            tint,
                            c,
                            m,
                            y,
                            k,
                        },
                        other => other,
                    };
                    out.push((name, c));
                }
            }
        }
    }
    Ok(out)
}

/// An XML palette: `<palette name=".."><colors><page>` then one
/// `<color cs="CMYK" name="Green" tints="1,0,1,0"/>` per colour, the
/// layout of the document palette `.cdr` files carry (see
/// `docs/cdr-format.md`). CMYK, RGB, grey, CMY, HSB, HLS, Lab and YIQ
/// colours are read with their names.
///
/// A spot colour library (a Pantone palette) first names its inks in
/// `<colorspaces>`: one `<cs name="PANTONE 100 C">` each, holding the
/// ink's look as `<color cs="LAB" ..>` and `<color cs="CMYK" ..>`; the
/// page's colours then name the ink as their colour space,
/// `<color cs="PANTONE 100 C" tints="1"/>`. Each becomes the spot colour
/// of that ink (its CMYK look as the stand-in, else the first look given),
/// named after it, at the tint given. The looks inside `<colorspaces>`
/// are not colours of the palette: read as such, they made every colour
/// twice, without a name and in process inks (#882). Unknown colour
/// spaces are skipped. A file with no colour that can be read is an
/// error, so the status bar says why nothing was added (#882).
pub fn parse_xml(bytes: &[u8]) -> Result<Vec<(String, Color)>, String> {
    let text = String::from_utf8_lossy(bytes);
    let (inks, page) = xml_colorspaces(&text);
    let mut colors = Vec::new();
    let mut rest = page.as_str();
    while let Some(at) = rest.find("<color ") {
        let tail = &rest[at..];
        let end = tail.find('>').map_or(tail.len(), |e| e + 1);
        let tag = &tail[..end];
        rest = &tail[end..];
        let cs = xml_attribute(tag, "cs").unwrap_or_default();
        if let Some(&(look, process)) = inks.get(&cs.trim().to_lowercase()) {
            let name = xml_attribute(tag, "name")
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| cs.trim().to_string());
            if process {
                // A named colour space marked process="true" is a process
                // colour with a name, not an ink of its own (#5252).
                colors.push((name, look));
                continue;
            }
            let tint = xml_attribute(tag, "tints")
                .and_then(|t| {
                    t.split(',')
                        .next()
                        .and_then(|v| v.trim().parse::<f32>().ok())
                })
                .filter(|v| v.is_finite())
                .map_or(1.0, |v| v.clamp(0.0, 1.0));
            let mut c = spot_color(cs.trim(), look);
            if let Color::Spot { tint: t, .. } = &mut c {
                *t = tint;
            }
            colors.push((name, c));
        } else {
            colors.extend(tracedraw_cdr::container::parse_palette_xml(tag));
        }
    }
    if colors.is_empty() {
        let entries = page.matches("<color ").count();
        return Err(if entries == 0 {
            "no <color> entries in this XML palette".into()
        } else {
            format!(
                "none of its {entries} colours is in a colour space TraceDraw reads (spot colours are not read)"
            )
        });
    }
    Ok(colors)
}

/// The spot inks an XML palette names in `<colorspaces>`, by their names
/// in lower case, each with its look (CMYK when given, else the first look
/// that can be read) and whether it is marked `process="true"` (a named
/// process colour, not an ink), and the rest of the file without that
/// section.
fn xml_colorspaces(text: &str) -> (std::collections::HashMap<String, (Color, bool)>, String) {
    let mut inks = std::collections::HashMap::new();
    let Some(start) = text.find("<colorspaces") else {
        return (inks, text.to_string());
    };
    let end = text[start..]
        .find("</colorspaces>")
        .map_or(text.len(), |e| start + e + "</colorspaces>".len());
    let section = &text[start..end];
    let mut rest = section;
    while let Some(at) = rest.find("<cs ") {
        let tail = &rest[at..];
        let open_end = tail.find('>').map_or(tail.len(), |e| e + 1);
        let open = &tail[..open_end];
        let body_end = if open.ends_with("/>") {
            open_end
        } else {
            tail.find("</cs>").unwrap_or(tail.len())
        };
        let body = &tail[open_end.min(body_end)..body_end];
        rest = &tail[body_end..];
        let Some(name) = xml_attribute(open, "name").filter(|n| !n.trim().is_empty()) else {
            continue;
        };
        let looks = tracedraw_cdr::container::parse_palette_xml(body);
        let look = looks
            .iter()
            .find(|(_, c)| matches!(c, Color::Cmyk { .. }))
            .or(looks.first())
            .map(|(_, c)| *c);
        let process = xml_attribute(open, "process")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("true") || v.trim() == "1");
        if let Some(look) = look {
            inks.entry(name.trim().to_lowercase()).or_insert((look, process));
        }
    }
    let page = format!("{}{}", &text[..start], &text[end..]);
    (inks, page)
}

/// The value of `key="..."` in an XML tag, the five entities decoded.
fn xml_attribute(tag: &str, key: &str) -> Option<String> {
    let pat = format!("{key}=\"");
    let mut search = tag;
    loop {
        let at = search.find(&pat)?;
        let ok = at == 0 || search[..at].ends_with(char::is_whitespace);
        let after = &search[at + pat.len()..];
        if ok {
            let end = after.find('"')?;
            return Some(
                after[..end]
                    .replace("&quot;", "\"")
                    .replace("&apos;", "'")
                    .replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&amp;", "&"),
            );
        }
        search = after;
    }
}

/// GIMP palette: `r g b [name]` per line after the header.
pub fn parse_gpl(src: &str) -> Vec<(String, Color)> {
    let mut out = Vec::new();
    for line in src.lines() {
        let line = line.trim();
        if line.is_empty()
            || line.starts_with('#')
            || line.contains(':')
            || line.starts_with("GIMP")
        {
            continue;
        }
        let mut it = line.split_whitespace();
        let (Some(r), Some(g), Some(b)) = (it.next(), it.next(), it.next()) else {
            continue;
        };
        let (Ok(r), Ok(g), Ok(b)) = (r.parse::<u8>(), g.parse::<u8>(), b.parse::<u8>()) else {
            continue;
        };
        let name: String = it.collect::<Vec<_>>().join(" ");
        out.push((name, Color::rgb8(r, g, b)));
    }
    out
}

fn be_u16(d: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*d.get(i)?, *d.get(i + 1)?]))
}
fn be_u32(d: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes([
        *d.get(i)?,
        *d.get(i + 1)?,
        *d.get(i + 2)?,
        *d.get(i + 3)?,
    ]))
}
fn be_f32(d: &[u8], i: usize) -> Option<f32> {
    Some(f32::from_bits(be_u32(d, i)?))
}

/// Adobe Swatch Exchange: blocks of colour entries with UTF-16 names.
/// The ink number a palette's spot colour named `name` goes by: the same
/// name gives the same number in every drawing (FNV-1a, the top bit set
/// so it never meets the small numbers a drawing gives its own inks).
pub fn spot_ink_id(name: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in name.trim().bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h | 0x8000_0000
}

/// A palette's spot colour: the ink named `name` at full strength, with
/// `c` in process inks as its stand-in.
pub fn spot_color(name: &str, c: Color) -> Color {
    let [cc, m, y, k] = match c.convert_to("CMYK") {
        Color::Cmyk { c, m, y, k } => [c, m, y, k],
        _ => [0.0, 0.0, 0.0, 1.0],
    };
    Color::Spot {
        ink: spot_ink_id(name),
        tint: 1.0,
        c: cc,
        m,
        y,
        k,
    }
}

/// A swatch exchange file of `colors` (#4564), named as given (the
/// layout `parse_ase` reads): CMYK, Lab and gray colours in their own
/// model, a spot colour as a spot entry with its process stand-in, every
/// other colour as RGB.
pub fn write_ase(colors: &[(String, Color)]) -> Vec<u8> {
    let mut d = Vec::new();
    d.extend_from_slice(b"ASEF");
    d.extend_from_slice(&1u16.to_be_bytes());
    d.extend_from_slice(&0u16.to_be_bytes());
    d.extend_from_slice(&(colors.len() as u32).to_be_bytes());
    for (name, c) in colors {
        let units: Vec<u16> = name.chars().take(200).collect::<String>().encode_utf16().collect();
        let mut body = Vec::new();
        body.extend_from_slice(&((units.len() + 1) as u16).to_be_bytes());
        for u in units {
            body.extend_from_slice(&u.to_be_bytes());
        }
        body.extend_from_slice(&0u16.to_be_bytes());
        let (model, values, kind): (&[u8; 4], Vec<f32>, u16) = match *c {
            Color::Cmyk { c, m, y, k } => (b"CMYK", vec![c, m, y, k], 2),
            Color::Spot { c, m, y, k, .. } => (b"CMYK", vec![c, m, y, k], 1),
            Color::Lab { l, a, b } => (b"LAB ", vec![l / 100.0, a, b], 2),
            Color::Gray { v } => (b"Gray", vec![v], 2),
            _ => (b"RGB ", c.to_rgb_f32().to_vec(), 2),
        };
        body.extend_from_slice(model);
        for v in values {
            body.extend_from_slice(&v.to_be_bytes());
        }
        body.extend_from_slice(&kind.to_be_bytes());
        d.extend_from_slice(&1u16.to_be_bytes());
        d.extend_from_slice(&(body.len() as u32).to_be_bytes());
        d.extend_from_slice(&body);
    }
    d
}

pub fn parse_ase(d: &[u8]) -> Vec<(String, Color)> {
    let mut out = Vec::new();
    if d.len() < 12 || &d[0..4] != b"ASEF" {
        return out;
    }
    let count = be_u32(d, 8).unwrap_or(0) as usize;
    let mut pos = 12;
    for _ in 0..count {
        let Some(kind) = be_u16(d, pos) else { break };
        let Some(len) = be_u32(d, pos + 2) else { break };
        let body = pos + 6;
        if kind == 0x0001 {
            // Colour entry: name length (u16, chars incl. null), UTF-16BE name, model (4), values, type (u16).
            let Some(nlen) = be_u16(d, body) else { break };
            let name_bytes = (nlen as usize) * 2;
            let name_start = body + 2;
            let mut units = Vec::new();
            let mut i = name_start;
            while i + 1 < name_start + name_bytes {
                if let Some(u) = be_u16(d, i) {
                    if u != 0 {
                        units.push(u);
                    }
                }
                i += 2;
            }
            let name = String::from_utf16_lossy(&units);
            let mpos = name_start + name_bytes;
            let model = d.get(mpos..mpos + 4).unwrap_or(b"RGB ");
            let v = |k: usize| be_f32(d, mpos + 4 + 4 * k).unwrap_or(0.0);
            let values = match model {
                b"CMYK" => 4,
                b"Gray" => 1,
                _ => 3,
            };
            // After the values, the colour type: 0 global, 1 spot, 2 normal.
            let spot = be_u16(d, mpos + 4 + 4 * values) == Some(1);
            let color = match model {
                b"RGB " => Color::Rgb {
                    r: v(0),
                    g: v(1),
                    b: v(2),
                },
                b"CMYK" => Color::Cmyk {
                    c: v(0),
                    m: v(1),
                    y: v(2),
                    k: v(3),
                },
                b"LAB " => Color::Lab {
                    l: v(0) * 100.0,
                    a: v(1),
                    b: v(2),
                },
                b"Gray" => Color::Gray { v: v(0) },
                _ => Color::BLACK,
            };
            let color = if spot {
                spot_color(&name, color)
            } else {
                color
            };
            out.push((name, color));
        }
        pos = body + len as usize;
        if pos > d.len() {
            break;
        }
    }
    out
}

/// A colour swatches file (.aco): the list without names, the list with
/// names, or one after the other; RGB, HSB, CMYK, Lab, grey and CMYK
/// in hundredths of a percent.
pub fn parse_aco(d: &[u8]) -> Vec<(String, Color)> {
    let Some(mut version) = be_u16(d, 0) else {
        return Vec::new();
    };
    let mut count = be_u16(d, 2).unwrap_or(0) as usize;
    let mut pos = 4;
    // A file usually holds the colours twice: a first list without
    // names, then a second one (version 2) with them. The named list is
    // the one read when it is there.
    if version == 1 {
        let second = 4 + count * 10;
        if be_u16(d, second) == Some(2) {
            version = 2;
            count = be_u16(d, second + 2).unwrap_or(0) as usize;
            pos = second + 4;
        }
    }
    let mut out = Vec::new();
    for i in 0..count {
        let Some(space) = be_u16(d, pos) else { break };
        if pos + 10 > d.len() {
            break;
        }
        let w = |k: usize| be_u16(d, pos + 2 + 2 * k).unwrap_or(0) as f32;
        // Lab's a and b are signed.
        let signed = |k: usize| be_u16(d, pos + 2 + 2 * k).unwrap_or(0) as i16 as f32;
        let color = match space {
            0 => Color::Rgb {
                r: w(0) / 65535.0,
                g: w(1) / 65535.0,
                b: w(2) / 65535.0,
            },
            1 => {
                let [r, g, b] = tracedraw_core::color::hsb_to_rgb(
                    w(0) / 65535.0 * 360.0,
                    w(1) / 65535.0,
                    w(2) / 65535.0,
                );
                Color::Rgb { r, g, b }
            }
            2 => Color::Cmyk {
                c: 1.0 - w(0) / 65535.0,
                m: 1.0 - w(1) / 65535.0,
                y: 1.0 - w(2) / 65535.0,
                k: 1.0 - w(3) / 65535.0,
            },
            // Lightness 0 to 10000 for 0 to 100; a and b in hundredths.
            7 => Color::Lab {
                l: (w(0) / 100.0).clamp(0.0, 100.0),
                a: (signed(1) / 100.0).clamp(-128.0, 127.0),
                b: (signed(2) / 100.0).clamp(-128.0, 127.0),
            },
            8 => Color::Gray {
                v: (1.0 - w(0) / 10000.0).clamp(0.0, 1.0),
            },
            // Inks from 0 to 10000 for 0 to 100%.
            9 => Color::Cmyk {
                c: (w(0) / 10000.0).clamp(0.0, 1.0),
                m: (w(1) / 10000.0).clamp(0.0, 1.0),
                y: (w(2) / 10000.0).clamp(0.0, 1.0),
                k: (w(3) / 10000.0).clamp(0.0, 1.0),
            },
            _ => Color::BLACK,
        };
        pos += 10;
        let mut name = format!("Color {}", i + 1);
        if version == 2 {
            // The name: how many UTF-16 units it has, its closing null
            // counted, in four bytes; then the units.
            let len = be_u32(d, pos).unwrap_or(0) as usize;
            let start = pos + 4;
            let Some(end) = len.checked_mul(2).and_then(|n| start.checked_add(n)) else {
                break;
            };
            if end > d.len() {
                break;
            }
            let units: Vec<u16> = (0..len)
                .filter_map(|k| be_u16(d, start + 2 * k))
                .filter(|u| *u != 0)
                .collect();
            let read = String::from_utf16_lossy(&units);
            if !read.trim().is_empty() {
                name = read;
            }
            pos = end;
        }
        out.push((name, color));
    }
    out
}

/// A colour book's text: a 4-byte count of UTF-16BE units, then the
/// units (a closing null dropped). A text of the form `$$$/key=Value`
/// stands for its value. Returns the text and where the next field starts.
fn acb_text(d: &[u8], pos: usize) -> Option<(String, usize)> {
    let n = be_u32(d, pos)? as usize;
    let start = pos + 4;
    let end = start.checked_add(n.checked_mul(2)?)?;
    if end > d.len() {
        return None;
    }
    let units: Vec<u16> = (0..n)
        .filter_map(|k| be_u16(d, start + 2 * k))
        .filter(|u| *u != 0)
        .collect();
    let mut text = String::from_utf16_lossy(&units);
    if text.starts_with("$$$/") {
        text = text.split_once('=').map(|(_, v)| v.to_string()).unwrap_or_default();
    }
    Some((text.replace("^R", "\u{ae}").replace("^C", "\u{a9}"), end))
}

/// A colour book (.acb): the book's title and its colours, each named
/// with the book's prefix and suffix around the colour's own name. The
/// colours of a book marked as spot inks (or not marked at all) come as
/// spot colours named that way; a process book's as plain colours. Empty
/// places in the book's pages are left out.
pub fn parse_acb(d: &[u8]) -> (Option<String>, Vec<(String, Color)>) {
    let mut out = Vec::new();
    if d.len() < 8 || &d[0..4] != b"8BCB" {
        return (None, out);
    }
    let mut pos = 8;
    let mut texts = Vec::new();
    for _ in 0..4 {
        let Some((t, next)) = acb_text(d, pos) else {
            return (None, out);
        };
        texts.push(t);
        pos = next;
    }
    let (Some(count), Some(space)) = (be_u16(d, pos), be_u16(d, pos + 6)) else {
        return (None, out);
    };
    pos += 8;
    let parts = match space {
        0 | 7 => 3,
        2 => 4,
        _ => return (texts.first().cloned(), out),
    };
    let spot = !d.ends_with(b"spflproc");
    let (prefix, suffix) = (texts[1].clone(), texts[2].clone());
    for _ in 0..count {
        let Some((own, next)) = acb_text(d, pos) else { break };
        let at = next + 6;
        let Some(v) = d.get(at..at + parts) else { break };
        pos = at + parts;
        if own.trim().is_empty() {
            continue;
        }
        let f = |k: usize| f32::from(v[k]);
        let color = match space {
            0 => Color::Rgb {
                r: f(0) / 255.0,
                g: f(1) / 255.0,
                b: f(2) / 255.0,
            },
            2 => Color::Cmyk {
                c: (255.0 - f(0)) / 255.0,
                m: (255.0 - f(1)) / 255.0,
                y: (255.0 - f(2)) / 255.0,
                k: (255.0 - f(3)) / 255.0,
            },
            _ => Color::Lab {
                l: f(0) / 2.55,
                a: f(1) - 128.0,
                b: f(2) - 128.0,
            },
        };
        let name = format!("{prefix}{own}{suffix}").trim().to_string();
        let color = if spot { spot_color(&name, color) } else { color };
        out.push((name, color));
    }
    (texts.first().cloned(), out)
}

fn le_u16(d: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*d.get(i)?, *d.get(i + 1)?]))
}
fn le_u32(d: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes([*d.get(i)?, *d.get(i + 1)?, *d.get(i + 2)?, *d.get(i + 3)?]))
}

/// A text of a .cpl palette: a byte count, then that many Latin-1
/// characters (`wide` false) or UTF-16LE units.
fn cpl_text(d: &[u8], pos: usize, wide: bool) -> Option<(String, usize)> {
    let n = *d.get(pos)? as usize;
    let start = pos + 1;
    let end = start + if wide { 2 * n } else { n };
    let bytes = d.get(start..end)?;
    let text = if wide {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .filter(|u| *u != 0)
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        bytes.iter().filter(|b| **b != 0).map(|b| char::from(*b)).collect()
    };
    Some((text, end))
}

/// One colour value of a .cpl palette: a 2-byte model, 2 bytes, then 8
/// bytes of values laid out by the model. None for a model not read.
fn cpl_value(d: &[u8], pos: usize) -> Option<Color> {
    let model = le_u16(d, pos)?;
    let v = d.get(pos + 4..pos + 12)?;
    let b = |k: usize| f32::from(v[k]);
    Some(match model {
        2 => Color::Cmyk {
            c: b(4) / 100.0,
            m: b(5) / 100.0,
            y: b(6) / 100.0,
            k: b(7) / 100.0,
        },
        3 | 17 => Color::Cmyk {
            c: b(4) / 255.0,
            m: b(5) / 255.0,
            y: b(6) / 255.0,
            k: b(7) / 255.0,
        },
        4 => Color::Cmyk {
            c: b(4) / 255.0,
            m: b(5) / 255.0,
            y: b(6) / 255.0,
            k: 0.0,
        },
        5 | 21 => Color::Rgb {
            r: b(6) / 255.0,
            g: b(5) / 255.0,
            b: b(4) / 255.0,
        },
        6 => Color::Hsb {
            h: f32::from(u16::from_le_bytes([v[4], v[5]])),
            s: b(6) / 255.0,
            b: b(7) / 255.0,
        },
        7 => Color::Hsl {
            h: f32::from(u16::from_le_bytes([v[4], v[5]])),
            l: b(6) / 255.0,
            s: b(7) / 255.0,
        },
        9 => Color::Gray { v: 1.0 - b(4) / 255.0 },
        12 => Color::Lab {
            l: b(4) * 100.0 / 255.0,
            a: f32::from(v[5] as i8),
            b: f32::from(v[6] as i8),
        },
        18 => Color::Lab {
            l: b(4) * 100.0 / 255.0,
            a: b(5) - 128.0,
            b: b(6) - 128.0,
        },
        _ => return None,
    })
}

/// A .cpl palette, in each of its layouts (told apart by the first two
/// bytes): its name and its colours. The colours of a spot-ink palette
/// come as spot colours named as the palette names them; places marked
/// unassigned are left out.
pub fn parse_cpl(d: &[u8]) -> (Option<String>, Vec<(String, Color)>) {
    let mut out = Vec::new();
    let Some(version) = be_u16(d, 0) else {
        return (None, out);
    };
    let mut title = None;
    let mut kind = 0u16;
    let mut spot = false;
    let (count, mut pos) = match version {
        0xDCDC => {
            let Some((t, next)) = cpl_text(d, 2, false) else {
                return (None, out);
            };
            title = Some(t);
            (le_u16(d, next), next + 2)
        }
        0xCCBC | 0xCCDC => (le_u16(d, 2), 4),
        0xCDBC | 0xCDDC | 0xDDDC | 0xCDDD => {
            // A table of numbered sections: 0 the name, 1 the palette's
            // kind, 2 the colours (their count first).
            let n = le_u32(d, 2).unwrap_or(0).min(64) as usize;
            let mut at = std::collections::HashMap::new();
            for k in 0..n {
                let (Some(id), Some(off)) = (le_u32(d, 6 + 8 * k), le_u32(d, 10 + 8 * k)) else {
                    return (None, out);
                };
                at.insert(id, off as usize);
            }
            let (Some(&name_at), Some(&kind_at), Some(&colors_at)) =
                (at.get(&0), at.get(&1), at.get(&2))
            else {
                return (None, out);
            };
            title = cpl_text(d, name_at, version != 0xCDDC).map(|t| t.0);
            kind = le_u16(d, kind_at).unwrap_or(0);
            spot = matches!(
                kind,
                3 | 8..=11 | 16..=18 | 20..=23 | 26..=32 | 35..=37
            );
            (le_u16(d, colors_at), colors_at + 2)
        }
        _ => return (None, out),
    };
    let Some(count) = count else {
        return (title, out);
    };
    let long = matches!(version, 0xCDBC | 0xCDDC | 0xCDDD) && kind < 38 && kind != 5 && kind != 16;
    let wide = !(matches!(version, 0xDCDC | 0xCCDC) || (version == 0xCDDC && kind != 16));
    for _ in 0..count {
        if long {
            pos += 4;
        }
        let first = cpl_value(d, pos);
        pos += 12;
        let second = if long {
            let c = cpl_value(d, pos);
            pos += 12;
            c
        } else {
            None
        };
        let Some((name, next)) = cpl_text(d, pos, wide) else { break };
        pos = next;
        if version == 0xCDDD {
            pos += 12;
        }
        let Some(color) = first.or(second) else { continue };
        let upper = name.to_uppercase();
        if upper.contains("UNASSIGNED") || upper.contains("NONASSIGNED") {
            continue;
        }
        let name = name.trim().to_string();
        let color = if spot && !name.is_empty() {
            spot_color(&name, color)
        } else {
            color
        };
        out.push((name, color));
    }
    (title, out)
}

// ----- harmonies ---------------------------------------------------------------

/// Colour harmony rules (Color Styles docker > Harmony Editor).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Harmony {
    Analogous,
    Complementary,
    SplitComplementary,
    Triadic,
    Tetradic,
    Monochromatic,
}

impl Harmony {
    pub const ALL: [Harmony; 6] = [
        Harmony::Analogous,
        Harmony::Complementary,
        Harmony::SplitComplementary,
        Harmony::Triadic,
        Harmony::Tetradic,
        Harmony::Monochromatic,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Harmony::Analogous => "harmony.analogous",
            Harmony::Complementary => "harmony.complementary",
            Harmony::SplitComplementary => "harmony.split_complementary",
            Harmony::Triadic => "harmony.triadic",
            Harmony::Tetradic => "harmony.tetradic",
            Harmony::Monochromatic => "harmony.monochromatic",
        }
    }
    /// Colours derived from a base colour by rotating the hue.
    pub fn colors(self, base: Color) -> Vec<Color> {
        let (h, s, b) = base.to_hsb();
        let rot = |d: f64| Color::from_hsb((h + d).rem_euclid(360.0), s, b);
        match self {
            Harmony::Analogous => vec![rot(-30.0), base, rot(30.0)],
            Harmony::Complementary => vec![base, rot(180.0)],
            Harmony::SplitComplementary => vec![base, rot(150.0), rot(210.0)],
            Harmony::Triadic => vec![base, rot(120.0), rot(240.0)],
            Harmony::Tetradic => vec![base, rot(90.0), rot(180.0), rot(270.0)],
            Harmony::Monochromatic => vec![
                Color::from_hsb(h, s, (b * 0.4).max(0.0)),
                Color::from_hsb(h, s, (b * 0.7).max(0.0)),
                base,
                Color::from_hsb(h, (s * 0.6).max(0.0), b),
                Color::from_hsb(h, (s * 0.3).max(0.0), b),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The open spot palette (D#1600): built by its formula, every ink a
    /// spot colour named by its exact values, no name twice, and the
    /// stand-in matches the values the name gives.
    #[test]
    fn the_open_spot_palette_is_built_from_its_values() {
        let p = open_spot_palette();
        assert!(p.len() > 100, "{}", p.len());
        let names: std::collections::HashSet<_> = p.iter().map(|(n, _)| n.clone()).collect();
        assert_eq!(names.len(), p.len());
        for (name, c) in &p {
            let Color::Spot { ink, tint, .. } = *c else { panic!("{name}") };
            assert_eq!(ink, spot_ink_id(name));
            assert_eq!(tint, 1.0);
            let parts: Vec<f32> = name
                .trim_start_matches("OS ")
                .split(' ')
                .map(|w| w[1..].parse().unwrap())
                .collect();
            let (a, b) = open_spot_ab(parts[1], parts[2]);
            let want = spot_color(name, Color::Lab { l: parts[0], a, b });
            assert_eq!(*c, want, "{name}");
        }
        assert!(builtin_palettes().iter().any(|q| q.key == "palette.open_spot"));
    }

    /// #6395: every name of the default palettes has its translation key,
    /// a built-in swatch's name is shown through it, and a name of the
    /// user's (even "White" on another colour) stays as typed.
    #[test]
    fn default_palette_names_are_shown_in_the_interface_language() {
        for (name, c) in default_cmyk().into_iter().chain(default_rgb()) {
            if name.ends_with("% Black") {
                assert_eq!(shown_color_name(&name, c), name);
                continue;
            }
            let key = format!("palette_color.{}", color_name_slug(&name));
            assert_ne!(crate::i18n::tr(&key), key, "{name} has no key");
            assert_eq!(shown_color_name(&name, c), name, "English shows {name}");
        }
        assert_eq!(color_name_slug("Dark Navy Blue"), "dark_navy_blue");
        assert_eq!(shown_color_name("White", Color::rgb8(250, 250, 250)), "White");
        assert_eq!(shown_color_name("My White", Color::WHITE), "My White");
        crate::i18n::with_thread_language("pt-BR", || {
            let white = default_cmyk().into_iter().find(|(n, _)| n == "White").expect("white");
            assert_eq!(shown_color_name(&white.0, white.1), "Branco");
            let grey = default_cmyk().into_iter().find(|(n, _)| n == "90% Black").expect("90%");
            assert_eq!(shown_color_name(&grey.0, grey.1), "90% Preto");
            assert_eq!(shown_color_name("White", Color::rgb8(250, 250, 250)), "White");
        });
    }

    /// The default palette follows its rule: the basics first (what the
    /// strip always began with), 95 swatches ending with Registration
    /// Black, unique names, whole percentages, and an RGB twin with the
    /// same names up to Deep Blue and no repeated value.
    #[test]
    fn the_default_palette_follows_its_rule() {
        let cmyk = default_cmyk();
        assert_eq!(cmyk.len(), 95);
        let names: Vec<&str> = cmyk.iter().map(|(n, _)| n.as_str()).collect();
        let distinct: std::collections::HashSet<&&str> = names.iter().collect();
        assert_eq!(distinct.len(), 95, "names are unique");
        // The first part is the basics, in order.
        let basics: [(&str, [f32; 4]); 22] = [
            ("Black", [0.0, 0.0, 0.0, 100.0]),
            ("90% Black", [0.0, 0.0, 0.0, 90.0]),
            ("80% Black", [0.0, 0.0, 0.0, 80.0]),
            ("70% Black", [0.0, 0.0, 0.0, 70.0]),
            ("60% Black", [0.0, 0.0, 0.0, 60.0]),
            ("50% Black", [0.0, 0.0, 0.0, 50.0]),
            ("40% Black", [0.0, 0.0, 0.0, 40.0]),
            ("30% Black", [0.0, 0.0, 0.0, 30.0]),
            ("20% Black", [0.0, 0.0, 0.0, 20.0]),
            ("10% Black", [0.0, 0.0, 0.0, 10.0]),
            ("White", [0.0, 0.0, 0.0, 0.0]),
            ("Blue", [100.0, 100.0, 0.0, 0.0]),
            ("Cyan", [100.0, 0.0, 0.0, 0.0]),
            ("Green", [100.0, 0.0, 100.0, 0.0]),
            ("Yellow", [0.0, 0.0, 100.0, 0.0]),
            ("Red", [0.0, 100.0, 100.0, 0.0]),
            ("Magenta", [0.0, 100.0, 0.0, 0.0]),
            ("Purple", [20.0, 80.0, 0.0, 20.0]),
            ("Orange", [0.0, 60.0, 100.0, 0.0]),
            ("Pink", [0.0, 40.0, 20.0, 0.0]),
            ("Dark Brown", [0.0, 20.0, 20.0, 60.0]),
            ("Powder Blue", [20.0, 20.0, 0.0, 0.0]),
        ];
        for (i, (name, [c, m, y, k])) in basics.iter().enumerate() {
            assert_eq!(names[i], *name);
            assert_eq!(cmyk[i].1, Color::cmyk_pct(*c, *m, *y, *k));
        }
        // Five swatches are left out of the first 50: the 27th, 33rd,
        // 38th, 44th and 49th of the classic order (Navy Blue, Ocean
        // Green, and so on), and none of the fanciful names remain.
        for gone in [
            "Navy Blue",
            "Kentucky Green",
            "Martian Green",
            "Easter Purple",
        ] {
            assert!(!names.contains(&gone), "{gone}");
        }
        assert_eq!(names[22], "Pastel Blue");
        assert_eq!(names[26], "Dark Navy Blue");
        assert_eq!(names[93], "Deep Blue");
        // Last, the black of all four inks, for marks on every plate
        // (#3666).
        assert_eq!(names[94], REGISTRATION_BLACK);
        assert_eq!(cmyk[94].1, Color::cmyk_pct(100.0, 100.0, 100.0, 100.0));
        let find = |n: &str| cmyk.iter().find(|(m, _)| m == n).map(|(_, c)| *c);
        assert_eq!(
            find("Dusty Blue"),
            Some(Color::cmyk_pct(40.0, 40.0, 0.0, 20.0))
        );
        // Every ink is a whole percentage.
        for (n, c) in &cmyk {
            let Color::Cmyk { c, m, y, k } = *c else {
                panic!("{n} is not CMYK");
            };
            for v in [c, m, y, k] {
                assert!(((v * 100.0).round() - v * 100.0).abs() < 0.01, "{n}");
            }
        }
        let rgb = default_rgb();
        let rgb_names: Vec<&str> = rgb.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(rgb_names, names[..94]);
        let values: std::collections::HashSet<[u8; 3]> =
            rgb.iter().map(|(_, c)| c.to_rgb8()).collect();
        assert_eq!(values.len(), 94, "RGB values are unique");
    }

    /// A swatches file (.aco) holding its colours twice, first without
    /// names and then with them, gives the named list; Lab colours, which
    /// colour libraries are made of, come as Lab (they came as black, each
    /// named "Color n", #5674), and so do inks in hundredths of a percent.
    #[test]
    fn swatch_files_give_lab_colours_and_their_names() {
        let spec = |space: u16, w: [i32; 4]| {
            let mut v = space.to_be_bytes().to_vec();
            for x in w {
                v.extend((x as i16 as u16).to_be_bytes());
            }
            v
        };
        let colors = [
            (7u16, [6000, -2500, 4000, 0], "Ink 101 C"),
            (9, [10000, 0, 5000, 2500], "Wide"),
            (0, [65535 - 65536, 0, 0, 0], "Red"),
        ];
        let mut first = vec![0u8, 1, 0, 3];
        let mut second = vec![0u8, 2, 0, 3];
        for (space, w, name) in colors {
            first.extend(spec(space, w));
            second.extend(spec(space, w));
            let units: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
            second.extend((units.len() as u32).to_be_bytes());
            for u in units {
                second.extend(u.to_be_bytes());
            }
        }
        let both: Vec<u8> = first.iter().chain(second.iter()).copied().collect();
        for (data, named) in [(&both, true), (&second, true), (&first, false)] {
            let got = parse_aco(data);
            assert_eq!(got.len(), 3);
            match got[0].1 {
                Color::Lab { l, a, b } => {
                    assert!((l - 60.0).abs() < 1e-3 && (a + 25.0).abs() < 1e-3 && (b - 40.0).abs() < 1e-3)
                }
                other => panic!("{other:?}"),
            }
            assert_ne!(got[0].1.to_rgb8(), [0, 0, 0]);
            assert_eq!(got[1].1, Color::Cmyk { c: 1.0, m: 0.0, y: 0.5, k: 0.25 });
            assert_eq!(got[2].1, Color::Rgb { r: 1.0, g: 0.0, b: 0.0 });
            let names: Vec<&str> = got.iter().map(|(n, _)| n.as_str()).collect();
            if named {
                assert_eq!(names, ["Ink 101 C", "Wide", "Red"]);
            } else {
                assert_eq!(names, ["Color 1", "Color 2", "Color 3"]);
            }
        }
        // A file cut short anywhere gives what was whole, never a panic.
        for cut in 0..both.len() {
            let got = parse_aco(&both[..cut]);
            assert!(got.len() <= 3);
        }
    }

    /// Open Palette lists the extensions it accepts, XML among them,
    /// and a small XML palette comes in with its names and values (#882).
    #[test]
    fn xml_palettes_open_with_names_and_values() {
        assert!(PALETTE_EXTENSIONS.contains(&"xml"));
        assert_eq!(
            filter_label("Palettes", PALETTE_EXTENSIONS),
            "Palettes (*.tdpal, *.xml, *.gpl, *.ase, *.aco, *.acb, *.cpl, *.json)"
        );
        let xml = br#"<?xml version="1.0" encoding="utf-8"?>
<palette guid="00000000-0000-0000-0000-000000000000" name="Test Inks">
  <colors>
    <page>
      <color cs="CMYK" name="Sky &amp; Sea" tints="0.6,0.1,0,0"/>
      <color cs="RGB" name="Orange" tints="1,0.5,0"/>
      <color cs="LAB" name="L76 a-14 b66" tints="0.764706,0.447059,0.760784"/>
      <color cs="SPOT INK 1" name="Spot" tints="1"/>
    </page>
  </colors>
</palette>"#;
        let dir = std::env::temp_dir().join(format!("td-pal-xml-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Test Inks.XML");
        std::fs::write(&path, xml).unwrap();
        let p = load_palette(&path);
        std::fs::remove_dir_all(&dir).ok();
        let p = p.unwrap();
        assert_eq!(p.name, "Test Inks");
        let names: Vec<&str> = p.colors.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["Sky & Sea", "Orange", "L76 a-14 b66"]);
        assert_eq!(
            p.colors[0].1,
            Color::Cmyk {
                c: 0.6,
                m: 0.1,
                y: 0.0,
                k: 0.0
            }
        );
        assert_eq!(p.colors[1].1.to_rgb8(), [255, 128, 0]);
        assert!(matches!(p.colors[2].1, Color::Lab { .. }));
    }

    /// A named colour space marked process="true" is a process colour with
    /// a name: it opens as that colour, not as a spot ink (#5252).
    #[test]
    fn process_colour_spaces_in_xml_open_as_process_colours() {
        let xml = br#"<?xml version="1.0"?>
<palette name="Mixed.xml"><colorspaces><cs name="Ink Red" fixedID="1"><color cs="CMYK" tints="0,1,1,0"/></cs><cs name="Proc Blue" fixedID="2" process="true"><color cs="CMYK" tints="1,0.5,0,0"/></cs></colorspaces><colors><page><color cs="Ink Red" name="Ink Red" tints="1"/><color cs="Proc Blue" name="Proc Blue" tints="1"/></page></colors></palette>"#;
        let colors = parse_xml(xml).unwrap();
        assert_eq!(colors.len(), 2);
        assert!(matches!(colors[0].1, Color::Spot { .. }));
        assert_eq!(colors[1].0, "Proc Blue");
        assert_eq!(
            colors[1].1,
            Color::Cmyk {
                c: 1.0,
                m: 0.5,
                y: 0.0,
                k: 0.0
            }
        );
    }

    /// A spot colour library as CorelDRAW writes it (a Pantone palette):
    /// the inks named in `<colorspaces>` with their looks, the page's
    /// colours naming the ink as their colour space. Each colour comes in
    /// once, named, as the spot colour of its ink with its CMYK look as the
    /// stand-in; the looks were read as colours of their own, so every
    /// colour came twice, nameless and in process inks (#882).
    #[test]
    fn spot_libraries_in_xml_open_as_named_spot_colours() {
        let xml = br#"<?xml version="1.0"?>
<palette guid="a74d62e5-0000-0000-0000-000000000000" fixedID="36" name="Inks.xml" prefix="INK "><colorspaces><cs name="INK Yellow C" fixedID="1" version="1500"><color cs="CMYK" tints="0,0.01,1,0"/><color cs="LAB" tints="0.8898,0.4968,0.9367"/><color cs="sRGB" tints="0.996,0.867,0"/></cs><cs name="INK Trans. White" fixedID="19" version="1500"><color cs="LAB" tints="1.0,0.5,0.5"/><color cs="CMYK" tints="0,0,0,0"/></cs><cs name="INK Lab Only" fixedID="20" version="1500"><color cs="LAB" tints="0.5,0.5,0.5"/></cs></colorspaces><colors><page><color cs="INK Trans. White" name="INK Trans. White" tints="1"/><color cs="INK Yellow C" name="INK Yellow C" tints="1"/><color cs="INK Lab Only" tints="0.5"/><color cs="CMYK" name="Process" tints="1,0,0,0"/></page></colors></palette>"#;
        let colors = parse_xml(xml).unwrap();
        let names: Vec<&str> = colors.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            [
                "INK Trans. White",
                "INK Yellow C",
                "INK Lab Only",
                "Process"
            ]
        );
        match colors[1].1 {
            Color::Spot {
                ink,
                tint,
                c,
                m,
                y,
                k,
            } => {
                assert_eq!(ink, spot_ink_id("INK Yellow C"));
                assert_eq!(tint, 1.0);
                assert_eq!([c, m, y, k], [0.0, 0.01, 1.0, 0.0]);
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(colors[0].1, Color::Spot { c, m, y, k, .. } if [c, m, y, k] == [0.0; 4]));
        // An ink with a Lab look only: still the spot colour, at the tint
        // the page gives.
        assert!(matches!(colors[2].1, Color::Spot { tint, .. } if tint == 0.5));
        assert_eq!(
            colors[3].1,
            Color::Cmyk {
                c: 1.0,
                m: 0.0,
                y: 0.0,
                k: 0.0
            }
        );
    }

    /// XML that holds no colour that can be read says so instead of
    /// adding an empty palette; broken XML never panics.
    #[test]
    fn xml_palettes_without_readable_colours_are_errors() {
        assert!(parse_xml(b"").is_err());
        assert!(parse_xml(b"<palette><colors></colors></palette>").is_err());
        let e = parse_xml(br#"<color cs="SPOT" name="Ink" tints="1"/>"#).unwrap_err();
        assert!(e.contains("spot"), "{e}");
        assert!(parse_xml(&[0xff, 0xfe, b'<', 0, b'c']).is_err());
        assert!(parse_xml(b"<color cs=\"CMYK\" name=\"cut").is_err());
    }

    #[test]
    fn gpl_parses_lines() {
        let v = parse_gpl("GIMP Palette\nName: x\n#\n255 0 0\tRed\n0 0 255 Blue\n");
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].0, "Red");
        assert_eq!(v[1].1.to_rgb8(), [0, 0, 255]);
    }

    #[test]
    fn ase_round_trip_of_one_rgb_colour() {
        // Hand-built ASE with one RGB entry named "A".
        let mut d = Vec::new();
        d.extend_from_slice(b"ASEF");
        d.extend_from_slice(&1u16.to_be_bytes());
        d.extend_from_slice(&0u16.to_be_bytes());
        d.extend_from_slice(&1u32.to_be_bytes());
        let mut body = Vec::new();
        body.extend_from_slice(&2u16.to_be_bytes()); // name length incl. null
        body.extend_from_slice(&(b'A' as u16).to_be_bytes());
        body.extend_from_slice(&0u16.to_be_bytes());
        body.extend_from_slice(b"RGB ");
        for v in [1.0f32, 0.5, 0.0] {
            body.extend_from_slice(&v.to_be_bytes());
        }
        body.extend_from_slice(&0u16.to_be_bytes());
        d.extend_from_slice(&1u16.to_be_bytes());
        d.extend_from_slice(&(body.len() as u32).to_be_bytes());
        d.extend_from_slice(&body);
        let v = parse_ase(&d);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].0, "A");
        assert_eq!(v[0].1.to_rgb8(), [255, 128, 0]);
    }

    /// Palettes written as swatch exchange files read back the same
    /// (#4564).
    #[test]
    fn written_ase_reads_back() {
        let colors = vec![
            ("Sea".to_string(), Color::rgb8(42, 157, 143)),
            ("Sünny".to_string(), Color::rgb8(233, 196, 106)),
        ];
        let back = parse_ase(&write_ase(&colors));
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].0, "Sea");
        assert_eq!(back[1].0, "Sünny");
        assert_eq!(back[1].1.to_rgb8(), [233, 196, 106]);
    }

    /// CMYK, gray and spot colours keep their model in a written swatch
    /// exchange file; a spot colour comes back as the same ink.
    #[test]
    fn written_ase_keeps_cmyk_and_spot_colours() {
        let ink = spot_color("Gold 1", Color::Cmyk { c: 0.0, m: 0.2, y: 0.8, k: 0.1 });
        let colors = vec![
            ("Cyan".to_string(), Color::Cmyk { c: 1.0, m: 0.0, y: 0.0, k: 0.0 }),
            ("Gold 1".to_string(), ink),
            ("Mid".to_string(), Color::Gray { v: 0.5 }),
        ];
        let back = parse_ase(&write_ase(&colors));
        assert_eq!(back, colors);
    }

    /// A spot entry (colour type 1) of a colour book.
    fn ase_spot(name: &str, cmyk: [f32; 4], kind: u16) -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(b"ASEF");
        d.extend_from_slice(&1u16.to_be_bytes());
        d.extend_from_slice(&0u16.to_be_bytes());
        d.extend_from_slice(&1u32.to_be_bytes());
        let units: Vec<u16> = name.encode_utf16().collect();
        let mut body = Vec::new();
        body.extend_from_slice(&((units.len() + 1) as u16).to_be_bytes());
        for u in units {
            body.extend_from_slice(&u.to_be_bytes());
        }
        body.extend_from_slice(&0u16.to_be_bytes());
        body.extend_from_slice(b"CMYK");
        for v in cmyk {
            body.extend_from_slice(&v.to_be_bytes());
        }
        body.extend_from_slice(&kind.to_be_bytes());
        d.extend_from_slice(&1u16.to_be_bytes());
        d.extend_from_slice(&(body.len() as u32).to_be_bytes());
        d.extend_from_slice(&body);
        d
    }

    #[test]
    fn tdpal_spot_colours_keep_their_ink_by_name() {
        let dir = std::env::temp_dir().join(format!("td_spot_pal_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("uv.tdpal");
        let white = spot_color("Spot_1_W", Color::cmyk_pct(0.0, 0.0, 0.0, 20.0));
        let pal = Palette {
            name: "UV".into(),
            key: "",
            colors: vec![("Spot_1_W".into(), white), ("Plain".into(), Color::BLACK)],
            builtin: false,
            path: None,
        };
        save_palette(&pal, &path).expect("saved");
        let back = load_palette(&path).expect("loaded");
        assert_eq!(back.colors[0], ("Spot_1_W".to_string(), white));
        assert_eq!(back.colors[1].1, Color::BLACK);
        // A name edited in the file gives the ink of the new name.
        let text = std::fs::read_to_string(&path)
            .expect("read")
            .replace("Spot_1_W", "Spot_3_K");
        std::fs::write(&path, text).expect("written");
        let back = load_palette(&path).expect("loaded");
        let Color::Spot { ink, .. } = back.colors[0].1 else {
            panic!("not a spot colour: {:?}", back.colors[0]);
        };
        assert_eq!(ink, spot_ink_id("Spot_3_K"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn colour_book_spot_entries_are_spot_colours() {
        let v = parse_ase(&ase_spot("Gold 871", [0.0, 0.2, 0.8, 0.1], 1));
        assert_eq!(v.len(), 1);
        let Color::Spot { ink, tint, m, .. } = v[0].1 else {
            panic!("{:?}", v[0].1);
        };
        assert_eq!(ink, spot_ink_id("Gold 871"));
        assert!(ink & 0x8000_0000 != 0);
        assert_eq!(tint, 1.0);
        assert!((m - 0.2).abs() < 1e-6);
        // Global and normal entries stay process colours.
        for kind in [0, 2] {
            let v = parse_ase(&ase_spot("Gold 871", [0.0, 0.2, 0.8, 0.1], kind));
            assert!(matches!(v[0].1, Color::Cmyk { .. }));
        }
        assert_eq!(spot_ink_id(" Gold 871 "), spot_ink_id("Gold 871"));
        assert_ne!(spot_ink_id("Gold 871"), spot_ink_id("Gold 872"));
    }

    /// Opening a palette file adds that one palette in a strip of its
    /// own, the default palette staying first; the same file again adds
    /// nothing more. A locked palette keeps its colours (#1343).
    #[test]
    fn opening_a_palette_adds_one_and_a_locked_one_keeps_its_colours() {
        let mut app = crate::app::App::headless();
        let before = app.palettes.len();
        let main = app.palette.clone();
        let file = |c: Color| Palette {
            name: "Mine".into(),
            key: "",
            colors: vec![("One".into(), c)],
            builtin: false,
            path: Some(std::path::PathBuf::from("/palettes/mine.xml")),
        };
        app.add_palette(file(Color::rgb8(255, 0, 0)));
        assert_eq!(app.palettes.len(), before + 1);
        assert_eq!(app.visible_palettes, vec![0, before]);
        assert_eq!(app.palette, main, "the default palette stays first");
        assert_eq!(app.extra_palettes.len(), 1);
        // The same file again: still one, with its colours read anew.
        app.add_palette(file(Color::rgb8(0, 255, 0)));
        assert_eq!(app.palettes.len(), before + 1);
        assert_eq!(app.visible_palettes, vec![0, before]);
        assert_eq!(app.palettes[before].colors[0].1, Color::rgb8(0, 255, 0));
        // Locked, the palette keeps its colours; unlocked, it takes them.
        app.toggle_palette_lock(before);
        assert!(app.palette_locked(before));
        app.add_palette(file(Color::rgb8(0, 0, 255)));
        assert_eq!(app.palettes[before].colors[0].1, Color::rgb8(0, 255, 0));
        app.toggle_palette_lock(before);
        assert!(!app.palette_locked(before));
        app.add_palette(file(Color::rgb8(0, 0, 255)));
        assert_eq!(app.palettes[before].colors[0].1, Color::rgb8(0, 0, 255));
    }

    #[test]
    fn a_colour_book_spot_colour_brings_its_ink_along() {
        use tracedraw_core::{Fill, ShapeKind};
        let mut app = crate::app::App::headless();
        let gold = spot_color("Gold 871", Color::cmyk_pct(0.0, 20.0, 80.0, 10.0));
        app.palettes.push(Palette {
            name: "Book".into(),
            key: "",
            colors: vec![("Gold 871".into(), gold)],
            builtin: false,
            path: None,
        });
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        app.select(vec![id]);
        app.apply_fill(Fill::Solid(gold));
        assert_eq!(app.doc().inks.len(), 1);
        assert_eq!(app.doc().inks[0].name, "Gold 871");
        // Applied again (as an outline too): still one ink.
        app.apply_outline_color(Some(gold));
        assert_eq!(app.doc().inks.len(), 1);
        // The ink went in with the fill: undoing the outline and the fill
        // takes it out.
        app.undo();
        app.undo();
        assert!(app.doc().inks.is_empty());
    }

    fn acb_text_bytes(d: &mut Vec<u8>, text: &str) {
        let units: Vec<u16> = text.encode_utf16().collect();
        d.extend_from_slice(&(units.len() as u32).to_be_bytes());
        for u in units {
            d.extend_from_slice(&u.to_be_bytes());
        }
    }

    /// A small colour book: CMYK records (ink stored as 255 minus the
    /// amount), one empty place, the given trailer.
    fn acb_book(trailer: &[u8]) -> Vec<u8> {
        let mut d = b"8BCB".to_vec();
        d.extend_from_slice(&1u16.to_be_bytes());
        d.extend_from_slice(&3001u16.to_be_bytes());
        acb_text_bytes(&mut d, "$$$/colorbook/shop/title=Shop Inks^R");
        acb_text_bytes(&mut d, "INK ");
        acb_text_bytes(&mut d, " C");
        acb_text_bytes(&mut d, "");
        d.extend_from_slice(&3u16.to_be_bytes());
        d.extend_from_slice(&7u16.to_be_bytes());
        d.extend_from_slice(&0u16.to_be_bytes());
        d.extend_from_slice(&2u16.to_be_bytes());
        for (name, code, v) in [
            ("101", b"INK101", [255u8, 0, 255, 255]),
            ("", b"      ", [255, 255, 255, 255]),
            ("Warm Red", b"WARMRD", [255, 51, 0, 255]),
        ] {
            acb_text_bytes(&mut d, name);
            d.extend_from_slice(code);
            d.extend_from_slice(&v);
        }
        d.extend_from_slice(trailer);
        d
    }

    #[test]
    fn colour_books_open_as_named_spot_colours() {
        let (title, v) = parse_acb(&acb_book(b"spflspot"));
        assert_eq!(title.as_deref(), Some("Shop Inks\u{ae}"));
        assert_eq!(v.len(), 2, "the empty place is left out");
        assert_eq!(v[0].0, "INK 101 C");
        assert_eq!(v[1].0, "INK Warm Red C");
        match v[0].1 {
            Color::Spot { ink, tint, c, m, y, k } => {
                assert_eq!(ink, spot_ink_id("INK 101 C"));
                assert_eq!(tint, 1.0);
                assert!(c.abs() < 1e-3 && (m - 1.0).abs() < 1e-3 && y.abs() < 1e-3 && k.abs() < 1e-3);
            }
            ref other => panic!("not a spot colour: {other:?}"),
        }
        let (_, process) = parse_acb(&acb_book(b"spflproc"));
        assert!(matches!(process[1].1, Color::Cmyk { m, y, .. } if (m - 0.8).abs() < 1e-3 && (y - 1.0).abs() < 1e-3));
        assert!(parse_acb(b"8BCB").1.is_empty());
        assert!(parse_acb(b"ASEF....").1.is_empty());
        let mut cut = acb_book(b"spflspot");
        cut.truncate(60);
        let _ = parse_acb(&cut);
    }

    #[test]
    fn colour_book_lab_and_rgb_records() {
        let mut d = b"8BCB".to_vec();
        d.extend_from_slice(&[0, 1, 0, 1]);
        for t in ["Lab book", "", "", ""] {
            acb_text_bytes(&mut d, t);
        }
        d.extend_from_slice(&[0, 1, 0, 1, 0, 0, 0, 7]);
        acb_text_bytes(&mut d, "Mid");
        d.extend_from_slice(b"MID   ");
        d.extend_from_slice(&[128, 148, 108]);
        let (_, v) = parse_acb(&d);
        match v[0].1 {
            Color::Spot { .. } => {}
            ref other => panic!("{other:?}"),
        }
        let mut d = b"8BCB".to_vec();
        d.extend_from_slice(&[0, 1, 0, 1]);
        for t in ["RGB book", "", "", ""] {
            acb_text_bytes(&mut d, t);
        }
        d.extend_from_slice(&[0, 1, 0, 1, 0, 0, 0, 0]);
        acb_text_bytes(&mut d, "Red");
        d.extend_from_slice(b"RED   ");
        d.extend_from_slice(&[255, 0, 0]);
        d.extend_from_slice(b"spflproc");
        let (_, v) = parse_acb(&d);
        assert_eq!(v, vec![("Red".to_string(), Color::Rgb { r: 1.0, g: 0.0, b: 0.0 })]);
    }

    /// One 12-byte .cpl colour value of `model` with `values` at bytes
    /// 4.. of its 8-byte block.
    fn cpl_val(model: u16, values: &[u8]) -> Vec<u8> {
        let mut d = model.to_le_bytes().to_vec();
        d.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let mut block = values.to_vec();
        block.resize(4, 0);
        d.extend_from_slice(&block);
        d
    }

    #[test]
    fn custom_cpl_palettes_open_with_names() {
        let mut d = vec![0xDC, 0xDC, 4];
        d.extend_from_slice(b"Mine");
        d.extend_from_slice(&3u16.to_le_bytes());
        d.extend(cpl_val(2, &[0, 100, 100, 0]));
        d.push(3);
        d.extend_from_slice(b"Red");
        d.extend(cpl_val(5, &[255, 0, 0]));
        d.push(4);
        d.extend_from_slice(b"Blue");
        d.extend(cpl_val(9, &[255]));
        d.push(0);
        let (title, v) = parse_cpl(&d);
        assert_eq!(title.as_deref(), Some("Mine"));
        assert_eq!(v.len(), 3);
        assert_eq!(v[0], ("Red".into(), Color::Cmyk { c: 0.0, m: 1.0, y: 1.0, k: 0.0 }));
        assert_eq!(v[1], ("Blue".into(), Color::Rgb { r: 0.0, g: 0.0, b: 1.0 }));
        assert_eq!(v[2].1, Color::Gray { v: 0.0 });
    }

    /// A sectioned .cpl (name, kind, colours) of a spot-ink kind, with the
    /// long records (an id and a second value) and UTF-16 names.
    #[test]
    fn spot_cpl_palettes_open_as_named_spot_colours() {
        let name: Vec<u8> = "Inks".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        let mut body = Vec::new();
        let name_at = 2 + 4 + 3 * 8;
        body.push(4u8);
        body.extend_from_slice(&name);
        let kind_at = name_at + body.len();
        body.extend_from_slice(&8u16.to_le_bytes());
        let colors_at = name_at + body.len();
        body.extend_from_slice(&2u16.to_le_bytes());
        for (label, cmyk) in [("Gold 1", [0u8, 20, 80, 10]), ("UNASSIGNED", [0, 0, 0, 0])] {
            body.extend_from_slice(&7u32.to_le_bytes());
            body.extend(cpl_val(2, &cmyk));
            body.extend(cpl_val(2, &cmyk));
            let units: Vec<u16> = label.encode_utf16().collect();
            body.push(units.len() as u8);
            for u in units {
                body.extend_from_slice(&u.to_le_bytes());
            }
            body.extend_from_slice(&[0; 12]);
        }
        let mut d = vec![0xCD, 0xDD];
        d.extend_from_slice(&3u32.to_le_bytes());
        for (id, at) in [(0u32, name_at), (1, kind_at), (2, colors_at)] {
            d.extend_from_slice(&id.to_le_bytes());
            d.extend_from_slice(&(at as u32).to_le_bytes());
        }
        d.extend(body);
        let (title, v) = parse_cpl(&d);
        assert_eq!(title.as_deref(), Some("Inks"));
        assert_eq!(v.len(), 1, "unassigned places are left out");
        assert_eq!(v[0].0, "Gold 1");
        assert!(matches!(v[0].1, Color::Spot { ink, .. } if ink == spot_ink_id("Gold 1")));
        assert!(parse_cpl(&[0xCD, 0xDD, 9]).1.is_empty());
        assert!(parse_cpl(b"").1.is_empty());
    }

    /// Read-only palette formats are never written over.
    #[test]
    fn read_only_palette_files_are_not_written_over() {
        let dir = std::env::temp_dir().join(format!("td-pal-ro-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("book.acb");
        let bytes = acb_book(b"spflspot");
        std::fs::write(&path, &bytes).unwrap();
        let p = load_palette(&path).unwrap();
        assert!(save_palette(&p, &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes, "the book is untouched");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn colour_book_files_open_with_their_title() {
        let dir = std::env::temp_dir().join(format!("td-pal-acb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("book.acb");
        std::fs::write(&path, acb_book(b"spflspot")).unwrap();
        let p = load_palette(&path).unwrap();
        assert_eq!(p.name, "Shop Inks\u{ae}");
        assert_eq!(p.colors.len(), 2);
        let bad = dir.join("bad.cpl");
        std::fs::write(&bad, [1u8, 2, 3]).unwrap();
        assert!(load_palette(&bad).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Import Palette Library copies the files that read as palettes into
    /// the palette folder and lists them without opening bars; the next
    /// start lists them again; a bad file is named in the status bar.
    #[test]
    fn imported_palette_libraries_stay_listed() {
        let root = std::env::temp_dir().join(format!("td-pal-lib-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let src = root.join("from");
        let lib = root.join("palettes");
        std::fs::create_dir_all(&src).unwrap();
        let book = src.join("inks.acb");
        std::fs::write(&book, acb_book(b"spflspot")).unwrap();
        let bad = src.join("broken.cpl");
        std::fs::write(&bad, [0u8; 3]).unwrap();
        let mut app = crate::app::App::headless();
        let before = app.palettes.len();
        let bars = app.settings.palette_bars.len();
        let n = app.import_palette_files_to(&lib, &[book.clone(), bad.clone()]);
        assert_eq!(n, 1);
        assert!(lib.join("inks.acb").is_file(), "copied into the folder");
        assert!(!lib.join("broken.cpl").exists());
        assert_eq!(app.palettes.len(), before + 1);
        assert_eq!(app.settings.palette_bars.len(), bars, "no bar opens");
        assert!(app.status.contains("broken.cpl"), "{}", app.status);
        let p = app.palettes.last().unwrap();
        assert_eq!(p.name, "Shop Inks\u{ae}");
        assert_eq!(p.path.as_deref(), Some(lib.join("inks.acb").as_path()));
        // Imported again: replaced, not doubled.
        app.import_palette_files_to(&lib, &[book]);
        assert_eq!(app.palettes.len(), before + 1);
        // The next start.
        let mut next = crate::app::App::headless();
        next.restore_library_palettes_from(&lib);
        next.restore_library_palettes_from(&lib);
        assert_eq!(next.palettes.len(), before + 1, "listed once");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn harmonies_have_expected_counts() {
        let base = Color::rgb8(200, 30, 30);
        assert_eq!(Harmony::Triadic.colors(base).len(), 3);
        assert_eq!(Harmony::Tetradic.colors(base).len(), 4);
        let comp = Harmony::Complementary.colors(base)[1];
        let (h, _, _) = comp.to_hsb();
        assert!((h - 180.0).abs() < 2.0, "{h}");
    }
}
