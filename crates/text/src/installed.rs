//! The fonts Windows has installed are the ones its font registry lists.
//! Its font folders can still hold the file of a font uninstalled while
//! it was in use (deleted at the next start), which a scan of the
//! folders would find and offer as installed (#504).

use std::collections::HashSet;
use std::path::Path;

/// The key a font file is known by: its file name in lower case.
pub(crate) fn file_key(path: &Path) -> Option<String> {
    Some(path.file_name()?.to_string_lossy().to_lowercase())
}

/// Fewer registered files than this is not a real list (a registry read
/// that failed part way); nothing is dropped then.
const MIN_REGISTERED: usize = 20;

/// The faces of `db` read from files `registered` does not list.
pub(crate) fn unregistered_faces(
    db: &fontdb::Database,
    registered: &HashSet<String>,
) -> Vec<fontdb::ID> {
    if registered.len() < MIN_REGISTERED {
        return Vec::new();
    }
    db.faces()
        .filter(|f| {
            let path = match &f.source {
                fontdb::Source::File(p) | fontdb::Source::SharedFile(p, _) => p,
                _ => return false,
            };
            file_key(path).is_some_and(|k| !registered.contains(&k))
        })
        .map(|f| f.id)
        .collect()
}

/// The file name (lower case) of a value of the font registry: a bare
/// file name, or a whole path with either kind of slash.
pub(crate) fn value_key(value: &str) -> Option<String> {
    let name = value.trim().rsplit(['\\', '/']).next()?;
    (!name.is_empty()).then(|| name.to_lowercase())
}

/// Whether a value of the font registry names a whole path (a drive or a
/// network share) rather than a file in a font folder: a font installed
/// as a shortcut, whose file stays where it was (#6004).
pub(crate) fn names_a_path(value: &str) -> bool {
    let v = value.trim().as_bytes();
    (v.len() > 2 && v[0].is_ascii_alphabetic() && v[1] == b':' && (v[2] == b'\\' || v[2] == b'/'))
        || value.trim().starts_with("\\\\")
}

/// The registry's values that name a font file elsewhere than the font
/// folders, whose file name no face of `db` was read from: the fonts
/// installed as shortcuts, which a scan of the font folders never finds
/// (#6004). In the registry's order, each once.
pub(crate) fn shortcut_files(db: &fontdb::Database, values: &[String]) -> Vec<String> {
    let loaded: HashSet<String> = db
        .faces()
        .filter_map(|f| match &f.source {
            fontdb::Source::File(p) | fontdb::Source::SharedFile(p, _) => file_key(p),
            _ => None,
        })
        .collect();
    let mut seen = HashSet::new();
    values
        .iter()
        .filter(|v| names_a_path(v))
        .filter(|v| value_key(v).is_some_and(|k| !loaded.contains(&k) && seen.insert(k)))
        .map(|v| v.trim().to_string())
        .collect()
}

/// Add the fonts Windows lists as installed from files outside its font
/// folders (installed as shortcuts, #6004), then leave out the system
/// fonts it no longer lists as installed.
#[cfg(windows)]
pub(crate) fn match_registry(db: &mut fontdb::Database) {
    let Some(values) = registered_values() else {
        return;
    };
    let mut added = 0;
    for file in shortcut_files(db, &values) {
        let before = db.len();
        if db.load_font_file(&file).is_ok() {
            added += db.len() - before;
        }
    }
    if added > 0 {
        log::info!("{added} font faces added from fonts installed as shortcuts");
    }
    let registered: HashSet<String> = values.iter().filter_map(|v| value_key(v)).collect();
    let gone = unregistered_faces(db, &registered);
    if !gone.is_empty() {
        log::info!("{} font faces left out: not installed", gone.len());
    }
    for id in gone {
        db.remove_face(id);
    }
}

/// The values of the font registry (a file name, or a whole path for a
/// font installed as a shortcut), for the machine and for the user, with
/// environment variables such as %SystemRoot% filled in; `None` when
/// neither list reads.
#[cfg(windows)]
fn registered_values() -> Option<Vec<String>> {
    use windows_sys::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegEnumValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
        KEY_READ, REG_EXPAND_SZ, REG_SZ,
    };
    let key: Vec<u16> = "Software\\Microsoft\\Windows NT\\CurrentVersion\\Fonts"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let mut files = Vec::new();
    let mut read = false;
    let mut name = vec![0u16; 16384];
    let mut data = vec![0u8; 8192];
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        let mut h: HKEY = std::ptr::null_mut();
        // SAFETY: `key` is a NUL-terminated wide string and `h` a valid
        // place for the handle.
        if unsafe { RegOpenKeyExW(root, key.as_ptr(), 0, KEY_READ, &mut h) } != ERROR_SUCCESS {
            continue;
        }
        read = true;
        for index in 0.. {
            let mut name_len = name.len() as u32;
            let mut data_len = data.len() as u32;
            let mut kind = 0u32;
            // SAFETY: the buffers are as long as the lengths passed say.
            let r = unsafe {
                RegEnumValueW(
                    h,
                    index,
                    name.as_mut_ptr(),
                    &mut name_len,
                    std::ptr::null(),
                    &mut kind,
                    data.as_mut_ptr(),
                    &mut data_len,
                )
            };
            if r == ERROR_NO_MORE_ITEMS {
                break;
            }
            if r != ERROR_SUCCESS || (kind != REG_SZ && kind != REG_EXPAND_SZ) {
                continue;
            }
            let wide: Vec<u16> = data[..data_len as usize]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|&c| c != 0)
                .collect();
            let value = String::from_utf16_lossy(&wide);
            let value = if kind == REG_EXPAND_SZ { expand_vars(&value) } else { value };
            if !value.trim().is_empty() {
                files.push(value);
            }
        }
        // SAFETY: `h` was opened above.
        unsafe { RegCloseKey(h) };
    }
    read.then_some(files)
}

/// `value` with its %NAME% parts replaced by the environment's values
/// (left as they are when unset).
#[cfg_attr(not(windows), allow(dead_code))]
fn expand_vars_with(value: &str, var: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(start) = rest.find('%') {
        let Some(len) = rest[start + 1..].find('%') else {
            break;
        };
        let name = &rest[start + 1..start + 1 + len];
        out.push_str(&rest[..start]);
        match var(name) {
            Some(v) if !name.is_empty() => out.push_str(&v),
            _ => out.push_str(&rest[start..start + len + 2]),
        }
        rest = &rest[start + len + 2..];
    }
    out.push_str(rest);
    out
}

#[cfg(windows)]
fn expand_vars(value: &str) -> String {
    expand_vars_with(value, &|n| std::env::var(n).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A face whose file the registry does not list is left out; one it
    /// lists (by file name, any case, whatever folder) stays; a short
    /// list drops nothing (#504).
    #[test]
    fn faces_of_files_not_registered_are_left_out() {
        let font: &[u8] =
            include_bytes!("../../../apps/tracedraw/assets/fonts/Selawik-Regular.ttf");
        let dir = std::env::temp_dir().join(format!("td_installed_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let kept = dir.join("Kept.ttf");
        let gone = dir.join("gone.ttf");
        std::fs::write(&kept, font).expect("write");
        std::fs::write(&gone, font).expect("write");
        let mut db = fontdb::Database::new();
        db.load_font_file(&kept).expect("kept");
        db.load_font_file(&gone).expect("gone");
        let mut registered: HashSet<String> =
            (0..MIN_REGISTERED).map(|i| format!("f{i}.ttf")).collect();
        registered.insert("kept.ttf".into());
        let out = unregistered_faces(&db, &registered);
        let paths: Vec<_> = out
            .iter()
            .filter_map(|id| db.face(*id))
            .filter_map(|f| match &f.source {
                fontdb::Source::File(p) | fontdb::Source::SharedFile(p, _) => Some(p.clone()),
                _ => None,
            })
            .collect();
        assert!(!paths.is_empty());
        assert!(paths.iter().all(|p| p == &gone), "{paths:?}");
        let short: HashSet<String> = ["kept.ttf".to_string()].into();
        assert!(unregistered_faces(&db, &short).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #6004: a value naming a whole path is a font installed as a
    /// shortcut; its file is added unless a face was read from a file of
    /// that name already; bare names and repeats are not.
    #[test]
    fn fonts_installed_as_shortcuts_are_found_by_their_paths() {
        assert!(names_a_path("D:\\Fonts\\Brand Sans.otf"));
        assert!(names_a_path("c:/fonts/a.ttf"));
        assert!(names_a_path("\\\\server\\share\\a.ttf"));
        assert!(!names_a_path("arial.ttf"));
        assert!(!names_a_path("Fonts\\arial.ttf"));
        assert_eq!(value_key("D:\\Fonts\\Brand Sans.OTF").as_deref(), Some("brand sans.otf"));
        assert_eq!(value_key("arial.ttf").as_deref(), Some("arial.ttf"));
        let font: &[u8] =
            include_bytes!("../../../apps/tracedraw/assets/fonts/Selawik-Regular.ttf");
        let dir = std::env::temp_dir().join(format!("td_shortcut_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let loaded = dir.join("Loaded.ttf");
        std::fs::write(&loaded, font).expect("write");
        let mut db = fontdb::Database::new();
        db.load_font_file(&loaded).expect("loaded");
        let values: Vec<String> = [
            "arial.ttf",
            "D:\\Brand\\Brand Sans.otf",
            "E:\\Other\\loaded.ttf",
            "d:\\brand\\brand sans.otf",
            "%SystemRoot%\\Fonts\\x.ttf",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(shortcut_files(&db, &values), vec!["D:\\Brand\\Brand Sans.otf".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn environment_names_in_registry_values_are_filled_in() {
        let var = |n: &str| (n == "SystemRoot").then(|| "C:\\Windows".to_string());
        assert_eq!(expand_vars_with("%SystemRoot%\\Fonts\\a.ttf", &var), "C:\\Windows\\Fonts\\a.ttf");
        assert_eq!(expand_vars_with("%Nope%\\a.ttf", &var), "%Nope%\\a.ttf");
        assert_eq!(expand_vars_with("50%.ttf", &var), "50%.ttf");
    }
}
