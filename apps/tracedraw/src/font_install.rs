//! Font Manager > Font > Install for Me and Install for All Users
//! (#4650): the font files are copied into the system's own font folder,
//! the user's or the machine's, and registered there, so every program
//! sees them and they stay through updates of TraceDraw (which only
//! reads them, as it reads any installed font). Installing for all users
//! asks for an administrator's permission when TraceDraw does not have
//! it: Windows' prompt, the macOS password sheet, or polkit on Linux.
//! See docs/behavior/font-manager.md.

use std::path::{Path, PathBuf};

/// Who the fonts are installed for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// The user signed in, without asking for permission.
    User,
    /// Every user of the computer (an administrator's permission).
    AllUsers,
}

/// The systems with a font folder of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Windows,
    MacOs,
    Linux,
}

impl Os {
    /// The system TraceDraw runs on, if it installs fonts.
    pub fn current() -> Option<Os> {
        if cfg!(windows) {
            Some(Os::Windows)
        } else if cfg!(target_os = "macos") {
            Some(Os::MacOs)
        } else if cfg!(all(unix, not(any(target_os = "android", target_arch = "wasm32")))) {
            Some(Os::Linux)
        } else {
            None
        }
    }
}

/// Whether this build can install fonts into the system.
pub fn available() -> bool {
    Os::current().is_some()
}

/// The registry key Windows lists installed fonts in, under the user's
/// hive or the machine's.
#[cfg_attr(not(windows), allow(dead_code))]
pub const WINDOWS_FONTS_KEY: &str = "Software\\Microsoft\\Windows NT\\CurrentVersion\\Fonts";

/// The font folder of `scope` on `os`; `var` reads an environment
/// variable.
pub fn font_dir(scope: Scope, os: Os, var: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    match (os, scope) {
        (Os::Windows, Scope::User) => var("LOCALAPPDATA")
            .map(PathBuf::from)
            .or_else(|| var("USERPROFILE").map(|p| PathBuf::from(p).join("AppData").join("Local")))
            .map(|d| d.join("Microsoft").join("Windows").join("Fonts")),
        (Os::Windows, Scope::AllUsers) => Some(
            var("SYSTEMROOT")
                .or_else(|| var("WINDIR"))
                .map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from)
                .join("Fonts"),
        ),
        (Os::MacOs, Scope::User) => var("HOME").map(|h| PathBuf::from(h).join("Library").join("Fonts")),
        (Os::MacOs, Scope::AllUsers) => Some(PathBuf::from("/Library/Fonts")),
        // In the Flatpak, XDG_DATA_HOME is the app's own folder under
        // ~/.var/app, which no other program reads: fonts installed there
        // stayed TraceDraw's alone (#4937). The host's folder is used.
        (Os::Linux, Scope::User) => var("FLATPAK_ID")
            .filter(|id| !id.is_empty())
            .map_or_else(|| var("XDG_DATA_HOME"), |_| var("HOST_XDG_DATA_HOME"))
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .or_else(|| var("HOME").map(|h| PathBuf::from(h).join(".local").join("share")))
            .map(|d| d.join("fonts")),
        (Os::Linux, Scope::AllUsers) => Some(PathBuf::from("/usr/local/share/fonts")),
    }
}

/// One font file to install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// The file the font is read from.
    pub source: PathBuf,
    /// The name Windows lists it under, such as "Selawik Bold (TrueType)":
    /// its faces' names, joined by " & " for a collection.
    pub name: String,
}

/// What installing `items` into `dir` does: each file is copied under its
/// own name, or "name (2).ttf" and on when another font has that name
/// already; a file already there with the same bytes is not copied again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// (source, destination) of each file to copy.
    pub copies: Vec<(PathBuf, PathBuf)>,
    /// Every destination, copied or there already, with its name.
    pub installed: Vec<(PathBuf, String)>,
}

/// The name Windows lists a font file under: the faces' names (family
/// and style, the style left out when it is Regular) with the kind of
/// font in brackets.
pub fn registry_name(faces: &[(String, String)], path: &Path) -> String {
    let mut names: Vec<String> = Vec::new();
    for (family, style) in faces {
        let style = style.trim();
        let n = if style.is_empty() || style.eq_ignore_ascii_case("regular") {
            family.trim().to_string()
        } else {
            format!("{} {style}", family.trim())
        };
        if !names.contains(&n) {
            names.push(n);
        }
    }
    if names.is_empty() {
        names.push(
            path.file_stem()
                .map_or_else(|| "Font".into(), |s| s.to_string_lossy().to_string()),
        );
    }
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let kind = if ext == "otf" || ext == "otc" {
        "OpenType"
    } else {
        "TrueType"
    };
    format!("{} ({kind})", names.join(" & "))
}

/// Plan the copies of `items` into `dir`; `read` reads a file's bytes.
pub fn plan(
    items: &[Item],
    dir: &Path,
    read: &dyn Fn(&Path) -> std::io::Result<Vec<u8>>,
) -> Result<Plan, String> {
    let mut out = Plan::default();
    for item in items {
        let bytes = read(&item.source).map_err(|e| format!("{}: {e}", item.source.display()))?;
        let name = item
            .source
            .file_name()
            .map_or_else(|| "font.ttf".into(), |n| n.to_string_lossy().to_string());
        let name = crate::files::safe_file_name(&name);
        let p = Path::new(&name);
        let stem = p
            .file_stem()
            .map_or_else(|| name.clone(), |s| s.to_string_lossy().to_string());
        let ext = p.extension().map(|e| e.to_string_lossy().to_string());
        let mut chosen = None;
        for n in 1..1000 {
            let candidate = match (n, &ext) {
                (1, _) => dir.join(&name),
                (n, Some(ext)) => dir.join(format!("{stem} ({n}).{ext}")),
                (n, None) => dir.join(format!("{stem} ({n})")),
            };
            // Two picked files with the same name go to two places.
            if out.copies.iter().any(|(_, d)| d == &candidate) {
                continue;
            }
            match read(&candidate) {
                Ok(old) if old == bytes => {
                    chosen = Some((candidate, false));
                    break;
                }
                Ok(_) => continue,
                Err(_) => {
                    chosen = Some((candidate, true));
                    break;
                }
            }
        }
        let (dest, copy) = chosen.ok_or_else(|| format!("{}: no free name", item.source.display()))?;
        if copy {
            out.copies.push((item.source.clone(), dest.clone()));
        }
        out.installed.push((dest, item.name.clone()));
    }
    Ok(out)
}

/// A string in single quotes for a POSIX shell.
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// A string in single quotes for PowerShell.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// The shell commands that copy the files of `plan` into `dir` (Linux
/// and macOS, run with an administrator's permission), and on Linux
/// refresh the font cache.
pub fn unix_script(plan: &Plan, dir: &Path, os: Os) -> String {
    let mut parts = vec![format!("mkdir -p {}", sh_quote(&dir.to_string_lossy()))];
    for (src, dest) in &plan.copies {
        let dest_s = dest.to_string_lossy();
        parts.push(format!(
            "cp -f {} {}",
            sh_quote(&src.to_string_lossy()),
            sh_quote(&dest_s)
        ));
        parts.push(format!("chmod 644 {}", sh_quote(&dest_s)));
    }
    let mut script = parts.join(" && ");
    if os == Os::Linux {
        script.push_str(&format!(
            " && (fc-cache -f {} >/dev/null 2>&1 || true)",
            sh_quote(&dir.to_string_lossy())
        ));
    }
    script
}

/// The PowerShell script that copies the files of `plan` into the
/// machine's font folder and lists them in the machine's font registry
/// (Windows, run as an administrator).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn windows_script(plan: &Plan) -> String {
    let mut s = String::from("$ErrorActionPreference = 'Stop'\r\n");
    let key = format!("HKLM:\\{WINDOWS_FONTS_KEY}");
    for (src, dest) in &plan.copies {
        s.push_str(&format!(
            "Copy-Item -LiteralPath {} -Destination {} -Force\r\n",
            ps_quote(&src.to_string_lossy()),
            ps_quote(&dest.to_string_lossy())
        ));
    }
    for (dest, name) in &plan.installed {
        let file = dest
            .file_name()
            .map_or_else(String::new, |f| f.to_string_lossy().to_string());
        s.push_str(&format!(
            "New-ItemProperty -LiteralPath {} -Name {} -Value {} -PropertyType String -Force | Out-Null\r\n",
            ps_quote(&key),
            ps_quote(name),
            ps_quote(&file)
        ));
    }
    s
}

/// The program and its arguments that run `script` as an administrator
/// on Linux or macOS.
pub fn unix_elevated(script: &str, os: Os) -> (String, Vec<String>) {
    match os {
        Os::MacOs => {
            let apple = script.replace('\\', "\\\\").replace('"', "\\\"");
            (
                "osascript".into(),
                vec![
                    "-e".into(),
                    format!("do shell script \"{apple}\" with administrator privileges"),
                ],
            )
        }
        _ => ("pkexec".into(), vec!["sh".into(), "-c".into(), script.into()]),
    }
}

/// Install the font files of `items` for `scope`. Returns the files in
/// the font folder; an error says why nothing was installed.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub fn install(items: &[Item], scope: Scope) -> Result<Vec<PathBuf>, String> {
    let os = Os::current().ok_or_else(|| crate::i18n::tr("font_manager.os_install_unavailable"))?;
    let var = |k: &str| std::env::var(k).ok();
    let dir = font_dir(scope, os, &var)
        .ok_or_else(|| crate::i18n::tr("font_manager.os_install_unavailable"))?;
    let plan = plan(items, &dir, &|p| std::fs::read(p))?;
    let direct = copy_directly(&plan, &dir);
    match (direct, scope) {
        (Ok(()), _) => register(&plan, scope, os)?,
        (Err(e), Scope::User) => return Err(e),
        (Err(_), Scope::AllUsers) => elevated(&plan, &dir, os)?,
    }
    if os == Os::Linux {
        let _ = std::process::Command::new("fc-cache")
            .arg("-f")
            .arg(&dir)
            .status();
    }
    let out: Vec<PathBuf> = plan.installed.iter().map(|(p, _)| p.clone()).collect();
    if out.iter().any(|p| !p.exists()) {
        return Err(crate::i18n::tr("font_manager.os_install_denied"));
    }
    #[cfg(windows)]
    windows::announce(&out);
    Ok(out)
}

/// Copy the files without asking for permission: works for the user's
/// folder, and for the machine's when TraceDraw runs as an administrator.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn copy_directly(plan: &Plan, dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (i, (src, dest)) in plan.copies.iter().enumerate() {
        if let Err(e) = std::fs::copy(src, dest) {
            // Nothing half done is left behind.
            for (_, d) in &plan.copies[..i] {
                let _ = std::fs::remove_file(d);
            }
            return Err(format!("{}: {e}", dest.display()));
        }
    }
    Ok(())
}

/// List the copied files where the system looks for installed fonts
/// (the Windows registry: a font file not listed there is not installed).
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn register(plan: &Plan, scope: Scope, os: Os) -> Result<(), String> {
    #[cfg(windows)]
    if os == Os::Windows {
        return windows::register(plan, scope);
    }
    let _ = (plan, scope, os);
    Ok(())
}

/// Copy and register with an administrator's permission.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn elevated(plan: &Plan, dir: &Path, os: Os) -> Result<(), String> {
    let denied = || crate::i18n::tr("font_manager.os_install_denied");
    match os {
        Os::Windows => {
            #[cfg(windows)]
            return windows::elevated(plan);
            #[cfg(not(windows))]
            return Err(denied());
        }
        Os::MacOs | Os::Linux => {
            let (prog, args) = unix_elevated(&unix_script(plan, dir, os), os);
            let status = std::process::Command::new(prog)
                .args(args)
                .status()
                .map_err(|e| e.to_string())?;
            if status.success() {
                Ok(())
            } else {
                Err(denied())
            }
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::{Plan, Scope, WINDOWS_FONTS_KEY};
    use std::path::PathBuf;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// List the files in the user's or the machine's font registry: the
    /// user's by their full path, the machine's by their file name. Once
    /// for each install, so `reg.exe` is no burden here.
    pub fn register(plan: &Plan, scope: Scope) -> Result<(), String> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let hive = match scope {
            Scope::User => "HKCU",
            Scope::AllUsers => "HKLM",
        };
        let key = format!("{hive}\\{WINDOWS_FONTS_KEY}");
        for (dest, name) in &plan.installed {
            let value = match scope {
                Scope::User => dest.to_string_lossy().to_string(),
                Scope::AllUsers => dest
                    .file_name()
                    .map_or_else(String::new, |f| f.to_string_lossy().to_string()),
            };
            let ok = std::process::Command::new("reg")
                .args(["add", &key, "/v", name, "/t", "REG_SZ", "/d", &value, "/f"])
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .map_err(|e| e.to_string())?
                .success();
            if !ok {
                return Err(format!("{name}: registry"));
            }
        }
        Ok(())
    }

    /// Run the copy and registry script as an administrator, waiting for
    /// it: Windows asks for the permission.
    pub fn elevated(plan: &Plan) -> Result<(), String> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let script = std::env::temp_dir().join(format!("tracedraw-fonts-{}.ps1", std::process::id()));
        // A byte order mark, so names outside ASCII read right.
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(super::windows_script(plan).as_bytes());
        std::fs::write(&script, bytes).map_err(|e| e.to_string())?;
        let inner = format!(
            "Start-Process -FilePath powershell -Verb RunAs -Wait -WindowStyle Hidden -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-File',{}",
            super::ps_quote(&format!("\"{}\"", script.display()))
        );
        let status = std::process::Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &inner])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
        let _ = std::fs::remove_file(&script);
        match status {
            Ok(s) if s.success() => Ok(()),
            _ => Err(crate::i18n::tr("font_manager.os_install_denied")),
        }
    }

    /// Tell the running programs about the new fonts.
    pub fn announce(paths: &[PathBuf]) {
        use windows_sys::Win32::Graphics::Gdi::AddFontResourceW;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            PostMessageW, HWND_BROADCAST, WM_FONTCHANGE,
        };
        for p in paths {
            let w = wide(&p.to_string_lossy());
            // SAFETY: `w` is NUL-terminated.
            unsafe { AddFontResourceW(w.as_ptr()) };
        }
        // SAFETY: a broadcast with no data.
        unsafe { PostMessageW(HWND_BROADCAST, WM_FONTCHANGE, 0, 0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
    }

    /// Each system's font folders, the user's and the machine's (#4650).
    #[test]
    fn the_font_folders_are_the_system_s_own() {
        let win = env(&[("LOCALAPPDATA", "C:\\Users\\me\\AppData\\Local"), ("SYSTEMROOT", "C:\\Win")]);
        assert_eq!(
            font_dir(Scope::User, Os::Windows, &win),
            Some(PathBuf::from("C:\\Users\\me\\AppData\\Local").join("Microsoft").join("Windows").join("Fonts"))
        );
        assert_eq!(
            font_dir(Scope::AllUsers, Os::Windows, &win),
            Some(PathBuf::from("C:\\Win").join("Fonts"))
        );
        let home = env(&[("HOME", "/home/me")]);
        assert_eq!(
            font_dir(Scope::User, Os::Linux, &home),
            Some(PathBuf::from("/home/me/.local/share/fonts"))
        );
        let xdg = env(&[("HOME", "/home/me"), ("XDG_DATA_HOME", "/data")]);
        assert_eq!(font_dir(Scope::User, Os::Linux, &xdg), Some(PathBuf::from("/data/fonts")));
        // #4937: in the Flatpak, the host's font folder, not the app's.
        let flatpak = env(&[
            ("HOME", "/home/me"),
            ("XDG_DATA_HOME", "/home/me/.var/app/org.tracedraw.TraceDraw/data"),
            ("FLATPAK_ID", "org.tracedraw.TraceDraw"),
        ]);
        assert_eq!(
            font_dir(Scope::User, Os::Linux, &flatpak),
            Some(PathBuf::from("/home/me/.local/share/fonts"))
        );
        assert_eq!(
            font_dir(Scope::AllUsers, Os::Linux, &home),
            Some(PathBuf::from("/usr/local/share/fonts"))
        );
        assert_eq!(
            font_dir(Scope::User, Os::MacOs, &home),
            Some(PathBuf::from("/home/me/Library/Fonts"))
        );
        assert_eq!(
            font_dir(Scope::AllUsers, Os::MacOs, &home),
            Some(PathBuf::from("/Library/Fonts"))
        );
        assert_eq!(font_dir(Scope::User, Os::Linux, &env(&[])), None);
    }

    /// The names Windows lists fonts under.
    #[test]
    fn registry_names_follow_the_faces() {
        let one = vec![("Selawik".to_string(), "Regular".to_string())];
        assert_eq!(registry_name(&one, Path::new("a/Selawik.ttf")), "Selawik (TrueType)");
        let bold = vec![("Selawik".to_string(), "Bold".to_string())];
        assert_eq!(registry_name(&bold, Path::new("b.otf")), "Selawik Bold (OpenType)");
        let ttc = vec![
            ("Song".to_string(), "Regular".to_string()),
            ("Song UI".to_string(), "Regular".to_string()),
        ];
        assert_eq!(registry_name(&ttc, Path::new("s.ttc")), "Song & Song UI (TrueType)");
        assert_eq!(registry_name(&[], Path::new("x/Plain.ttf")), "Plain (TrueType)");
    }

    /// A file already installed with the same bytes is not copied again;
    /// another font of the same name gets a name of its own, and so does
    /// a second picked file of that name.
    #[test]
    fn the_plan_copies_each_font_under_a_free_name() {
        let dir = std::env::temp_dir().join(format!("td_os_fonts_{}", std::process::id()));
        let src = dir.join("src");
        let fonts = dir.join("fonts");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&src).expect("src");
        std::fs::create_dir_all(&fonts).expect("fonts");
        std::fs::write(src.join("A.ttf"), b"aaa").expect("a");
        std::fs::write(src.join("B.ttf"), b"bbb").expect("b");
        std::fs::create_dir_all(src.join("other")).expect("other");
        std::fs::write(src.join("other").join("B.ttf"), b"ccc").expect("b2");
        std::fs::write(fonts.join("A.ttf"), b"aaa").expect("same");
        std::fs::write(fonts.join("B.ttf"), b"zzz").expect("taken");
        let items = vec![
            Item { source: src.join("A.ttf"), name: "A (TrueType)".into() },
            Item { source: src.join("B.ttf"), name: "B (TrueType)".into() },
            Item { source: src.join("other").join("B.ttf"), name: "B2 (TrueType)".into() },
        ];
        let p = plan(&items, &fonts, &|p| std::fs::read(p)).expect("plan");
        assert_eq!(
            p.copies,
            vec![
                (src.join("B.ttf"), fonts.join("B (2).ttf")),
                (src.join("other").join("B.ttf"), fonts.join("B (3).ttf")),
            ]
        );
        assert_eq!(p.installed[0], (fonts.join("A.ttf"), "A (TrueType)".to_string()));
        assert_eq!(p.installed.len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The commands run with an administrator's permission quote every
    /// path, list the fonts in the machine's registry on Windows and
    /// refresh the font cache on Linux.
    #[test]
    fn the_elevated_commands_quote_the_paths() {
        let p = Plan {
            copies: vec![(PathBuf::from("/tmp/it's.ttf"), PathBuf::from("/usr/local/share/fonts/it's.ttf"))],
            installed: vec![(PathBuf::from("/usr/local/share/fonts/it's.ttf"), "It's (TrueType)".into())],
        };
        let dir = Path::new("/usr/local/share/fonts");
        let sh = unix_script(&p, dir, Os::Linux);
        assert!(sh.starts_with("mkdir -p '/usr/local/share/fonts' && cp -f '/tmp/it'\\''s.ttf'"), "{sh}");
        assert!(sh.contains("fc-cache -f"));
        assert!(!unix_script(&p, dir, Os::MacOs).contains("fc-cache"));
        let (prog, args) = unix_elevated(&sh, Os::Linux);
        assert_eq!((prog.as_str(), args[0].as_str(), args[1].as_str()), ("pkexec", "sh", "-c"));
        let (prog, args) = unix_elevated("echo \"x\"", Os::MacOs);
        assert_eq!(prog, "osascript");
        assert_eq!(args[1], "do shell script \"echo \\\"x\\\"\" with administrator privileges");
        let ps = windows_script(&p);
        assert!(ps.contains("Copy-Item -LiteralPath '/tmp/it''s.ttf'"), "{ps}");
        assert!(ps.contains("-Name 'It''s (TrueType)' -Value 'it''s.ttf'"), "{ps}");
        assert!(ps.contains("HKLM:\\Software\\Microsoft\\Windows NT\\CurrentVersion\\Fonts"));
    }
}
