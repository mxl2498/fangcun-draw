//! TraceDraw: the program run from inside a macOS app bundle leaves the
//! Dock its bundle's own icon (#5985, see vendor/README.md).

/// Whether the program `exe` runs from inside a macOS app bundle
/// (`….app/Contents/MacOS/`), whose own icon the Dock shows.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn runs_from_app_bundle(exe: Option<&std::path::Path>) -> bool {
    exe.and_then(|e| e.parent()).is_some_and(|dir| {
        dir.ends_with("Contents/MacOS")
            && dir
                .parent()
                .and_then(|c| c.parent())
                .and_then(|app| app.extension())
                .is_some_and(|x| x.eq_ignore_ascii_case("app"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn only_a_program_inside_an_app_bundle_counts_as_bundled() {
        let bundled = |p: &str| runs_from_app_bundle(Some(Path::new(p)));
        assert!(bundled("/Applications/TraceDraw.app/Contents/MacOS/tracedraw"));
        assert!(bundled("/Users/a/Downloads/TraceDraw.APP/Contents/MacOS/tracedraw"));
        assert!(!bundled("/Users/a/tracedraw/target/release/tracedraw"));
        assert!(!bundled("/opt/Contents/MacOS/tracedraw"));
        assert!(!bundled("/Applications/TraceDraw.app/Contents/Resources/tracedraw"));
        assert!(!runs_from_app_bundle(None));
    }
}
