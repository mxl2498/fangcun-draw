//! Print Merge: the records, their fields and the merge itself (see
//! `docs/behavior/print-merge.md`). The dialog edits a
//! [`PrintMergeState`]; [`perform`] turns the current page into one page
//! per record.

use crate::app::App;
use crate::i18n::trf;
use crate::ui::dialogs::PrintMergeState;
use tracedraw_core::geometry::{Rect, Shape as _};
use tracedraw_core::{Color, Command, Fill, LayerId, Shape, ShapeKind, TextSpan};

/// What a field holds.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum FieldKind {
    /// Text put in place of `<Field>` in every text object.
    #[default]
    Text,
    /// A counter: `start`, then `step` more each record, written in
    /// `format` (numbers padded with zeros to `digits` digits); its cells
    /// are not typed in.
    Number {
        start: i64,
        step: i64,
        digits: u32,
        format: NumberFormat,
    },
    /// A random whole number from `min` to `max` (both included) for
    /// each record, padded with zeros to `digits` digits after `prefix`;
    /// with `unique`, no number comes twice in the batch. The numbers come
    /// from `seed`, so the merge, its preview and its print show the same
    /// ones until they are drawn again; its cells are not typed in.
    Random {
        min: i64,
        max: i64,
        digits: u32,
        prefix: String,
        unique: bool,
        seed: u64,
    },
    /// The path of a picture (relative paths from the data file's folder);
    /// a text object holding only `<Field>` becomes the picture, fitted in
    /// its box.
    Image,
    /// A QR code of the cell's text in place of a text object holding only
    /// `<Field>`, as large as the box allows.
    Qr,
}

/// How a number field writes its counter: the Format of Add Column and
/// Configure Columns (#930).
#[derive(Debug, Clone, PartialEq, Default)]
pub enum NumberFormat {
    /// 1, 2, 3, padded with zeros to the field's digits.
    #[default]
    Digits,
    /// A, B, C ... Z, AA, AB: 1 is A, 26 is Z, 27 is AA.
    Upper,
    /// a, b, c ... z, aa, ab, the same in small letters.
    Lower,
    /// The number padded as for `Digits`, between a text of the user's
    /// own before it and one after it (tickets "T-0001", serial numbers).
    Custom { prefix: String, suffix: String },
}

impl NumberFormat {
    /// The index in the Format list: 0 digits, 1 capitals, 2 small
    /// letters, 3 custom.
    pub fn index(&self) -> usize {
        match self {
            NumberFormat::Digits => 0,
            NumberFormat::Upper => 1,
            NumberFormat::Lower => 2,
            NumberFormat::Custom { .. } => 3,
        }
    }

    /// The format at `index` of the Format list; a custom one starts with
    /// no text around the number.
    pub fn from_index(index: usize) -> NumberFormat {
        match index {
            1 => NumberFormat::Upper,
            2 => NumberFormat::Lower,
            3 => NumberFormat::Custom {
                prefix: String::new(),
                suffix: String::new(),
            },
            _ => NumberFormat::Digits,
        }
    }

    /// The i18n keys of the Format list, in index order.
    pub const KEYS: [&'static str; 4] = [
        "merge.format_digits",
        "merge.format_upper",
        "merge.format_lower",
        "merge.format_custom",
    ];

    /// `n` written in this format, numbers padded to `digits` digits.
    /// Letters count from 1 (A); 0 and below have no letters and are
    /// written as numbers.
    pub fn write(&self, n: i64, digits: u32) -> String {
        let number = || {
            let width = digits.min(30) as usize;
            if n < 0 {
                format!("-{:0width$}", n.unsigned_abs())
            } else {
                format!("{n:0width$}")
            }
        };
        match self {
            NumberFormat::Digits => number(),
            NumberFormat::Upper if n > 0 => letters(n.unsigned_abs(), b'A'),
            NumberFormat::Lower if n > 0 => letters(n.unsigned_abs(), b'a'),
            NumberFormat::Upper | NumberFormat::Lower => number(),
            NumberFormat::Custom { prefix, suffix } => format!("{prefix}{}{suffix}", number()),
        }
    }
}

/// `n` (1 or more) in letters from `first`: A to Z, then AA to ZZ, AAA...
fn letters(mut n: u64, first: u8) -> String {
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push(first + (n % 26) as u8);
        n /= 26;
    }
    out.reverse();
    String::from_utf8_lossy(&out).into_owned()
}

impl FieldKind {
    /// A field whose cells are worked out (a counter or random numbers),
    /// not typed in.
    pub fn is_generated(&self) -> bool {
        matches!(self, FieldKind::Number { .. } | FieldKind::Random { .. })
    }
}

/// A seed for a new draw of random numbers: the clock's nanoseconds,
/// mixed.
pub fn new_seed() -> u64 {
    let nanos = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    SplitMix(nanos).next()
}

/// The SplitMix64 generator: small, fast and the same everywhere, so a
/// seed gives the same numbers on every system.
struct SplitMix(u64);

impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number from 0 to `n - 1` (`n` at least 1).
    fn below(&mut self, n: u128) -> u128 {
        // The high half of a 64 x 128 bit product: even, with no bias
        // worth a mention for the ranges a merge uses.
        (u128::from(self.next()) * n) >> 64
    }
}

/// How many whole numbers there are from `min` to `max` (in either
/// order), both included.
pub fn range_size(min: i64, max: i64) -> u128 {
    (i128::from(max) - i128::from(min)).unsigned_abs() + 1
}

/// `count` random whole numbers from `min` to `max` (both included, in
/// either order) drawn from `seed`; with `unique`, all different, as many
/// as the range holds when it holds fewer than `count`.
pub fn random_numbers(min: i64, max: i64, count: usize, unique: bool, seed: u64) -> Vec<i64> {
    let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
    let size = range_size(lo, hi);
    let mut rng = SplitMix(seed);
    let at = |offset: u128| (i128::from(lo) + offset as i128) as i64;
    if !unique {
        return (0..count).map(|_| at(rng.below(size))).collect();
    }
    // A Fisher-Yates shuffle of the range, only as far as it is drawn,
    // keeping just the places it moved: any range, memory for `count`.
    let take = (count as u128).min(size) as usize;
    let mut moved: std::collections::HashMap<u128, u128> = std::collections::HashMap::new();
    let mut out = Vec::with_capacity(take);
    for i in 0..take as u128 {
        let j = i + rng.below(size - i);
        let pick = *moved.get(&j).unwrap_or(&j);
        let here = *moved.get(&i).unwrap_or(&i);
        moved.insert(j, here);
        out.push(at(pick));
    }
    out
}

/// Why the merge cannot be made: a random field with No repeats whose
/// range holds fewer numbers than there are records.
pub fn check(st: &PrintMergeState) -> Result<(), String> {
    for (i, name) in st.headers.iter().enumerate() {
        if let FieldKind::Random {
            min,
            max,
            unique: true,
            ..
        } = kind_of(st, i)
        {
            let size = range_size(min, max);
            if size < st.rows.len() as u128 {
                return Err(trf(
                    "merge.random_too_few",
                    &[
                        ("name", name.as_str()),
                        ("count", &st.rows.len().to_string()),
                        ("range", &size.to_string()),
                        ("min", &min.min(max).to_string()),
                        ("max", &max.max(min).to_string()),
                    ],
                ));
            }
        }
    }
    Ok(())
}

/// How a picture sits in the placeholder of a picture field: the Print
/// Merge docker's Align and scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scale {
    /// At its own size (its resolution, else 96 dpi), placed by the anchor.
    Actual,
    /// As large as fits inside, keeping its proportions.
    #[default]
    Fit,
    /// As small as covers the placeholder, keeping its proportions; the
    /// placeholder cuts what is outside.
    Fill,
    /// Stretched to the placeholder.
    Stretch,
}

impl Scale {
    pub const ALL: [Scale; 4] = [Scale::Actual, Scale::Fit, Scale::Fill, Scale::Stretch];

    /// How it is kept in the placeholder's object data.
    pub fn id(self) -> &'static str {
        match self {
            Scale::Actual => "actual",
            Scale::Fit => "fit",
            Scale::Fill => "fill",
            Scale::Stretch => "stretch",
        }
    }

    pub fn from_id(id: &str) -> Option<Scale> {
        Scale::ALL.into_iter().find(|s| s.id() == id)
    }

    /// i18n key of its name.
    pub fn key(self) -> &'static str {
        match self {
            Scale::Actual => "merge.scale_actual",
            Scale::Fit => "merge.scale_fit",
            Scale::Fill => "merge.scale_fill",
            Scale::Stretch => "merge.scale_stretch",
        }
    }
}

/// The object data names a placeholder keeps its Align and scale under.
pub const SCALE_DATA: &str = "PrintMerge.Scale";
pub const ANCHOR_DATA: &str = "PrintMerge.Anchor";

/// The object data a copy of a field made by On every page keeps: the id
/// of the field object on the page it was copied from, and the box the
/// copy was last put in ("x0 y0 x1 y1", mm). While the copy is still in
/// that box (not moved or resized by hand) it follows its original (#956).
pub const COPY_OF_DATA: &str = "PrintMerge.CopyOf";
pub const COPY_AT_DATA: &str = "PrintMerge.CopyAt";

/// `data` with the link of a copy of `original` put in `at`, replacing
/// any link it had.
pub fn copy_data(
    data: &[(String, String)],
    original: tracedraw_core::ShapeId,
    at: Rect,
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = data
        .iter()
        .filter(|(k, _)| k != COPY_OF_DATA && k != COPY_AT_DATA)
        .cloned()
        .collect();
    out.push((COPY_OF_DATA.to_string(), original.raw().to_string()));
    out.push((
        COPY_AT_DATA.to_string(),
        format!("{} {} {} {}", at.x0, at.y0, at.x1, at.y1),
    ));
    out
}

/// The original a copy made by On every page follows and the box it was
/// put in; `None` for any other object or unreadable data.
pub fn copy_link(s: &Shape) -> Option<(tracedraw_core::ShapeId, Rect)> {
    let get = |k: &str| s.data.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let id = get(COPY_OF_DATA)?.trim().parse::<u64>().ok()?;
    let v: Vec<f64> = get(COPY_AT_DATA)?
        .split_whitespace()
        .map(|t| t.parse::<f64>())
        .collect::<Result<_, _>>()
        .ok()?;
    match v.as_slice() {
        [x0, y0, x1, y1] if v.iter().all(|n| n.is_finite()) => {
            Some((tracedraw_core::ShapeId(id), Rect::new(*x0, *y0, *x1, *y1)))
        }
        _ => None,
    }
}

/// Two boxes the same within 0.01 mm.
pub fn same_box(a: Rect, b: Rect) -> bool {
    (a.x0 - b.x0).abs() < 0.01
        && (a.y0 - b.y0).abs() < 0.01
        && (a.x1 - b.x1).abs() < 0.01
        && (a.y1 - b.y1).abs() < 0.01
}

/// The move (and scale) that takes box `from` onto box `to`.
pub fn box_to_box(from: Rect, to: Rect) -> tracedraw_core::geometry::Affine {
    use tracedraw_core::geometry::Affine;
    let k = |a: f64, b: f64| {
        if a.abs() > 1e-9 && b.abs() > 1e-9 {
            b / a
        } else {
            1.0
        }
    };
    Affine::translate((to.x0, to.y0))
        * Affine::scale_non_uniform(k(from.width(), to.width()), k(from.height(), to.height()))
        * Affine::translate((-from.x0, -from.y0))
}

/// The commands that put `copy` (a copy made by On every page) in the box
/// of its original `original`, when it is still where it was put: the
/// field moved or resized on its page after it was copied moves the same
/// on the other pages; a copy moved by hand stays where it is (#956).
pub fn follow(copy: &Shape, original: &Shape) -> Vec<Command> {
    let Some((of, at)) = copy_link(copy) else {
        return Vec::new();
    };
    let (from, to) = (copy.bounds(), original.bounds());
    if of != original.id
        || copy.id == original.id
        || !same_box(from, at)
        || same_box(from, to)
        || ![to.x0, to.y0, to.x1, to.y1].iter().all(|v| v.is_finite())
    {
        return Vec::new();
    }
    vec![
        Command::TransformShapes {
            shapes: vec![copy.id],
            transform: box_to_box(from, to),
        },
        Command::SetObjectData {
            shape: copy.id,
            data: copy_data(&copy.data, of, to),
        },
    ]
}

/// [`follow`] for every copy on the drawing's pages whose original is
/// still there.
pub fn follow_originals(doc: &tracedraw_core::Document) -> Vec<Command> {
    let mut cmds = Vec::new();
    for s in doc
        .pages
        .iter()
        .flat_map(|p| p.layers.iter().flat_map(|l| l.shapes.iter()))
    {
        let Some((of, _)) = copy_link(s) else {
            continue;
        };
        if let Some(o) = doc.find_shape(of) {
            cmds.extend(follow(s, o));
        }
    }
    cmds
}

/// A placeholder's Align and scale: its object data, else (placeholders
/// made before the docker) filling it from the centre.
pub fn placement_of(s: &Shape) -> (Scale, u8) {
    let get = |k: &str| s.data.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let scale = get(SCALE_DATA)
        .and_then(Scale::from_id)
        .unwrap_or(Scale::Fill);
    let anchor = get(ANCHOR_DATA)
        .and_then(|v| v.parse::<u8>().ok())
        .filter(|a| *a < 9)
        .unwrap_or(4);
    (scale, anchor)
}

/// Where a picture `w` x `h` mm goes in `area` for `scale`; `anchor` is
/// the point of the area it is placed by, 0 top left to 8 bottom right
/// row by row (page space: y grows upward).
pub fn place(area: Rect, w: f64, h: f64, scale: Scale, anchor: u8) -> Rect {
    let (w, h) = (w.max(1e-9), h.max(1e-9));
    let (w, h) = match scale {
        Scale::Actual => (w, h),
        Scale::Fit => {
            let k = (area.width() / w).min(area.height() / h);
            (w * k, h * k)
        }
        Scale::Fill => {
            let k = (area.width() / w).max(area.height() / h);
            (w * k, h * k)
        }
        Scale::Stretch => return area,
    };
    let (col, row) = ((anchor % 3) as f64, (anchor / 3).min(2) as f64);
    let x0 = area.x0 + (area.width() - w) * col / 2.0;
    let y1 = area.y1 - (area.height() - h) * row / 2.0;
    Rect::new(x0, y1 - h, x0 + w, y1)
}

/// A picture field's picture: the PNG, its size in pixels and in mm.
#[derive(Clone)]
pub struct Picture {
    pub png: tracedraw_core::SharedBytes,
    pub px: (u32, u32),
    pub mm: (f64, f64),
}

/// The picture a cell names (relative paths from the data file's
/// folder), or `None` when it does not load.
pub fn picture(value: &str, base: Option<&std::path::Path>) -> Option<Picture> {
    let dirs: Vec<std::path::PathBuf> = base
        .and_then(|b| b.parent())
        .map(|d| d.to_path_buf())
        .into_iter()
        .collect();
    picture_in(value, &dirs)
}

/// The folders a picture cell's relative path is looked for in: the
/// pictures folder chosen in the Print Merge docker, then the data
/// file's folder (#460).
pub fn picture_dirs(st: &PrintMergeState) -> Vec<std::path::PathBuf> {
    let mut dirs: Vec<std::path::PathBuf> = st.pictures.iter().cloned().collect();
    if let Some(d) = st.path.as_deref().and_then(|p| p.parent()) {
        dirs.push(d.to_path_buf());
    }
    dirs
}

/// The extensions tried for a cell that names a picture without one (an
/// ID card's "1024" finds "1024.jpg").
const PICTURE_EXTENSIONS: [&str; 8] = ["jpg", "jpeg", "png", "webp", "bmp", "gif", "tif", "tiff"];

/// The bytes of the picture a cell names: an absolute path as it is, a
/// relative one in each of `dirs` in turn; a name without an extension
/// with each picture extension.
fn picture_bytes(value: &str, dirs: &[std::path::PathBuf]) -> Option<Vec<u8>> {
    let name = std::path::PathBuf::from(value.trim());
    let mut tries: Vec<std::path::PathBuf> = Vec::new();
    if name.is_absolute() {
        tries.push(name.clone());
    } else {
        tries.extend(dirs.iter().map(|d| d.join(&name)));
        tries.push(name.clone());
    }
    for t in tries {
        if let Ok(b) = crate::files::read(&t) {
            return Some(b);
        }
        if t.extension().is_none() {
            for ext in PICTURE_EXTENSIONS {
                for e in [ext.to_string(), ext.to_uppercase()] {
                    if let Ok(b) = crate::files::read(t.with_extension(&e)) {
                        return Some(b);
                    }
                }
            }
        }
    }
    None
}

/// The pictures directly inside `dir` (by their extension), in name
/// order ignoring case, numbers by their value ("2" before "10").
pub fn folder_pictures(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out: Vec<std::path::PathBuf> = crate::files::list_dir(dir)
        .into_iter()
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| PICTURE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        })
        .collect();
    out.sort_by_cached_key(|p| natural_key(&p.file_name().unwrap_or_default().to_string_lossy()));
    out
}

/// A sort key reading runs of digits as numbers and letters without case.
fn natural_key(name: &str) -> Vec<(u8, u128, String)> {
    let mut key = Vec::new();
    let mut chars = name.chars().peekable();
    while let Some(&c) = chars.peek() {
        let digit = c.is_ascii_digit();
        let mut run = String::new();
        while let Some(&c) = chars.peek() {
            if c.is_ascii_digit() != digit {
                break;
            }
            run.push(c);
            chars.next();
        }
        if digit {
            key.push((0, run.parse().unwrap_or(u128::MAX), String::new()));
        } else {
            key.push((1, 0, run.to_lowercase()));
        }
    }
    key
}

/// [`picture`] looked for in `dirs`.
pub fn picture_in(value: &str, dirs: &[std::path::PathBuf]) -> Option<Picture> {
    if value.trim().is_empty() {
        return None;
    }
    let bytes = picture_bytes(value, dirs)?;
    let (dx, dy) = crate::image_dpi::resolution(&bytes)
        .unwrap_or((crate::image_dpi::DEFAULT_DPI, crate::image_dpi::DEFAULT_DPI));
    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let png = crate::bitmap_fx::encode(&img)?;
    let (w, h) = img.dimensions();
    Some(Picture {
        png: png.into(),
        px: (w, h),
        mm: (w as f64 * 25.4 / dx, h as f64 * 25.4 / dy),
    })
}

/// The records of a data file: a CSV (comma, semicolon or tab, in any
/// encoding [`crate::export::decode_text`] reads) or an Excel workbook's
/// first sheet (`.xlsx`); the first row names the fields.
pub fn read_data(path: &std::path::Path) -> Result<(Vec<String>, Vec<Vec<String>>), String> {
    let excel = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("xlsx"));
    if excel {
        let bytes = crate::files::read(path).map_err(|e| e.to_string())?;
        let mut rows = tracedraw_io::xlsx::read_rows(&bytes)?;
        if rows.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        let headers = rows.remove(0);
        return Ok((headers, rows));
    }
    let bytes = crate::files::read(path).map_err(|e| e.to_string())?;
    Ok(crate::export::parse_csv(&crate::export::decode_text(
        &bytes,
    )))
}

/// Field types guessed from a data file: a field whose name says picture
/// or photo, or whose cells name picture files, is a picture; one whose
/// name says QR is a QR code; the rest are text. They can be changed in
/// Configure Columns.
pub fn guess_kinds(headers: &[String], rows: &[Vec<String>]) -> Vec<FieldKind> {
    const PICTURE_WORDS: [&str; 7] = ["photo", "picture", "image", "foto", "imagem", "img", "logo"];
    const PICTURE_ENDS: [&str; 7] = [".png", ".jpg", ".jpeg", ".gif", ".bmp", ".webp", ".tif"];
    headers
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let name = h.to_lowercase();
            let cells: Vec<String> = rows
                .iter()
                .filter_map(|r| r.get(i))
                .map(|c| c.trim().to_lowercase())
                .filter(|c| !c.is_empty())
                .collect();
            let files = !cells.is_empty()
                && cells
                    .iter()
                    .all(|c| PICTURE_ENDS.iter().any(|e| c.ends_with(e)));
            if name.contains("qr") {
                FieldKind::Qr
            } else if files || PICTURE_WORDS.iter().any(|w| name.contains(w)) {
                FieldKind::Image
            } else {
                FieldKind::Text
            }
        })
        .collect()
}

/// The kind of field `i`, text when the state has none for it.
pub fn kind_of(st: &PrintMergeState, i: usize) -> FieldKind {
    st.kinds.get(i).cloned().unwrap_or_default()
}

/// The value of every cell as the merge uses it: counters worked out,
/// short records padded with empty cells.
pub fn values(st: &PrintMergeState) -> Vec<Vec<String>> {
    // The random numbers of each random field, drawn once for the batch;
    // records past what a range without repeats holds stay empty.
    let random: Vec<Option<Vec<String>>> = (0..st.headers.len())
        .map(|c| match kind_of(st, c) {
            FieldKind::Random {
                min,
                max,
                digits,
                prefix,
                unique,
                seed,
            } => {
                let format = NumberFormat::Custom {
                    prefix,
                    suffix: String::new(),
                };
                Some(
                    random_numbers(min, max, st.rows.len(), unique, seed)
                        .into_iter()
                        .map(|n| format.write(n, digits))
                        .collect(),
                )
            }
            _ => None,
        })
        .collect();
    st.rows
        .iter()
        .enumerate()
        .map(|(r, row)| {
            (0..st.headers.len())
                .map(|c| match kind_of(st, c) {
                    FieldKind::Number {
                        start,
                        step,
                        digits,
                        format,
                    } => {
                        let n = start.saturating_add(step.saturating_mul(r as i64));
                        format.write(n, digits)
                    }
                    FieldKind::Random { .. } => random
                        .get(c)
                        .and_then(|v| v.as_ref())
                        .and_then(|v| v.get(r))
                        .cloned()
                        .unwrap_or_default(),
                    _ => row.get(c).cloned().unwrap_or_default(),
                })
                .collect()
        })
        .collect()
}

/// Add a field named `name` (text) to every record.
pub fn add_field(st: &mut PrintMergeState, name: &str) {
    st.headers.push(name.to_string());
    st.kinds.resize(st.headers.len() - 1, FieldKind::Text);
    st.kinds.push(FieldKind::Text);
    for row in st.rows.iter_mut() {
        row.resize(st.headers.len(), String::new());
    }
}

/// Add a number field counting from `start` by `step`, padded to
/// `digits` digits and written in `format` (#930); with `end`, records
/// are added until the counter reaches it (from start to end, both
/// included), as many as that takes, at most [`MAX_RANGE_RECORDS`] in
/// all; records already there are kept (#791).
pub fn add_number_field(
    st: &mut PrintMergeState,
    name: &str,
    start: i64,
    step: i64,
    digits: u32,
    format: NumberFormat,
    end: Option<i64>,
) {
    add_field(st, name);
    if let Some(k) = st.kinds.last_mut() {
        *k = FieldKind::Number {
            start,
            step,
            digits: digits.clamp(1, 12),
            format,
        };
    }
    let Some(end) = end else {
        return;
    };
    if step == 0 || (end - start).signum() != step.signum() && end != start {
        return;
    }
    let count = ((end - start) / step).unsigned_abs() as usize + 1;
    let want = count.min(MAX_RANGE_RECORDS);
    while st.rows.len() < want {
        add_record(st);
    }
}

/// The most records an end value adds.
pub const MAX_RANGE_RECORDS: usize = 100_000;

/// Add a random number field (see [`FieldKind::Random`]) drawn from
/// `seed`; with `records`, records are added until there are that many
/// (at most [`MAX_RANGE_RECORDS`]), so a merge needs no data file;
/// records already there are kept.
#[allow(clippy::too_many_arguments)]
pub fn add_random_field(
    st: &mut PrintMergeState,
    name: &str,
    min: i64,
    max: i64,
    digits: u32,
    prefix: &str,
    unique: bool,
    seed: u64,
    records: usize,
) {
    add_field(st, name);
    if let Some(k) = st.kinds.last_mut() {
        *k = FieldKind::Random {
            min,
            max,
            digits: digits.clamp(1, 12),
            prefix: prefix.to_string(),
            unique,
            seed,
        };
    }
    while st.rows.len() < records.min(MAX_RANGE_RECORDS) {
        add_record(st);
    }
}

/// Remove field `i` and its cells. With the last field the records go
/// too: kept empty, a column added afterwards took their count instead of
/// making its own (#6956).
pub fn remove_field(st: &mut PrintMergeState, i: usize) {
    if i >= st.headers.len() {
        return;
    }
    st.headers.remove(i);
    if i < st.kinds.len() {
        st.kinds.remove(i);
    }
    for row in st.rows.iter_mut() {
        if i < row.len() {
            row.remove(i);
        }
    }
    if st.headers.is_empty() {
        st.rows.clear();
        st.current = 0;
        st.cells = None;
    }
}

/// Add an empty record at the end.
pub fn add_record(st: &mut PrintMergeState) {
    st.rows.push(vec![String::new(); st.headers.len()]);
}

/// What a drag in the data grid selects: a block of cells, whole records
/// (from the record numbers) or whole fields (from the field names).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridDrag {
    Cells,
    Records,
    Fields,
}

/// A block of cells of the data grid: the cell a drag started on and the
/// one it reached, as (record, field), both 0-based (#501).
pub type CellRange = ((usize, usize), (usize, usize));

/// The records and fields a block spans, in order.
pub fn range_bounds(
    sel: CellRange,
) -> (
    std::ops::RangeInclusive<usize>,
    std::ops::RangeInclusive<usize>,
) {
    let ((r0, c0), (r1, c1)) = sel;
    (r0.min(r1)..=r0.max(r1), c0.min(c1)..=c0.max(c1))
}

/// Insert `n` empty records before record `at` (at the end when past it).
pub fn insert_records(st: &mut PrintMergeState, at: usize, n: usize) {
    let at = at.min(st.rows.len());
    let width = st.headers.len();
    for _ in 0..n {
        st.rows.insert(at, vec![String::new(); width]);
    }
}

/// Delete the records `rows` spans (those that exist).
pub fn delete_records(st: &mut PrintMergeState, rows: std::ops::RangeInclusive<usize>) {
    let n = st.rows.len();
    let (a, b) = (*rows.start(), (*rows.end()).min(n.saturating_sub(1)));
    if a < n && a <= b {
        st.rows.drain(a..=b);
    }
    st.current = st.current.min(st.rows.len().saturating_sub(1));
}

/// Empty the cells of a block; counter fields, worked out rather than
/// typed, keep theirs.
pub fn clear_cells(st: &mut PrintMergeState, sel: CellRange) {
    let (rows, cols) = range_bounds(sel);
    for r in rows {
        for c in cols.clone() {
            if kind_of(st, c).is_generated() {
                continue;
            }
            if let Some(cell) = st.rows.get_mut(r).and_then(|row| row.get_mut(c)) {
                cell.clear();
            }
        }
    }
}

/// The records as CSV text, counters written out, with a header line.
pub fn to_csv(st: &PrintMergeState) -> String {
    let mut w = csv::WriterBuilder::new().from_writer(Vec::new());
    let _ = w.write_record(&st.headers);
    for row in values(st) {
        let _ = w.write_record(&row);
    }
    w.into_inner()
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .unwrap_or_default()
}

/// The text of a text object, all its runs together.
fn text_of(s: &Shape) -> Option<String> {
    match &s.kind {
        ShapeKind::Text { spans, .. } => Some(spans.iter().map(|sp| sp.text.as_str()).collect()),
        _ => None,
    }
}

/// The box a field object stands for, in its own coordinates: the frame of
/// paragraph text, or what artistic text covers.
fn local_box(s: &Shape) -> Rect {
    let page = s.bounds();
    if s.transform.determinant().abs() < 1e-12 {
        return page;
    }
    (s.transform.inverse() * page.to_path(0.01)).bounding_box()
}

/// The largest rectangle of aspect `w : h` centred in `r`.
fn fit(r: Rect, w: f64, h: f64) -> Rect {
    let k = (r.width() / w.max(1e-9)).min(r.height() / h.max(1e-9));
    centred(r, w * k, h * k)
}

/// The smallest rectangle of aspect `w : h` centred on `r` that covers it
/// (a picture filling a frame, cut by it).
fn cover(r: Rect, w: f64, h: f64) -> Rect {
    let k = (r.width() / w.max(1e-9)).max(r.height() / h.max(1e-9));
    centred(r, w * k, h * k)
}

fn centred(r: Rect, w: f64, h: f64) -> Rect {
    let c = r.center();
    Rect::new(c.x - w / 2.0, c.y - h / 2.0, c.x + w / 2.0, c.y + h / 2.0)
}

/// What takes the place of a picture or QR field object, or `None` when
/// the value gives nothing (an empty cell, a file that does not load). A
/// picture fits in `area`, or with `fill` covers it (inside a frame that
/// cuts it).
fn replacement(
    kind: &FieldKind,
    value: &str,
    area: Rect,
    dirs: &[std::path::PathBuf],
    fill: bool,
    qr_version: u8,
) -> Option<(ShapeKind, Fill)> {
    if value.trim().is_empty() {
        return None;
    }
    match kind {
        FieldKind::Image => {
            let pic = picture_in(value, dirs)?;
            let (w, h) = (pic.px.0 as f64, pic.px.1 as f64);
            Some((
                ShapeKind::Bitmap {
                    rect: if fill {
                        cover(area, w, h)
                    } else {
                        fit(area, w, h)
                    },
                    width_px: pic.px.0,
                    height_px: pic.px.1,
                    png: pic.png,
                    fx: None,
                },
                Fill::None,
            ))
        }
        FieldKind::Qr => {
            let side = area.width().min(area.height());
            let path = crate::ui::dialogs::qr_path_at(value, side, qr_version).ok()?;
            let r = fit(area, 1.0, 1.0);
            let path = tracedraw_core::geometry::Affine::translate((r.x0, r.y0)) * path;
            Some((
                ShapeKind::Path { path, closed: true },
                Fill::Solid(Color::Cmyk {
                    c: 0.0,
                    m: 0.0,
                    y: 0.0,
                    k: 1.0,
                }),
            ))
        }
        _ => None,
    }
}

/// The longest value of field `i` over the records.
fn longest_value(st: &PrintMergeState, i: usize) -> &str {
    st.rows
        .iter()
        .filter_map(|r| r.get(i))
        .map(|v| v.trim())
        .max_by_key(|v| v.len())
        .unwrap_or("")
}

/// The QR code version every record's code of field `i` takes: the one
/// its longest value needs, so all the codes of a merge share one size
/// and one pattern (#4585). 0 when no value makes a code.
fn qr_floor(st: &PrintMergeState, i: usize) -> u8 {
    crate::qr::modules(longest_value(st, i), tracedraw_core::QrSymbol::Qr)
        .map(|g| crate::qr::qr_version(&g))
        .unwrap_or(0)
}

/// The fill a QR code made from the placeholder `s` takes: the
/// placeholder's own colour (the sample code Insert Field makes, or the
/// `<Field>` text, painted by the user), so every record's code comes out
/// in it (#2796); black when the placeholder has none. Pictures keep
/// `fill`.
fn qr_paint(s: &Shape, kind: &FieldKind, fill: Fill) -> Fill {
    if *kind == FieldKind::Qr && s.fill != Fill::None {
        s.fill.clone()
    } else {
        fill
    }
}

/// The picture or QR field whose placeholder `<Field>` is `text`.
fn whole_field(st: &PrintMergeState, text: &str) -> Option<usize> {
    st.headers
        .iter()
        .enumerate()
        .find(|(i, h)| {
            matches!(kind_of(st, *i), FieldKind::Image | FieldKind::Qr)
                && text.trim() == format!("<{h}>")
        })
        .map(|(i, _)| i)
}

/// The commands that fill one page's field objects with one record:
/// objects anywhere in groups and in clip frames too. `new_id` gives the
/// ids of pictures put inside frames. With `keep_when_missing` a picture
/// frame whose picture does not load keeps what it holds (a merge onto
/// the drawing's own pages, #618); without it the frame is emptied, so a
/// copy never shows the template's stand-in for a record without one.
fn fill_page(
    st: &PrintMergeState,
    page: &tracedraw_core::document::Page,
    row: &[String],
    keep_when_missing: bool,
    new_id: &mut dyn FnMut() -> tracedraw_core::ShapeId,
) -> Vec<Command> {
    let mut cmds = Vec::new();
    for l in &page.layers {
        for s in &l.shapes {
            fill_shape(
                st,
                l.id,
                s,
                row,
                None,
                true,
                keep_when_missing,
                new_id,
                &mut cmds,
            );
        }
    }
    cmds
}

/// [`fill_page`] for one object. `frame` is the box of the clip frame the
/// object is in (in the object's parent space): a picture there fills it.
#[allow(clippy::too_many_arguments)]
fn fill_shape(
    st: &PrintMergeState,
    layer: LayerId,
    s: &Shape,
    row: &[String],
    frame: Option<Rect>,
    top: bool,
    keep: bool,
    new_id: &mut dyn FnMut() -> tracedraw_core::ShapeId,
    cmds: &mut Vec<Command>,
) {
    let value_of = |i: usize| row.get(i).map(String::as_str).unwrap_or("");
    // A barcode whose data names fields: made again with the record's
    // values (#1084).
    if let Some(cmds_here) = merged_barcode(st, s, row, new_id) {
        cmds.extend(cmds_here);
        return;
    }
    // An object named `<Field>` of a picture or QR field: a placeholder
    // the Print Merge docker made, or a shape of the user's made the
    // field's frame (#378, #437), on the page or inside a group (#460).
    if text_of(s).is_none()
        && (top || s.qr.is_some() || !matches!(s.kind, ShapeKind::Group { .. }))
    {
        if let Some(i) = s.name.as_deref().and_then(|n| whole_field(st, n)) {
            if top {
                named_placeholder(st, layer, s, i, value_of(i), keep, new_id, cmds);
            } else if kind_of(st, i) == FieldKind::Image {
                nested_picture_frame(st, s, value_of(i), keep, new_id, cmds);
            } else {
                named_placeholder(st, layer, s, i, value_of(i), keep, new_id, cmds);
            }
            return;
        }
    }
    match &s.kind {
        ShapeKind::Group { children } => {
            for c in children {
                fill_shape(st, layer, c, row, None, false, keep, new_id, cmds);
            }
            return;
        }
        ShapeKind::ClipFrame { frame: f, contents } => {
            let area = f.bounds();
            for c in contents {
                fill_shape(st, layer, c, row, Some(area), false, keep, new_id, cmds);
            }
            return;
        }
        _ => {}
    }
    let Some(text) = text_of(s) else {
        return;
    };
    // A picture or QR field: the object holds only its placeholder.
    if let Some(i) = whole_field(st, &text) {
        // In a clip frame a picture fills the frame, in the object's own
        // space; elsewhere it fits the object's box.
        let (area, fill) = match frame.filter(|_| kind_of(st, i) == FieldKind::Image) {
            Some(r) if s.transform.determinant().abs() > 1e-12 => (
                (s.transform.inverse() * r.to_path(0.01)).bounding_box(),
                true,
            ),
            _ => (local_box(s), false),
        };
        let version = if kind_of(st, i) == FieldKind::Qr {
            qr_floor(st, i)
        } else {
            0
        };
        match replacement(&kind_of(st, i), value_of(i), area, &picture_dirs(st), fill, version) {
            Some((kind, fill)) => {
                cmds.push(Command::SetShapeKind { shape: s.id, kind });
                cmds.push(Command::SetFill {
                    shapes: vec![s.id],
                    fill: qr_paint(s, &kind_of(st, i), fill),
                });
                cmds.push(Command::SetStroke {
                    shapes: vec![s.id],
                    stroke: None,
                });
            }
            None => cmds.push(Command::DeleteShapes { shapes: vec![s.id] }),
        }
        return;
    }
    let ShapeKind::Text {
        spans,
        origin,
        frame: text_frame,
        align,
        para,
        on_path,
    } = &s.kind
    else {
        return;
    };
    let mut changed = false;
    let new_spans: Vec<TextSpan> = spans
        .iter()
        .map(|sp| {
            let mut t = sp.text.clone();
            for (i, (h, v)) in st.headers.iter().zip(row).enumerate() {
                if matches!(kind_of(st, i), FieldKind::Image | FieldKind::Qr) {
                    continue;
                }
                let ph = format!("<{h}>");
                if t.contains(&ph) {
                    t = t.replace(&ph, v);
                    changed = true;
                }
            }
            TextSpan {
                text: t,
                ..sp.clone()
            }
        })
        .collect();
    if changed {
        cmds.push(Command::SetShapeKind {
            shape: s.id,
            kind: ShapeKind::Text {
                spans: new_spans,
                origin: *origin,
                frame: *text_frame,
                align: *align,
                para: para.clone(),
                on_path: on_path.clone(),
            },
        });
    }
}

/// `text` with every field's `<Name>` replaced by the record's value.
fn with_values(st: &PrintMergeState, text: &str, row: &[String]) -> String {
    let mut t = text.to_string();
    for (i, h) in st.headers.iter().enumerate() {
        let ph = format!("<{h}>");
        if t.contains(&ph) {
            t = t.replace(&ph, row.get(i).map(String::as_str).unwrap_or(""));
        }
    }
    t
}

/// The barcode object `s` takes its data from merge fields: its
/// settings (Object > Insert > Barcode keeps them, see
/// [`crate::barcode::DATA_KEY`]) name one of the fields.
fn merge_barcode_spec(st: &PrintMergeState, s: &Shape) -> Option<crate::barcode::BarcodeSpec> {
    let spec = crate::barcode::BarcodeSpec::of_shape(s)?;
    st.headers
        .iter()
        .any(|h| spec.data.contains(&format!("<{h}>")))
        .then_some(spec)
}

/// Give each part of a barcode made again (`made`: background rectangle,
/// bars, digits) the fill and outline of the same part of the barcode it
/// replaces (`old`), so a recoloured barcode keeps its colours.
fn keep_barcode_paint(old: &[Shape], made: &mut [Shape]) {
    let part = |s: &Shape| match s.kind {
        ShapeKind::Rect { .. } => 0,
        ShapeKind::Path { .. } => 1,
        ShapeKind::Text { .. } => 2,
        _ => 3,
    };
    for m in made.iter_mut() {
        if let Some(o) = old.iter().find(|o| part(o) == part(m) && part(m) < 3) {
            m.fill = o.fill.clone();
            m.stroke = o.stroke.clone();
        }
    }
}

/// The commands that make the barcode object `s` again with the record's
/// values in its data, in its place (the new symbol centred where the old
/// one was, in the object's own space, so a moved, scaled or turned
/// barcode keeps that), its settings updated to the data it now holds;
/// a record whose data the symbology cannot hold (an empty cell, letters
/// in an EAN-13) gets no barcode. `None` when `s` is no barcode taking
/// merge fields.
fn merged_barcode(
    st: &PrintMergeState,
    s: &Shape,
    row: &[String],
    new_id: &mut dyn FnMut() -> tracedraw_core::ShapeId,
) -> Option<Vec<Command>> {
    let spec = merge_barcode_spec(st, s)?;
    let merged = crate::barcode::BarcodeSpec {
        data: with_values(st, &spec.data, row),
        ..spec
    };
    // Where the symbol is now, in the object's own space.
    let old = match &s.kind {
        ShapeKind::Group { children } => children
            .iter()
            .map(Shape::bounds)
            .reduce(|a, b| a.union(b))?,
        ShapeKind::Path { path, .. } => path.bounding_box(),
        _ => return None,
    };
    let delete = || Some(vec![Command::DeleteShapes { shapes: vec![s.id] }]);
    if merged.data.trim().is_empty() {
        return delete();
    }
    let Ok(mut shapes) = crate::ui::barcode_wizard::barcode_shapes(
        &merged,
        tracedraw_core::geometry::Point::ZERO,
        new_id,
    ) else {
        return delete();
    };
    let made = shapes.iter().map(Shape::bounds).reduce(|a, b| a.union(b))?;
    let d = old.center() - made.center();
    for c in &mut shapes {
        c.transform_by(tracedraw_core::geometry::Affine::translate(d));
    }
    // The colours the user gave the bars, the background and the digits
    // stay on every record's barcode (#2796).
    if let ShapeKind::Group { children } = &s.kind {
        keep_barcode_paint(children, &mut shapes);
    }
    let kind = match &s.kind {
        ShapeKind::Group { .. } => ShapeKind::Group { children: shapes },
        // The bars alone (no text, no quiet zone): one curve.
        _ => {
            let bars = shapes
                .into_iter()
                .find(|c| matches!(c.kind, ShapeKind::Path { .. }))?;
            ShapeKind::Path {
                path: bars.page_path(),
                closed: true,
            }
        }
    };
    let mut data: Vec<(String, String)> = s
        .data
        .iter()
        .filter(|(k, _)| k != crate::barcode::DATA_KEY)
        .cloned()
        .collect();
    data.push((crate::barcode::DATA_KEY.to_string(), merged.to_data()));
    Some(vec![
        Command::SetShapeKind { shape: s.id, kind },
        Command::SetObjectData { shape: s.id, data },
    ])
}

/// A placeholder object named `<Field>` filled with the record's value:
/// for a picture field the picture goes inside it (a clip frame's old
/// contents, such as the placeholder picture, give way), placed by its
/// Align and scale; for a QR field the object becomes the code, as large
/// as its box allows. For a picture that does not load the frame is
/// emptied, or with `keep` keeps what it holds.
#[allow(clippy::too_many_arguments)]
fn named_placeholder(
    st: &PrintMergeState,
    layer: LayerId,
    s: &Shape,
    i: usize,
    value: &str,
    keep: bool,
    new_id: &mut dyn FnMut() -> tracedraw_core::ShapeId,
    cmds: &mut Vec<Command>,
) {
    match kind_of(st, i) {
        FieldKind::Image => {
            // On the drawing's own pages an empty cell or a picture that
            // does not load keeps the frame's current picture (#618).
            let pic = picture_in(value, &picture_dirs(st));
            if pic.is_none() && keep {
                return;
            }
            if let ShapeKind::ClipFrame { contents, .. } = &s.kind {
                if !contents.is_empty() {
                    cmds.push(Command::ExtractContents { clip: s.id });
                    cmds.push(Command::DeleteShapes {
                        shapes: contents.iter().map(|c| c.id).collect(),
                    });
                }
            }
            let Some(pic) = pic else {
                return;
            };
            let (scale, anchor) = placement_of(s);
            let rect = place(s.bounds(), pic.mm.0, pic.mm.1, scale, anchor);
            let id = new_id();
            let mut shape = Shape::new(
                id,
                ShapeKind::Bitmap {
                    rect,
                    width_px: pic.px.0,
                    height_px: pic.px.1,
                    png: pic.png,
                    fx: None,
                },
            );
            shape.stroke = None;
            shape.fill = Fill::None;
            cmds.push(Command::AddShape { layer, shape });
            cmds.push(Command::PlaceInside {
                contents: vec![id],
                frame: s.id,
            });
        }
        // A QR code object (Object > Insert > QR Code) named `<Field>`:
        // each record's code is made the same way, with the object's
        // background, quiet zone, colours and outline, at the same size,
        // not as a plain black path (#4396).
        FieldKind::Qr if s.qr.is_some() && !value.trim().is_empty() => {
            // Every record's code at the same version, the one the
            // longest record (or the object as drawn) needs (#4585).
            if let Some(kind) = merged_qr_object(s, value, longest_value(st, i), new_id) {
                cmds.extend(kind);
            }
        }
        FieldKind::Qr => match replacement(
            &FieldKind::Qr,
            value,
            local_box(s),
            &[],
            false,
            qr_floor(st, i),
        ) {
            Some((kind, fill)) => {
                cmds.push(Command::SetShapeKind { shape: s.id, kind });
                cmds.push(Command::SetFill {
                    shapes: vec![s.id],
                    fill: qr_paint(s, &FieldKind::Qr, fill),
                });
                cmds.push(Command::SetStroke {
                    shapes: vec![s.id],
                    stroke: None,
                });
            }
            None => cmds.push(Command::DeleteShapes { shapes: vec![s.id] }),
        },
        _ => {}
    }
}

/// The commands that make the QR code object `s` encode `value`: new
/// children at the same top-left corner, the pixel size changed so the
/// code keeps its width, and the object's settings. `None` when the value
/// does not fit in a code.
fn merged_qr_object(
    s: &Shape,
    value: &str,
    longest: &str,
    new_id: &mut dyn FnMut() -> tracedraw_core::ShapeId,
) -> Option<Vec<Command>> {
    let old = s.qr.as_deref()?;
    let mut qr = old.clone();
    if !matches!(qr.kind, tracedraw_core::QrKind::Url | tracedraw_core::QrKind::Text) {
        qr.kind = tracedraw_core::QrKind::Text;
    }
    // A QR code's version grows with its text, and each version has its
    // own pattern: the codes of a merge take the version of the object as
    // drawn or of the longest record, whichever is larger, so every page
    // shows the same code layout (#4585).
    if qr.symbol == tracedraw_core::QrSymbol::Qr {
        let version_of = |text: &str| {
            let mut q = qr.clone();
            q.fields = vec![text.to_string()];
            q.min_version = 0;
            crate::qr::code_modules(&q).ok().map(|g| crate::qr::qr_version(&g))
        };
        let drawn = crate::qr::code_modules(old)
            .ok()
            .map(|g| crate::qr::qr_version(&g))
            .unwrap_or(0);
        let floor = version_of(longest).unwrap_or(0).max(drawn).max(old.min_version);
        qr.min_version = floor;
    }
    qr.fields = vec![value.trim().to_string()];
    // Painted with a colour (the palette on the object), its pixels take
    // it (#2796, a merge field's code, #4628).
    if !matches!(s.fill, Fill::None) {
        qr.dark = s.fill.clone();
    }
    let width = |q: &tracedraw_core::QrCode| {
        crate::qr::code_modules(q)
            .ok()
            .map(|g| crate::qr::size_mm(&g, q).0)
    };
    let (was, now) = (width(old), width(&qr)?);
    if let Some(was) = was.filter(|w| *w > 0.0) {
        qr.pixel_mm *= was / now;
    }
    let anchor = crate::qr::top_left(s).unwrap_or_else(|| {
        let b = local_box(s);
        tracedraw_core::geometry::Point::new(b.x0, b.y1)
    });
    let kids = crate::qr::code_children(&qr, anchor, new_id).ok()?;
    Some(vec![
        Command::SetShapeKind {
            shape: s.id,
            kind: ShapeKind::Group { children: kids },
        },
        Command::SetQrCode {
            shape: s.id,
            qr: Some(Box::new(qr)),
        },
    ])
}

/// [`named_placeholder`] for a picture field's frame inside a group, where
/// objects cannot be moved into it: the object becomes, in place, a clip
/// frame of its own outline holding the picture (a clip frame's contents
/// give way). Its transform stays on the clip frame, so the frame and the
/// picture are laid out in the object's own space.
fn nested_picture_frame(
    st: &PrintMergeState,
    s: &Shape,
    value: &str,
    keep: bool,
    new_id: &mut dyn FnMut() -> tracedraw_core::ShapeId,
    cmds: &mut Vec<Command>,
) {
    let frame = match &s.kind {
        ShapeKind::ClipFrame { frame, .. } => (**frame).clone(),
        _ => {
            let mut f = s.clone();
            f.id = new_id();
            f.name = None;
            f.data.clear();
            f.transform = tracedraw_core::geometry::Affine::IDENTITY;
            f
        }
    };
    let mut contents = Vec::new();
    if let Some(pic) = picture_in(value, &picture_dirs(st)) {
        let (scale, anchor) = placement_of(s);
        let rect = place(frame.bounds(), pic.mm.0, pic.mm.1, scale, anchor);
        let mut shape = Shape::new(
            new_id(),
            ShapeKind::Bitmap {
                rect,
                width_px: pic.px.0,
                height_px: pic.px.1,
                png: pic.png,
                fx: None,
            },
        );
        shape.stroke = None;
        shape.fill = Fill::None;
        contents.push(shape);
    } else if keep || !matches!(s.kind, ShapeKind::ClipFrame { .. }) {
        // No picture: a frame on the drawing's own pages keeps its
        // contents (#618); a plain object stays as it is.
        return;
    }
    cmds.push(Command::SetShapeKind {
        shape: s.id,
        kind: ShapeKind::ClipFrame {
            frame: Box::new(frame),
            contents,
        },
    });
}

/// Duplicate `page` once per record right after it and fill the copies'
/// fields, as one undo step per stage; the new pages, in the records'
/// order.
fn merge_with(
    engine: &mut tracedraw_core::Engine,
    page: tracedraw_core::PageId,
    st: &PrintMergeState,
) -> Result<Vec<tracedraw_core::PageId>, String> {
    check(st)?;
    let rows = values(st);
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    // Fields on several pages (an original and its duplicate, each
    // numbered): every record takes the whole set, in the drawing's page
    // order (#6710).
    let set: Vec<tracedraw_core::document::Page> = engine
        .document()
        .pages
        .iter()
        .filter(|p| {
            p.layers
                .iter()
                .flat_map(|l| l.shapes.iter())
                .any(|s| holds_field(st, s))
        })
        .cloned()
        .collect();
    if set.len() > 1 && set.iter().any(|p| p.id == page) {
        return merge_set(engine, &set, &rows, st);
    }
    let template = engine
        .document()
        .page(page)
        .map_err(|e| e.to_string())?
        .clone();
    let cmds: Vec<Command> = rows.iter().map(|_| Command::duplicate_page(page)).collect();
    engine
        .run_batch("Print Merge", &cmds)
        .map_err(|e| e.to_string())?;
    // The copies follow the template; record k goes on the k-th of them,
    // so the pages read in the records' order.
    let idx = engine
        .document()
        .pages
        .iter()
        .position(|p| p.id == page)
        .unwrap_or(0);
    let new_pages: Vec<tracedraw_core::PageId> = engine
        .document()
        .pages
        .iter()
        .skip(idx + 1)
        .take(rows.len())
        .map(|p| p.id)
        .collect();
    let mut cmds = Vec::new();
    for (k, pid) in new_pages.iter().enumerate() {
        let (Some(row), Ok(p)) = (rows.get(k), engine.document().page(*pid)) else {
            continue;
        };
        let p = p.clone();
        let mut new_id = || engine.new_shape_id();
        cmds.extend(fill_page(st, &p, row, false, &mut new_id));
        cmds.push(Command::RenamePage {
            page: *pid,
            name: format!("{} {}", template.name, k + 1),
        });
    }
    engine
        .run_batch("Print Merge", &cmds)
        .map_err(|e| e.to_string())?;
    Ok(new_pages)
}

/// [`merge_with`] for fields on several pages: each record gets a copy
/// of every page of `set`, the copies after the drawing's pages in the
/// records' order (record 1's pages, then record 2's), each filled with
/// its record; the new pages in that order.
fn merge_set(
    engine: &mut tracedraw_core::Engine,
    set: &[tracedraw_core::document::Page],
    rows: &[Vec<String>],
    st: &PrintMergeState,
) -> Result<Vec<tracedraw_core::PageId>, String> {
    let before: std::collections::HashSet<tracedraw_core::PageId> =
        engine.document().pages.iter().map(|p| p.id).collect();
    let mut copies: Vec<Vec<tracedraw_core::PageId>> = Vec::new();
    for t in set {
        let cmds: Vec<Command> = rows.iter().map(|_| Command::duplicate_page(t.id)).collect();
        engine
            .run_batch("Print Merge", &cmds)
            .map_err(|e| e.to_string())?;
        // The copies of `t` lie right after it.
        let pages = &engine.document().pages;
        let at = pages.iter().position(|p| p.id == t.id).unwrap_or(0);
        copies.push(
            pages
                .iter()
                .skip(at + 1)
                .take(rows.len())
                .map(|p| p.id)
                .filter(|id| !before.contains(id))
                .collect(),
        );
    }
    let mut order = Vec::new();
    for k in 0..rows.len() {
        for c in &copies {
            order.extend(c.get(k).copied());
        }
    }
    let mut cmds: Vec<Command> = order
        .iter()
        .map(|&page| Command::MovePage {
            page,
            to: usize::MAX,
        })
        .collect();
    for (k, row) in rows.iter().enumerate() {
        for (t, c) in set.iter().zip(&copies) {
            let Some(pid) = c.get(k).copied() else {
                continue;
            };
            let Ok(p) = engine.document().page(pid) else {
                continue;
            };
            let p = p.clone();
            let mut new_id = || engine.new_shape_id();
            cmds.extend(fill_page(st, &p, row, false, &mut new_id));
            cmds.push(Command::RenamePage {
                page: pid,
                name: format!("{} {}", t.name, k + 1),
            });
        }
    }
    engine
        .run_batch("Print Merge", &cmds)
        .map_err(|e| e.to_string())?;
    Ok(order)
}

/// Duplicate the current page once per record and fill the copies'
/// fields, as one undo step per stage.
pub fn perform(app: &mut App, st: &PrintMergeState) {
    let page = app.page;
    match merge_with(&mut app.engine, page, st) {
        Ok(pages) if !pages.is_empty() => {
            app.status = trf("status.merge_done", &[("n", &pages.len().to_string())]);
        }
        Ok(_) => {}
        Err(e) => app.status = e,
    }
}

/// What [`merge_onto_pages`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InPlaceMerge {
    /// Pages that had fields to fill; 0 when everything was already filled.
    pub filled: usize,
    /// Records past the drawing's last page, left out.
    pub left_out: usize,
    /// The pages merged hold merge fields at all.
    pub fields: bool,
}

/// Whether `s`, or an object in it, is a merge field: a text holding a
/// field's `<Name>`, or an object named after a picture or QR field.
fn holds_field(st: &PrintMergeState, s: &Shape) -> bool {
    if merge_barcode_spec(st, s).is_some() {
        return true;
    }
    if s.name
        .as_deref()
        .is_some_and(|n| whole_field(st, n).is_some())
    {
        return true;
    }
    if let Some(t) = text_of(s) {
        if st.headers.iter().any(|h| t.contains(&format!("<{h}>"))) {
            return true;
        }
    }
    match &s.kind {
        ShapeKind::Group { children } => children.iter().any(|c| holds_field(st, c)),
        ShapeKind::ClipFrame { contents, .. } => contents.iter().any(|c| holds_field(st, c)),
        _ => false,
    }
}

/// Fill the drawing's own pages instead of copies (the docker's merge
/// with On every page, #618): record k goes on the k-th page from the
/// first, as one undo step; pages past the last record, and records past
/// the last page, are left out. A picture field whose picture does not
/// load keeps what it shows, so a drawing already filled is left as it is.
pub fn merge_onto_pages(
    engine: &mut tracedraw_core::Engine,
    st: &PrintMergeState,
) -> Result<InPlaceMerge, String> {
    check(st)?;
    let rows = values(st);
    // Copies of a field put on every page go where the field is now on
    // its own page, unless they were moved by hand (#956).
    let follow = if rows.is_empty() {
        Vec::new()
    } else {
        follow_originals(engine.document())
    };
    if !follow.is_empty() {
        engine
            .run_batch("Print Merge", &follow)
            .map_err(|e| e.to_string())?;
    }
    let pages: Vec<tracedraw_core::document::Page> = engine
        .document()
        .pages
        .iter()
        .take(rows.len())
        .cloned()
        .collect();
    if pages.is_empty() {
        return Err(crate::i18n::tr("merge.no_records"));
    }
    let mut cmds = Vec::new();
    let mut filled = 0;
    for (p, row) in pages.iter().zip(&rows) {
        let mut new_id = || engine.new_shape_id();
        let page_cmds = fill_page(st, p, row, true, &mut new_id);
        filled += usize::from(!page_cmds.is_empty());
        cmds.extend(page_cmds);
    }
    if !cmds.is_empty() {
        // One undo step with the copies' moves.
        let done = if follow.is_empty() {
            engine.run_batch("Print Merge", &cmds)
        } else {
            engine.amend_batch("Print Merge", &cmds)
        };
        done.map_err(|e| e.to_string())?;
    }
    let fields = pages
        .iter()
        .flat_map(|p| p.layers.iter().flat_map(|l| l.shapes.iter()))
        .any(|s| holds_field(st, s));
    Ok(InPlaceMerge {
        filled,
        left_out: rows.len() - pages.len(),
        fields,
    })
}

/// The merged pages as a drawing of their own (the docker's Create
/// Merged Document): the current page filled once per record, the
/// drawing it came from left as it is.
pub fn merged_document(
    app: &App,
    st: &PrintMergeState,
) -> Result<tracedraw_core::Document, String> {
    let mut engine = tracedraw_core::Engine::new(app.doc().clone());
    let pages = merge_with(&mut engine, app.page, st)?;
    if pages.is_empty() {
        return Err(crate::i18n::tr("merge.no_records"));
    }
    let others: Vec<tracedraw_core::PageId> = engine
        .document()
        .pages
        .iter()
        .map(|p| p.id)
        .filter(|id| !pages.contains(id))
        .collect();
    for page in others {
        engine
            .run(&Command::DeletePage { page })
            .map_err(|e| e.to_string())?;
    }
    Ok(engine.document().clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> PrintMergeState {
        PrintMergeState {
            headers: vec!["Name".into(), "No".into(), "Link".into()],
            rows: vec![
                vec!["Ana".into(), String::new(), "https://a.example".into()],
                vec!["Bob".into()],
            ],
            kinds: vec![
                FieldKind::Text,
                FieldKind::Number {
                    start: 7,
                    step: 3,
                    digits: 3,
                    format: NumberFormat::Digits,
                },
                FieldKind::Qr,
            ],
            ..Default::default()
        }
    }

    /// Random numbers: the same seed gives the same numbers, in range,
    /// padded and after their text; No repeats gives each record its own,
    /// and a range too small for the records stops the merge with a reason
    /// instead of repeating or failing quietly. No data file is needed.
    #[test]
    fn a_random_number_field_draws_in_range_without_repeats() {
        let mut st = PrintMergeState::default();
        add_random_field(&mut st, "Ticket", 1, 500, 4, "T-", true, 42, 100);
        assert_eq!(st.rows.len(), 100, "records made without a data file");
        let col = |st: &PrintMergeState| -> Vec<String> {
            values(st).into_iter().map(|r| r[0].clone()).collect()
        };
        let v = col(&st);
        assert_eq!(v, col(&st), "the same numbers every time");
        let nums: Vec<i64> = v
            .iter()
            .map(|t| {
                let digits = t.strip_prefix("T-").expect("the text before");
                assert_eq!(digits.len(), 4, "{t}");
                digits.parse().expect("a number")
            })
            .collect();
        assert!(nums.iter().all(|n| (1..=500).contains(n)), "{nums:?}");
        let mut unique = nums.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), 100, "no repeats");
        assert!(check(&st).is_ok());
        // Another seed, other numbers; a known seed, known numbers.
        assert_ne!(random_numbers(1, 500, 100, true, 43), nums);
        assert_eq!(random_numbers(1, 6, 6, true, 7).len(), 6, "the whole range");
        let mut all = random_numbers(1, 6, 6, true, 7);
        all.sort_unstable();
        assert_eq!(all, [1, 2, 3, 4, 5, 6]);
        assert_eq!(random_numbers(5, 5, 3, false, 1), [5, 5, 5]);
        // A range given backwards, negative numbers and the widest range.
        assert!(random_numbers(10, -10, 50, false, 3)
            .iter()
            .all(|n| (-10..=10).contains(n)));
        assert_eq!(random_numbers(i64::MIN, i64::MAX, 20, true, 9).len(), 20);
        // Repeats allowed: any count from a small range.
        let mut st2 = PrintMergeState::default();
        add_random_field(&mut st2, "Die", 1, 6, 1, "", false, 5, 30);
        assert!(check(&st2).is_ok());
        assert!(col(&st2)
            .iter()
            .all(|t| ["1", "2", "3", "4", "5", "6"].contains(&t.as_str())));
        // No repeats from too small a range: the reason, and no merge.
        let mut st3 = PrintMergeState::default();
        add_random_field(&mut st3, "Seat", 1, 10, 2, "", true, 5, 12);
        let why = check(&st3).expect_err("too few numbers");
        assert!(
            why.contains("Seat") && why.contains("12") && why.contains("10"),
            "{why}"
        );
        let v3 = col(&st3);
        assert_eq!(v3.iter().filter(|t| !t.is_empty()).count(), 10);
        assert_eq!(v3.len(), 12);
        let doc =
            tracedraw_core::Document::new("t", tracedraw_core::geometry::Size::new(50.0, 50.0));
        let page = doc.pages[0].id;
        let mut engine = tracedraw_core::Engine::new(doc);
        assert_eq!(merge_with(&mut engine, page, &st3), Err(why.clone()));
        assert_eq!(merge_onto_pages(&mut engine, &st3).err(), Some(why));
        assert_eq!(engine.document().pages.len(), 1, "nothing merged");
        // Merged, each page gets its record's number.
        let mut st4 = PrintMergeState::default();
        add_random_field(&mut st4, "N", 100, 999, 3, "", true, 11, 5);
        assert_eq!(merge_with(&mut engine, page, &st4).map(|p| p.len()), Ok(5));
        // Generated cells are not typed in or cleared.
        assert!(kind_of(&st4, 0).is_generated());
        let before = values(&st4);
        clear_cells(&mut st4, ((0, 0), (4, 0)));
        assert_eq!(values(&st4), before);
    }

    /// Add Column with a number from 15 to 25 in three digits, as in the
    /// report: the records are made for the whole range, 015 to 025, and
    /// records already there are kept; no end value adds none, and an end
    /// the counter never reaches adds none either (#791).
    #[test]
    fn a_number_column_with_an_end_value_makes_its_records() {
        let mut st = PrintMergeState::default();
        add_number_field(
            &mut st,
            "Check Number",
            15,
            1,
            3,
            NumberFormat::Digits,
            Some(25),
        );
        assert_eq!(st.rows.len(), 11);
        let v = values(&st);
        assert_eq!(v.first().map(|r| r[0].as_str()), Some("015"));
        assert_eq!(v.last().map(|r| r[0].as_str()), Some("025"));
        // Counting down by two.
        let mut st = PrintMergeState::default();
        add_number_field(&mut st, "Down", 10, -2, 2, NumberFormat::Digits, Some(0));
        let v: Vec<String> = values(&st).into_iter().map(|r| r[0].clone()).collect();
        assert_eq!(v, ["10", "08", "06", "04", "02", "00"]);
        // A second column keeps the records there and adds what it needs.
        add_number_field(&mut st, "More", 1, 1, 1, NumberFormat::Digits, Some(8));
        assert_eq!(st.rows.len(), 8);
        add_number_field(&mut st, "Fewer", 1, 1, 1, NumberFormat::Digits, Some(3));
        assert_eq!(st.rows.len(), 8, "records are never taken away");
        // No end, a fixed value, or an end the counter never reaches.
        let mut st = PrintMergeState::default();
        add_number_field(&mut st, "N", 1, 1, 1, NumberFormat::Digits, None);
        add_number_field(&mut st, "Same", 5, 0, 1, NumberFormat::Digits, Some(9));
        add_number_field(&mut st, "Away", 5, 1, 1, NumberFormat::Digits, Some(1));
        assert!(st.rows.is_empty());
        // A huge range stops at the limit.
        let mut st = PrintMergeState::default();
        add_number_field(
            &mut st,
            "Huge",
            0,
            1,
            1,
            NumberFormat::Digits,
            Some(i64::MAX),
        );
        assert_eq!(st.rows.len(), MAX_RANGE_RECORDS);
    }

    /// Deleting the last column takes the records with it, so the next
    /// column makes its own number of them; while another column holds
    /// the records they stay (#6956).
    #[test]
    fn deleting_the_last_column_forgets_the_record_count() {
        let number = |st: &mut PrintMergeState, name: &str, end: i64| {
            add_number_field(st, name, 1, 1, 1, NumberFormat::Digits, Some(end));
        };
        let mut st = PrintMergeState::default();
        number(&mut st, "Ticket", 100);
        st.current = 99;
        remove_field(&mut st, 0);
        assert!(st.rows.is_empty());
        assert_eq!(st.current, 0);
        number(&mut st, "Ticket", 50);
        assert_eq!(st.rows.len(), 50);
        add_field(&mut st, "Name");
        remove_field(&mut st, 0);
        assert_eq!(st.rows.len(), 50, "the other column keeps them");
    }

    #[test]
    fn counters_and_short_records_are_filled_in() {
        let v = values(&state());
        assert_eq!(v[0], vec!["Ana", "007", "https://a.example"]);
        assert_eq!(v[1], vec!["Bob", "010", ""]);
        let mut st = state();
        st.kinds[1] = FieldKind::Number {
            start: -2,
            step: 1,
            digits: 2,
            format: NumberFormat::Digits,
        };
        assert_eq!(values(&st)[0][1], "-02");
    }

    /// A number field's Format: letters (A to Z, then AA), small letters,
    /// and a custom text before and after the padded number, for tickets
    /// and serial numbers (#930).
    #[test]
    fn number_fields_write_letters_and_custom_text() {
        let column = |format: NumberFormat, start: i64, end: i64| {
            let mut st = PrintMergeState::default();
            add_number_field(&mut st, "No", start, 1, 4, format, Some(end));
            values(&st)
                .into_iter()
                .map(|r| r[0].clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(column(NumberFormat::Upper, 1, 3), ["A", "B", "C"]);
        assert_eq!(column(NumberFormat::Upper, 25, 28), ["Y", "Z", "AA", "AB"]);
        assert_eq!(column(NumberFormat::Lower, 52, 53), ["az", "ba"]);
        assert_eq!(NumberFormat::Upper.write(702, 1), "ZZ");
        assert_eq!(NumberFormat::Upper.write(703, 1), "AAA");
        assert_eq!(NumberFormat::Upper.write(i64::MAX, 1), "CRPXNLSKVLJFHG");
        // No letters for 0 and below: written as numbers.
        assert_eq!(NumberFormat::Lower.write(0, 2), "00");
        assert_eq!(NumberFormat::Upper.write(-3, 1), "-3");
        let ticket = NumberFormat::Custom {
            prefix: "Ticket T-".into(),
            suffix: "/2026".into(),
        };
        assert_eq!(
            column(ticket, 98, 100),
            [
                "Ticket T-0098/2026",
                "Ticket T-0099/2026",
                "Ticket T-0100/2026"
            ]
        );
        // The Format list round-trips its indices.
        for i in 0..NumberFormat::KEYS.len() {
            assert_eq!(NumberFormat::from_index(i).index(), i);
        }
        assert_eq!(NumberFormat::from_index(99), NumberFormat::Digits);
    }

    #[test]
    fn fields_and_records_are_added_and_removed() {
        let mut st = state();
        add_field(&mut st, "City");
        assert_eq!(st.headers.len(), 4);
        assert!(st.rows.iter().all(|r| r.len() == 4));
        add_record(&mut st);
        assert_eq!(st.rows.len(), 3);
        remove_field(&mut st, 1);
        assert_eq!(st.headers, vec!["Name", "Link", "City"]);
        assert_eq!(st.kinds[1], FieldKind::Qr);
        assert!(st.rows.iter().all(|r| r.len() == 3));
    }

    /// Clearing a block of the grid empties its typed cells; a counter
    /// field, worked out, keeps its numbers (#501).
    #[test]
    fn clearing_cells_leaves_counters() {
        let mut st = state();
        for row in st.rows.iter_mut() {
            row.resize(3, String::new());
        }
        st.rows[0][1] = "kept".into();
        clear_cells(&mut st, ((1, 2), (0, 0)));
        assert_eq!(st.rows[0], vec!["", "kept", ""]);
        assert_eq!(values(&st)[1][1], "010");
        assert_eq!(range_bounds(((3, 1), (1, 4))), (1..=3, 1..=4));
    }

    #[test]
    fn csv_round_trips_with_counters_written_out() {
        let text = to_csv(&state());
        let (h, r) = crate::export::parse_csv(&text);
        assert_eq!(h, vec!["Name", "No", "Link"]);
        assert_eq!(r[1], vec!["Bob", "010", ""]);
    }

    #[test]
    fn merge_fills_text_qr_and_counters() {
        let mut app = App::headless();
        let mut add = |text: &str, frame: bool| {
            app.new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new(text, "Arial", 12.0)],
                origin: tracedraw_core::geometry::Point::new(10.0, 10.0),
                frame: frame.then(|| tracedraw_core::geometry::Size::new(30.0, 30.0)),
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            })
            .expect("added");
        };
        add("Hello <Name> no <No>", false);
        add("<Link>", true);
        let pages_before = app.doc().pages.len();
        perform(&mut app, &state());
        let doc = app.doc();
        assert_eq!(doc.pages.len(), pages_before + 2);
        let first = &doc.pages[1];
        let shapes: Vec<&Shape> = first.layers.iter().flat_map(|l| &l.shapes).collect();
        let texts: Vec<String> = shapes.iter().filter_map(|s| text_of(s)).collect();
        assert!(texts.contains(&"Hello Ana no 007".to_string()), "{texts:?}");
        // The QR field became a path inside the 30 mm frame.
        let qr = shapes
            .iter()
            .find(|s| matches!(s.kind, ShapeKind::Path { .. }))
            .expect("qr code");
        let b = qr.bounds();
        assert!(b.width() > 25.0 && b.width() <= 30.0 + 1e-6, "{b:?}");
        // The second record has no link: its field object is gone.
        let second = &doc.pages[2];
        let n: usize = second.layers.iter().map(|l| l.shapes.len()).sum();
        assert_eq!(n, 1);
    }

    /// #6710: fields on two pages (an original and its duplicate): each
    /// record gets both pages, one after the other, with the same number.
    #[test]
    fn fields_on_two_pages_give_each_record_both_pages() {
        use tracedraw_core::geometry::{Point, Size};
        let mut doc = tracedraw_core::Document::new("t", Size::new(50.0, 50.0));
        doc.pages[0].name = "Original".into();
        let mut engine = tracedraw_core::Engine::new(doc);
        engine
            .run(&Command::AddPage {
                name: Some("Copy".into()),
                size: Size::new(50.0, 50.0),
                layer: None,
            })
            .unwrap();
        let pages: Vec<_> = engine.document().pages.iter().map(|p| (p.id, p.layers[0].id)).collect();
        for (k, (_, layer)) in pages.iter().enumerate() {
            let id = engine.new_shape_id();
            let shape = Shape::new(
                id,
                ShapeKind::Text {
                    spans: vec![TextSpan::new(&format!("{k}:<No>"), "Arial", 12.0)],
                    origin: Point::new(10.0, 10.0),
                    frame: None,
                    align: Default::default(),
                    para: Default::default(),
                    on_path: None,
                },
            );
            engine.run(&Command::AddShape { layer: *layer, shape }).unwrap();
        }
        let st = state();
        let new = merge_with(&mut engine, pages[0].0, &st).expect("merged");
        assert_eq!(new.len(), 4);
        let doc = engine.document();
        let read: Vec<(String, String)> = doc.pages[2..]
            .iter()
            .map(|p| {
                let t = p.layers.iter().flat_map(|l| &l.shapes).find_map(|s| text_of(s));
                (p.name.clone(), t.unwrap_or_default())
            })
            .collect();
        assert_eq!(
            read,
            [
                ("Original 1".to_string(), "0:007".to_string()),
                ("Copy 1".to_string(), "1:007".to_string()),
                ("Original 2".to_string(), "0:010".to_string()),
                ("Copy 2".to_string(), "1:010".to_string()),
            ]
        );
        assert_eq!(new, doc.pages[2..].iter().map(|p| p.id).collect::<Vec<_>>());
    }

    /// #4396: a QR code object named `<Link>` keeps its look on every
    /// record: a QR code object with its background and colours, as wide
    /// as before, encoding the record's value.
    #[test]
    fn a_qr_code_object_field_keeps_its_look() {
        let mut app = App::headless();
        let id = app.insert_qr_code().expect("qr object");
        let red = Fill::Solid(Color::Rgb {
            r: 0.8,
            g: 0.1,
            b: 0.1,
        });
        let mut look = app.doc().find_shape(id).and_then(|s| s.qr.as_deref().cloned()).unwrap();
        look.dark = red.clone();
        app.set_qr_code(id, look).expect("recoloured");
        app.run(Command::SetShapeName {
            shape: id,
            name: Some("<Link>".into()),
        });
        let before = app.doc().find_shape(id).cloned().unwrap();
        let pages_before = app.doc().pages.len();
        perform(&mut app, &state());
        let doc = app.doc();
        assert_eq!(doc.pages.len(), pages_before + 2);
        let code = doc.pages[1]
            .layers
            .iter()
            .flat_map(|l| &l.shapes)
            .find(|s| s.qr.is_some())
            .expect("still a QR code object");
        let qr = code.qr.as_deref().unwrap();
        assert_eq!(qr.payload(), "https://a.example");
        assert_eq!(qr.dark, red);
        let w = |s: &Shape| s.bounds().width();
        assert!((w(code) - w(&before)).abs() < 1e-6, "{} vs {}", w(code), w(&before));
        assert!(matches!(&code.kind, ShapeKind::Group { children } if children.len() == 2));
    }

    /// #4585: every record's QR code takes the same version, the one the
    /// longest record needs, so the first page's code has the same pattern
    /// (and the same nodes) as all the others, for a QR code object and
    /// for the sample code Insert Field makes.
    #[test]
    fn every_record_gets_a_qr_code_of_the_same_version() {
        let mut st = state();
        st.rows = vec![
            vec!["Ana".into(), String::new(), "https://example.com/a-long-record-0001".into()],
            vec!["Bob".into(), String::new(), "B2".into()],
            vec!["Cy".into(), String::new(), "C3".into()],
        ];
        // A QR code object named after the field.
        let mut app = App::headless();
        let id = app.insert_qr_code().expect("qr object");
        let mut short = app.doc().find_shape(id).and_then(|s| s.qr.as_deref().cloned()).unwrap();
        short.fields = vec!["x".into()];
        app.set_qr_code(id, short).expect("short sample");
        app.run(Command::SetShapeName {
            shape: id,
            name: Some("<Link>".into()),
        });
        perform(&mut app, &st);
        let sizes: Vec<usize> = app.doc().pages[1..]
            .iter()
            .flat_map(|p| p.layers.iter().flat_map(|l| &l.shapes))
            .filter_map(|s| s.qr.as_deref())
            .map(|q| crate::qr::code_modules(q).expect("a code").cols)
            .collect();
        assert_eq!(sizes.len(), 3, "{sizes:?}");
        assert!(sizes.iter().all(|c| *c == sizes[0]) && sizes[0] > 21, "{sizes:?}");
        // The sample code Insert Field makes: a QR code object (#4628),
        // every record's at the same version.
        let mut app = App::headless();
        app.merge_state = Some(st.clone());
        app.merge_docker.kind = 2;
        app.merge_docker.column = 2;
        app.insert_merge_field();
        perform(&mut app, &st);
        let sizes: Vec<usize> = app.doc().pages[1..]
            .iter()
            .flat_map(|p| p.layers.iter().flat_map(|l| &l.shapes))
            .filter(|s| s.name.as_deref() == Some("<Link>"))
            .filter_map(|s| s.qr.as_deref())
            .map(|q| crate::qr::code_modules(q).expect("a code").cols)
            .collect();
        assert_eq!(sizes.len(), 3, "{sizes:?}");
        assert!(sizes.iter().all(|c| *c == sizes[0]), "{sizes:?}");
        let grids: Vec<usize> = ["B2", "C3", "https://example.com/a-long-record-0001"]
            .iter()
            .map(|v| crate::qr::modules(v, tracedraw_core::QrSymbol::Qr).unwrap().cols)
            .collect();
        assert!(grids[0] < grids[2], "the records alone would differ: {grids:?}");
        let floor = qr_floor(&st, 2);
        let path = |v: &str| crate::ui::dialogs::qr_path_at(v, 20.0, floor).unwrap();
        let (a, b) = (path("B2"), path("https://example.com/a-long-record-0001"));
        assert!((a.bounding_box().width() - b.bounding_box().width()).abs() < 2.0);
    }

    /// #2796: Insert Field shows a sample QR code to paint and to Place
    /// Inside a frame; each record's code takes the sample's colour, in
    /// the frame too, and a barcode's recoloured bars keep their colour.
    #[test]
    fn qr_codes_and_barcodes_keep_their_colour_and_frame() {
        use tracedraw_core::geometry::Rect;
        let red = Fill::Solid(Color::Rgb {
            r: 1.0,
            g: 0.0,
            b: 0.0,
        });
        let blue = Fill::Solid(Color::Rgb {
            r: 0.0,
            g: 0.0,
            b: 1.0,
        });
        let green = Fill::Solid(Color::Rgb {
            r: 0.0,
            g: 0.6,
            b: 0.0,
        });
        let mut app = App::headless();
        app.merge_state = Some(state());
        app.merge_docker.kind = 2;
        app.merge_docker.column = 2;
        app.insert_merge_field();
        let qr = app.selection[0];
        let s = app.doc().find_shape(qr).cloned().expect("sample");
        assert_eq!(s.name.as_deref(), Some("<Link>"));
        // A QR code object whose settings Properties shows (#4628).
        assert!(s.qr.is_some(), "{:?}", s.kind);
        assert_eq!(s.qr.as_deref().map(|q| q.dark.clone()), Some(Fill::Solid(Color::BLACK)));
        app.run(Command::SetFill {
            shapes: vec![qr],
            fill: red.clone(),
        });
        // A second sample, placed inside an ellipse.
        app.insert_merge_field();
        let clipped = app.selection[0];
        app.run(Command::SetFill {
            shapes: vec![clipped],
            fill: blue.clone(),
        });
        let c = app.doc().find_shape(clipped).unwrap().bounds().center();
        let ellipse = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::from_center_size(c, (30.0, 30.0)),
                arc: None,
            })
            .expect("ellipse");
        app.run(Command::PlaceInside {
            contents: vec![clipped],
            frame: ellipse,
        });
        // A barcode of the Name field with green bars.
        let spec = crate::barcode::BarcodeSpec {
            symbology: crate::barcode::Symbology::Code128,
            data: "<Name>".into(),
            ..Default::default()
        };
        crate::ui::barcode_wizard::insert(&mut app, &spec).expect("inserted");
        let bc = app.selection[0];
        let mut kind = app.doc().find_shape(bc).unwrap().kind.clone();
        if let ShapeKind::Group { children } = &mut kind {
            for ch in children.iter_mut() {
                if matches!(ch.kind, ShapeKind::Path { .. }) {
                    ch.fill = green.clone();
                }
            }
        } else {
            panic!("a group: {kind:?}");
        }
        app.run(Command::SetShapeKind { shape: bc, kind });
        let doc = merged_document(&app, &state()).expect("merged");
        let first: Vec<&Shape> = doc.pages[0].layers.iter().flat_map(|l| &l.shapes).collect();
        let code = first
            .iter()
            .find(|s| s.name.as_deref() == Some("<Link>"))
            .expect("the code");
        let dark = |s: &Shape| s.qr.as_deref().map(|q| q.dark.clone());
        assert_eq!(dark(code), Some(red), "the sample's colour");
        let inside = first
            .iter()
            .find_map(|s| match &s.kind {
                ShapeKind::ClipFrame { contents, .. } => contents.first(),
                _ => None,
            })
            .expect("the frame keeps the code");
        assert_eq!(inside.name.as_deref(), Some("<Link>"));
        assert_eq!(dark(inside), Some(blue));
        let (bar_shape, bar_spec) = barcodes(&doc.pages[0]).into_iter().next().expect("barcode");
        assert_eq!(bar_spec.data, "Ana");
        let ShapeKind::Group { children } = &bar_shape.kind else {
            panic!("group");
        };
        let bars = children
            .iter()
            .find(|c| matches!(c.kind, ShapeKind::Path { .. }))
            .expect("bars");
        assert_eq!(bars.fill, green, "the bars keep their colour");
    }

    /// The barcode objects of a page, with the settings they keep.
    fn barcodes(
        page: &tracedraw_core::document::Page,
    ) -> Vec<(Shape, crate::barcode::BarcodeSpec)> {
        page.layers
            .iter()
            .flat_map(|l| &l.shapes)
            .filter_map(|s| Some((s.clone(), crate::barcode::BarcodeSpec::of_shape(s)?)))
            .collect()
    }

    /// The bars of a barcode object, in page space: the curve inside it.
    fn bars_of(s: &Shape) -> tracedraw_core::geometry::BezPath {
        match &s.kind {
            ShapeKind::Group { children } => children
                .iter()
                .find(|c| matches!(c.kind, ShapeKind::Path { .. }))
                .map(|c| s.transform * c.page_path())
                .expect("bars"),
            _ => s.page_path(),
        }
    }

    /// Barcodes in Print Merge (#1084): a barcode whose data names a field
    /// is made again for every record, with fixed digits before a counter
    /// kept and only the counter's digits changing; it stays where it was
    /// placed, and a record the symbology cannot hold gets none.
    #[test]
    fn barcodes_take_their_data_from_merge_fields() {
        use crate::barcode::{BarcodeSpec, Symbology};
        let mut app = App::headless();
        let st = PrintMergeState {
            headers: vec!["Serial".into(), "Code".into()],
            rows: vec![
                vec![String::new(), "AB-1".into()],
                vec![String::new(), "CD-2".into()],
                vec![String::new(), String::new()],
            ],
            kinds: vec![
                FieldKind::Number {
                    start: 15,
                    step: 1,
                    digits: 6,
                    format: NumberFormat::Digits,
                },
                FieldKind::Text,
            ],
            ..Default::default()
        };
        // An EAN-13 of six fixed digits and the six of the counter, and a
        // Code 128 of the Code column with text around it.
        let ean = BarcodeSpec {
            symbology: Symbology::Ean13,
            data: "590123<Serial>".into(),
            ..Default::default()
        };
        crate::ui::barcode_wizard::insert(&mut app, &ean).expect("inserted");
        let ean_id = app.selection[0];
        // Moved after it was placed: the copies stay where it went.
        app.run(Command::TransformShapes {
            shapes: vec![ean_id],
            transform: tracedraw_core::geometry::Affine::translate((-30.0, 40.0)),
        });
        let code = BarcodeSpec {
            symbology: Symbology::Code128,
            data: "ID <Code>".into(),
            human_readable: false,
            ..Default::default()
        };
        crate::ui::barcode_wizard::insert(&mut app, &code).expect("inserted");
        // The template shows the sample where EAN-13 cannot hold `<Serial>`,
        // and keeps the settings with the field.
        let template = barcodes(&app.doc().pages[0]);
        assert_eq!(template.len(), 2);
        assert_eq!(template[0].1.data, "590123<Serial>");
        assert_eq!(template[1].1.data, "ID <Code>");
        let ean_box = template[0].0.bounds();
        let doc = merged_document(&app, &st).expect("merged");
        assert_eq!(doc.pages.len(), 3);
        let mut bars = Vec::new();
        for (k, page) in doc.pages.iter().enumerate() {
            let codes = barcodes(page);
            let data: Vec<&str> = codes.iter().map(|(_, s)| s.data.as_str()).collect();
            match k {
                0 => assert_eq!(data, ["590123000015", "ID AB-1"]),
                1 => assert_eq!(data, ["590123000016", "ID CD-2"]),
                // The empty cell: Code 128 still holds "ID ", the EAN its
                // counter.
                _ => assert_eq!(data, ["590123000017", "ID "]),
            }
            // The EAN-13 text shows the record's digits with the check digit.
            let (ean_shape, _) = &codes[0];
            let ShapeKind::Group { children } = &ean_shape.kind else {
                panic!("a group");
            };
            let text: String = children.iter().filter_map(text_of).collect();
            let digits = format!("590123{:06}", 15 + k);
            let check =
                crate::barcode::ean_check(&digits.bytes().map(|b| b - b'0').collect::<Vec<u8>>());
            assert_eq!(
                text.chars()
                    .filter(|c| !c.is_whitespace())
                    .collect::<String>(),
                format!("{digits}{check}"),
                "page {k}"
            );
            // In the same place as the template, moved with it.
            let b = ean_shape.bounds();
            assert!(
                (b.center() - ean_box.center()).hypot() < 0.5,
                "{b:?} {ean_box:?}"
            );
            bars.push(bars_of(ean_shape));
        }
        assert_ne!(bars[0], bars[1], "each record its own bars");
        // A record whose data EAN-13 cannot hold gets no barcode.
        let mut bad = st.clone();
        bad.kinds[0] = FieldKind::Text;
        bad.rows = vec![vec!["12AB34".into(), "x".into()]];
        let doc = merged_document(&app, &bad).expect("merged");
        let codes = barcodes(&doc.pages[0]);
        assert_eq!(codes.len(), 1);
        assert_eq!(codes[0].1.data, "ID x");
    }

    /// The Print Merge panel's Barcode field opens the Barcode Wizard with
    /// the column as the data; its Finish places the barcode.
    #[test]
    fn the_panel_inserts_a_barcode_field_through_the_wizard() {
        let mut app = App::headless();
        app.merge_state = Some(PrintMergeState {
            headers: vec!["Name".into(), "SKU".into()],
            rows: vec![vec!["a".into(), "X1".into()]],
            kinds: vec![FieldKind::Text, FieldKind::Text],
            ..Default::default()
        });
        app.merge_docker.kind = 3;
        app.merge_docker.column = 1;
        app.insert_merge_field();
        let crate::ui::dialogs::Dialog::Barcode(st) = &app.dialog else {
            panic!("the wizard: {:?}", app.dialog);
        };
        assert_eq!(st.spec.data, "<SKU>");
        assert_eq!(st.spec.symbology, crate::barcode::Symbology::Code128);
        let spec = st.spec.clone();
        crate::ui::barcode_wizard::insert(&mut app, &spec).expect("inserted");
        let s = app
            .doc()
            .find_shape(app.selection[0])
            .expect("barcode")
            .clone();
        assert!(holds_field(app.merge_state.as_ref().expect("data"), &s));
        let doc = merged_document(&app, app.merge_state.as_ref().expect("data")).expect("merged");
        let codes = barcodes(&doc.pages[0]);
        assert_eq!(codes[0].1.data, "X1");
    }

    /// A serial number in a Print Merge barcode (#2158): Same keeps one
    /// number on every record, Continue counts on from record to record
    /// after the fixed digits; the wizard adds the counting field and the
    /// records asked for, and its preview shows the first number.
    #[test]
    fn barcode_serial_numbers_stay_the_same_or_count_on() {
        use crate::ui::barcode_wizard::{finish_wizard, BarcodeState, Serial};
        for (mode, want) in [
            (2, ["ABC-0015", "ABC-0020", "ABC-0025"]),
            (1, ["ABC-0015", "ABC-0015", "ABC-0015"]),
        ] {
            let mut app = App::headless();
            app.merge_state = Some(PrintMergeState {
                headers: vec!["Name".into()],
                rows: vec![vec!["a".into()]],
                kinds: vec![FieldKind::Text],
                ..Default::default()
            });
            let mut st = BarcodeState::for_merge_field("Name", false);
            st.spec.data = "ABC-<Serial>".into();
            st.serial = Serial {
                mode,
                start: 15,
                step: 5,
                digits: 4,
                records: 3,
                field: "Serial".into(),
            };
            assert_eq!(st.shown().data, "ABC-0015");
            let mut close = false;
            finish_wizard(&mut app, &mut st, &mut close);
            assert!(close, "{}", st.error);
            let data = app.merge_state.as_ref().expect("data");
            assert_eq!(data.headers, ["Name", "Serial"]);
            assert_eq!(data.rows.len(), 3);
            let doc = merged_document(&app, data).expect("merged");
            let got: Vec<String> = doc
                .pages
                .iter()
                .map(|p| barcodes(p)[0].1.data.clone())
                .collect();
            assert_eq!(got, want, "mode {mode}");
        }
    }

    /// The wizard's Serial number list puts the field at the end of the
    /// data when a number is chosen, under a name no field has, and takes
    /// it out again with None.
    #[test]
    fn choosing_a_serial_number_names_it_in_the_data() {
        let headers = vec!["Serial".to_string()];
        assert_eq!(
            crate::ui::barcode_wizard::serial_field_name(&headers),
            "Serial 2"
        );
        let s = crate::ui::barcode_wizard::Serial {
            mode: 2,
            start: 9,
            step: 1,
            digits: 2,
            records: 0,
            field: "Serial 2".into(),
        };
        assert_eq!(s.fill("590<Serial 2>", 0), "59009");
        assert_eq!(s.fill("590<Serial 2>", 1), "59010");
    }

    /// Place Inside Frame with a barcode field (#1084): the wizard opens
    /// for the selected shape, Finish puts the barcode inside it, scaled
    /// to fit, and Print Merge makes it again inside the frame for every
    /// record.
    #[test]
    fn a_barcode_field_goes_inside_the_selected_frame() {
        let mut app = App::headless();
        app.merge_state = Some(PrintMergeState {
            headers: vec!["SKU".into()],
            rows: vec![vec!["X1".into()], vec!["Y2".into()]],
            kinds: vec![FieldKind::Text],
            ..Default::default()
        });
        let frame = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(20.0, 20.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![frame]);
        app.merge_docker.kind = 3;
        app.merge_docker.column = 0;
        app.place_merge_field_inside();
        let crate::ui::dialogs::Dialog::Barcode(st) = &app.dialog else {
            panic!("the wizard: {:?}", app.dialog);
        };
        assert_eq!(st.frames, vec![frame]);
        let mut st = st.clone();
        let mut close = false;
        crate::ui::barcode_wizard::finish_wizard(&mut app, &mut st, &mut close);
        assert!(close, "{}", st.error);
        let s = app.doc().find_shape(frame).expect("frame").clone();
        let ShapeKind::ClipFrame { contents, .. } = &s.kind else {
            panic!("not a frame: {:?}", s.kind);
        };
        assert_eq!(contents.len(), 1);
        assert!(crate::barcode::BarcodeSpec::of_shape(&contents[0]).is_some());
        // Inside the frame's box, filling it one way.
        let b = s.transform * contents[0].transform * contents[0].local_path();
        let b = tracedraw_core::geometry::Shape::bounding_box(&b);
        let area = Rect::new(20.0, 20.0, 60.0, 40.0);
        assert!(b.x0 >= area.x0 - 1e-6 && b.x1 <= area.x1 + 1e-6, "{b:?}");
        assert!(b.y0 >= area.y0 - 1e-6 && b.y1 <= area.y1 + 1e-6, "{b:?}");
        assert!(
            (b.width() - 36.0).abs() < 0.01 || (b.height() - 18.0).abs() < 0.01,
            "{b:?}"
        );
        // Merged, each page's frame holds that record's barcode.
        let doc = merged_document(&app, app.merge_state.as_ref().expect("data")).expect("merged");
        let datas: Vec<String> = doc
            .pages
            .iter()
            .map(|p| {
                let f = p
                    .layers
                    .iter()
                    .flat_map(|l| &l.shapes)
                    .find_map(|s| match &s.kind {
                        ShapeKind::ClipFrame { contents, .. } => contents.first().cloned(),
                        _ => None,
                    });
                crate::barcode::BarcodeSpec::of_shape(&f.expect("framed barcode"))
                    .expect("barcode")
                    .data
            })
            .collect();
        assert_eq!(datas, ["X1", "Y2"]);
    }

    /// Bulk cards (#377, #378): fields inside a group are filled, a
    /// picture placeholder inside a clip frame fills the frame, and a
    /// rectangle named `<Logo>` takes the picture inside it.
    #[test]
    fn fields_in_groups_and_frames_are_filled() {
        let dir = std::env::temp_dir().join(format!("td_merge_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A tall picture (20 x 40 px) and a wide one.
        image::RgbaImage::from_pixel(20, 40, image::Rgba([200, 0, 0, 255]))
            .save(dir.join("ana.png"))
            .unwrap();
        image::RgbaImage::from_pixel(60, 20, image::Rgba([0, 0, 200, 255]))
            .save(dir.join("logo.png"))
            .unwrap();
        let mut app = App::headless();
        let text = |app: &mut App, t: &str, x: f64| {
            app.new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new(t, "Arial", 12.0)],
                origin: tracedraw_core::geometry::Point::new(x, 10.0),
                frame: Some(tracedraw_core::geometry::Size::new(20.0, 20.0)),
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            })
            .expect("text")
        };
        let rect = |app: &mut App, x: f64| {
            app.new_shape(ShapeKind::Rect {
                rect: Rect::new(x, 100.0, x + 30.0, 130.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect")
        };
        // The name in a group with a rectangle.
        let name = text(&mut app, "Card of <Name>", 10.0);
        let back = rect(&mut app, 0.0);
        app.select(vec![name, back]);
        app.group_selection();
        // The photo placeholder inside a 30 x 30 frame.
        let frame = rect(&mut app, 50.0);
        let ph = text(&mut app, "<Photo>", 55.0);
        app.place_inside(vec![ph], frame);
        // A rectangle named <Logo>.
        let logo = rect(&mut app, 100.0);
        app.run(Command::SetShapeName {
            shape: logo,
            name: Some("<Logo>".into()),
        });
        let st = PrintMergeState {
            headers: vec!["Name".into(), "Photo".into(), "Logo".into()],
            rows: vec![vec!["Ana".into(), "ana.png".into(), "logo.png".into()]],
            kinds: vec![FieldKind::Text, FieldKind::Image, FieldKind::Image],
            path: Some(dir.join("cards.csv")),
            ..Default::default()
        };
        perform(&mut app, &st);
        let doc = app.doc();
        let page = &doc.pages[1];
        fn walk<'a>(s: &'a Shape, out: &mut Vec<&'a Shape>) {
            out.push(s);
            match &s.kind {
                ShapeKind::Group { children } => children.iter().for_each(|c| walk(c, out)),
                ShapeKind::ClipFrame { frame, contents } => {
                    walk(frame, out);
                    contents.iter().for_each(|c| walk(c, out));
                }
                _ => {}
            }
        }
        let mut all = Vec::new();
        for s in page.layers.iter().flat_map(|l| &l.shapes) {
            walk(s, &mut all);
        }
        let texts: Vec<String> = all.iter().filter_map(|s| text_of(s)).collect();
        assert!(texts.contains(&"Card of Ana".to_string()), "{texts:?}");
        // The photo covers the 30 x 30 frame: 30 wide, 60 tall.
        let frames: Vec<&&Shape> = all
            .iter()
            .filter(|s| matches!(s.kind, ShapeKind::ClipFrame { .. }))
            .collect();
        assert_eq!(frames.len(), 2, "the photo frame and the logo frame");
        let bitmaps: Vec<Rect> = all
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Bitmap { .. } => Some(s.bounds()),
                _ => None,
            })
            .collect();
        assert_eq!(bitmaps.len(), 2, "{bitmaps:?} {texts:?}");
        assert!(
            bitmaps
                .iter()
                .any(|b| (b.width() - 30.0).abs() < 1e-6 && (b.height() - 60.0).abs() < 1e-6),
            "{bitmaps:?}"
        );
        // The logo (3 : 1) covers its 30 x 30 rectangle: 90 x 30.
        assert!(
            bitmaps
                .iter()
                .any(|b| (b.width() - 90.0).abs() < 1e-6 && (b.height() - 30.0).abs() < 1e-6),
            "{bitmaps:?}"
        );
        // The template page keeps its placeholders.
        let mut tpl = Vec::new();
        for s in doc.pages[0].layers.iter().flat_map(|l| &l.shapes) {
            walk(s, &mut tpl);
        }
        let tpl_texts: Vec<String> = tpl.iter().filter_map(|s| text_of(s)).collect();
        assert!(tpl_texts.contains(&"<Photo>".to_string()), "{tpl_texts:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Align and scale: the four sizes, and the anchor placing what does
    /// not fill the area (y grows upward: row 0 is the top).
    #[test]
    fn pictures_are_placed_by_scale_and_anchor() {
        let area = Rect::new(0.0, 0.0, 40.0, 20.0);
        let near = |a: Rect, b: Rect| {
            (a.x0 - b.x0).abs() < 1e-9
                && (a.y0 - b.y0).abs() < 1e-9
                && (a.x1 - b.x1).abs() < 1e-9
                && (a.y1 - b.y1).abs() < 1e-9
        };
        // A 10 x 10 picture.
        let r = place(area, 10.0, 10.0, Scale::Actual, 0);
        assert!(near(r, Rect::new(0.0, 10.0, 10.0, 20.0)), "{r:?}");
        let r = place(area, 10.0, 10.0, Scale::Actual, 8);
        assert!(near(r, Rect::new(30.0, 0.0, 40.0, 10.0)), "{r:?}");
        let r = place(area, 10.0, 10.0, Scale::Fit, 4);
        assert!(near(r, Rect::new(10.0, 0.0, 30.0, 20.0)), "{r:?}");
        let r = place(area, 10.0, 10.0, Scale::Fit, 3);
        assert!(near(r, Rect::new(0.0, 0.0, 20.0, 20.0)), "{r:?}");
        let r = place(area, 10.0, 10.0, Scale::Fill, 4);
        assert!(near(r, Rect::new(0.0, -10.0, 40.0, 30.0)), "{r:?}");
        let r = place(area, 10.0, 10.0, Scale::Stretch, 0);
        assert!(near(r, area));
    }

    /// ID cards from a folder of photos (#460): the cells name the photos
    /// (with or without an extension), the folder is chosen in the docker,
    /// and each card gets its own.
    #[test]
    fn each_record_gets_its_photo_from_the_pictures_folder() {
        let dir = std::env::temp_dir().join(format!("td_merge_photos_{}", std::process::id()));
        let photos = dir.join("photos");
        std::fs::create_dir_all(&photos).unwrap();
        image::RgbImage::from_pixel(10, 20, image::Rgb([200, 0, 0]))
            .save(photos.join("1001.jpg"))
            .unwrap();
        image::RgbaImage::from_pixel(30, 10, image::Rgba([0, 0, 200, 255]))
            .save(photos.join("1002.png"))
            .unwrap();
        let mut app = App::headless();
        let frame = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 40.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("frame");
        app.run(Command::SetShapeName {
            shape: frame,
            name: Some("<Photo>".into()),
        });
        let st = PrintMergeState {
            headers: vec!["Photo".into()],
            rows: vec![vec!["1001".into()], vec!["1002.png".into()]],
            kinds: vec![FieldKind::Image],
            // The data file is somewhere else.
            path: Some(dir.join("data").join("cards.xlsx")),
            pictures: Some(photos.clone()),
            ..Default::default()
        };
        perform(&mut app, &st);
        let doc = app.doc();
        let size_on = |page: usize| -> Option<(u32, u32)> {
            fn find(s: &Shape) -> Option<(u32, u32)> {
                match &s.kind {
                    ShapeKind::Bitmap {
                        width_px,
                        height_px,
                        ..
                    } => Some((*width_px, *height_px)),
                    ShapeKind::ClipFrame { contents, .. } => contents.iter().find_map(find),
                    _ => None,
                }
            }
            doc.pages[page]
                .layers
                .iter()
                .flat_map(|l| &l.shapes)
                .find_map(find)
        };
        assert_eq!(size_on(1), Some((10, 20)), "the first card, its photo");
        assert_eq!(size_on(2), Some((30, 10)), "the second card, its own");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn field_types_are_guessed_from_the_data() {
        let h: Vec<String> = ["Name", "Foto", "Code QR", "Badge"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let rows = vec![vec![
            "Ana".to_string(),
            "a.jpg".into(),
            "x".into(),
            "pics/b.PNG".into(),
        ]];
        assert_eq!(
            guess_kinds(&h, &rows),
            vec![
                FieldKind::Text,
                FieldKind::Image,
                FieldKind::Qr,
                FieldKind::Image
            ]
        );
    }
}
