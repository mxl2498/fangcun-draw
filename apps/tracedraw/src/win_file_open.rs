//! The Open dialog of Windows, run on a thread of its own, handing the
//! chosen files over the moment they are chosen (#5959).
//!
//! The file dialog crate gives its answer only once the dialog has been
//! taken down and COM closed on its thread. Taking it down releases the
//! thumbnails, previews and other add-ins the dialog loaded for the
//! folder (other programs' too), and one waiting on a slow network drive
//! kept TraceDraw from the files for minutes: the window looked hung and
//! nothing opened. Here the paths go to the window first and the
//! dialog is taken down after, on its own thread, while the drawing is
//! already opening.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName,
    FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, SIGDN_FILESYSPATH,
};

/// What the Open dialog shows.
pub struct OpenRequest {
    /// The main window, which owns the dialog (#5539).
    pub owner: Option<isize>,
    pub title: Option<String>,
    /// Each filter's name and extensions, in order.
    pub filters: Vec<(String, Vec<String>)>,
    pub file_name: Option<String>,
    pub directory: Option<PathBuf>,
    /// Several files may be chosen.
    pub many: bool,
}

/// Show the Open dialog for `request` on a thread of its own. The files
/// chosen (none when it is cancelled or cannot be shown) come through the
/// receiver as soon as the dialog is answered, before the dialog is taken
/// down.
pub fn pick(request: OpenRequest) -> Receiver<Vec<PathBuf>> {
    let (tx, rx) = channel();
    let spawned = std::thread::Builder::new()
        .name("open-dialog".into())
        .spawn(move || {
            let tx2 = tx.clone();
            let delivered = std::cell::Cell::new(false);
            let give = |paths: Vec<PathBuf>| {
                if !delivered.replace(true) {
                    let _ = tx2.send(paths);
                }
            };
            unsafe {
                let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
                if com.is_ok() {
                    show(&request, &give);
                    // The dialog is released inside `show`; COM closes
                    // only now, after the window has its files.
                    CoUninitialize();
                }
            }
            give(Vec::new());
            drop(tx);
        });
    if spawned.is_err() {
        let (tx, rx) = channel();
        let _ = tx.send(Vec::new());
        return rx;
    }
    rx
}

/// The extensions of a filter as the dialog takes them: `*.cdr;*.cdt`.
pub fn filter_spec(exts: &[String]) -> String {
    if exts.is_empty() {
        return "*.*".into();
    }
    exts.iter()
        .map(|e| format!("*.{}", e.trim_start_matches('.')))
        .collect::<Vec<_>>()
        .join(";")
}

/// Show the dialog and hand over what was chosen with `give`.
///
/// # Safety
/// On a thread with COM open as a single-threaded apartment.
unsafe fn show(request: &OpenRequest, give: &dyn Fn(Vec<PathBuf>)) {
    let dialog: IFileOpenDialog =
        match unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) } {
            Ok(d) => d,
            Err(e) => {
                log::warn!("open dialog: {e}");
                return;
            }
        };
    // The names and patterns live as long as the dialog uses them.
    let names: Vec<HSTRING> = request
        .filters
        .iter()
        .map(|(n, _)| HSTRING::from(n.as_str()))
        .collect();
    let specs: Vec<HSTRING> = request
        .filters
        .iter()
        .map(|(_, e)| HSTRING::from(filter_spec(e).as_str()))
        .collect();
    let filters: Vec<COMDLG_FILTERSPEC> = names
        .iter()
        .zip(&specs)
        .map(|(n, s)| COMDLG_FILTERSPEC {
            pszName: PCWSTR(n.as_ptr()),
            pszSpec: PCWSTR(s.as_ptr()),
        })
        .collect();
    unsafe {
        if !filters.is_empty() {
            let _ = dialog.SetFileTypes(&filters);
            let _ = dialog.SetFileTypeIndex(1);
        }
        let mut options = dialog.GetOptions().unwrap_or_default();
        options |= FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST;
        if request.many {
            options |= FOS_ALLOWMULTISELECT;
        }
        let _ = dialog.SetOptions(options);
        if let Some(title) = &request.title {
            let _ = dialog.SetTitle(&HSTRING::from(title.as_str()));
        }
        if let Some(name) = &request.file_name {
            let _ = dialog.SetFileName(&HSTRING::from(name.as_str()));
        }
        if let Some(dir) = request.directory.as_deref().filter(|d| d.is_dir()) {
            if let Ok(folder) = folder_item(dir) {
                let _ = dialog.SetFolder(&folder);
            }
        }
        let owner = request.owner.map(|h| HWND(h as *mut std::ffi::c_void));
        if dialog.Show(owner).is_err() {
            // Cancelled.
            return;
        }
        let mut paths = Vec::new();
        if let Ok(items) = dialog.GetResults() {
            let count = items.GetCount().unwrap_or(0);
            for i in 0..count {
                if let Ok(item) = items.GetItemAt(i) {
                    if let Some(p) = item_path(&item) {
                        paths.push(p);
                    }
                }
            }
        }
        give(paths);
    }
    // `dialog` is released here, after the window has its files.
}

/// The shell item of a folder.
unsafe fn folder_item(dir: &Path) -> windows::core::Result<IShellItem> {
    let wide = HSTRING::from(dir.as_os_str());
    unsafe { SHCreateItemFromParsingName(&wide, None) }
}

/// The file system path of a chosen item.
unsafe fn item_path(item: &IShellItem) -> Option<PathBuf> {
    let p = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.ok()?;
    let s = unsafe { p.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(p.0 as *const std::ffi::c_void)) };
    s.map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    /// #5959: each filter's extensions go to the dialog as its patterns.
    #[test]
    fn filters_become_the_dialogs_patterns() {
        let exts = vec!["cdr".to_string(), ".cdt".to_string()];
        assert_eq!(super::filter_spec(&exts), "*.cdr;*.cdt");
        assert_eq!(super::filter_spec(&[]), "*.*");
    }
}
