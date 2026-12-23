//! The desktop portal's Save dialog, asked directly so that its answer
//! tells which file type was chosen in the dialog's list (#6485): the
//! GNOME dialog leaves the typed name's extension as it was when another
//! type is chosen, and the file dialog crate keeps only the path.
//!
//! libdbus is loaded when first needed, as the file dialog crate does;
//! without it, or without a portal, [`save`] answers `None` and the
//! caller asks the crate's dialog instead.

// Tests answer the Save dialog themselves (files::test_save).
#![cfg_attr(test, allow(dead_code))]

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::sync::OnceLock;

/// What the Save dialog is asked with.
pub struct SaveRequest {
    pub title: String,
    pub filters: Vec<(String, Vec<String>)>,
    pub file_name: Option<String>,
    pub directory: Option<PathBuf>,
}

/// The portal's answer: the path and the name of the file type chosen,
/// or nothing when the user cancelled.
pub type Answer = Option<(PathBuf, Option<String>)>;

/// Ask the portal's Save dialog; `None` when there is no portal to ask.
pub fn save(request: &SaveRequest) -> Option<Answer> {
    let lib = Lib::get()?;
    let conn = Connection::session(lib)?;
    // A name for this request only: the process and a count of the
    // dialogs it asked for.
    static ASKED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let token = format!(
        "tracedraw_{}_{}",
        std::process::id(),
        ASKED.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let sender = conn
        .unique_name()?
        .trim_start_matches(':')
        .replace('.', "_");
    let expected = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    conn.listen(&expected);
    let call = save_call(lib, request, &token)?;
    let reply = conn.call(&call)?;
    let mut iter = Iter::read(lib, &reply)?;
    let given = iter.string(DBUS_TYPE_OBJECT_PATH)?;
    if given != expected {
        // Portals before 0.9 name the request object themselves.
        conn.listen(&given);
    }
    Some(conn.wait_response(&[expected, given]))
}

const DBUS_TYPE_ARRAY: c_int = b'a' as c_int;
const DBUS_TYPE_VARIANT: c_int = b'v' as c_int;
const DBUS_TYPE_STRING: c_int = b's' as c_int;
const DBUS_TYPE_OBJECT_PATH: c_int = b'o' as c_int;
const DBUS_TYPE_DICT_ENTRY: c_int = b'e' as c_int;
const DBUS_TYPE_STRUCT: c_int = b'r' as c_int;
const DBUS_TYPE_UINT32: c_int = b'u' as c_int;
const DBUS_TYPE_BYTE: c_int = b'y' as c_int;

/// libdbus's `DBusError` and `DBusMessageIter`, room enough for either
/// (72 bytes and 32 on 64-bit systems), aligned for its pointers.
#[repr(C, align(8))]
struct Opaque([u8; 128]);

macro_rules! lib {
    ($($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        struct Lib {
            $($name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
        }

        impl Lib {
            fn load(handle: *mut c_void) -> Option<Self> {
                Some(Self {
                    $($name: unsafe {
                        let name = concat!(stringify!($name), "\0");
                        let symbol = libc::dlsym(handle, name.as_ptr().cast());
                        if symbol.is_null() {
                            return None;
                        }
                        std::mem::transmute::<
                            *mut c_void,
                            unsafe extern "C" fn($($arg),*) $(-> $ret)?,
                        >(symbol)
                    },)*
                })
            }
        }
    };
}

lib! {
    dbus_error_init: fn(*mut Opaque);
    dbus_error_free: fn(*mut Opaque);
    dbus_error_is_set: fn(*const Opaque) -> u32;
    dbus_bus_get_private: fn(c_int, *mut Opaque) -> *mut c_void;
    dbus_bus_get_unique_name: fn(*mut c_void) -> *const c_char;
    dbus_bus_add_match: fn(*mut c_void, *const c_char, *mut Opaque);
    dbus_connection_set_exit_on_disconnect: fn(*mut c_void, u32);
    dbus_connection_flush: fn(*mut c_void);
    dbus_connection_close: fn(*mut c_void);
    dbus_connection_unref: fn(*mut c_void);
    dbus_connection_send_with_reply_and_block:
        fn(*mut c_void, *mut c_void, c_int, *mut Opaque) -> *mut c_void;
    dbus_connection_read_write: fn(*mut c_void, c_int) -> u32;
    dbus_connection_pop_message: fn(*mut c_void) -> *mut c_void;
    dbus_message_new_method_call:
        fn(*const c_char, *const c_char, *const c_char, *const c_char) -> *mut c_void;
    dbus_message_unref: fn(*mut c_void);
    dbus_message_is_signal: fn(*mut c_void, *const c_char, *const c_char) -> u32;
    dbus_message_get_path: fn(*mut c_void) -> *const c_char;
    dbus_message_iter_init: fn(*mut c_void, *mut Opaque) -> u32;
    dbus_message_iter_init_append: fn(*mut c_void, *mut Opaque);
    dbus_message_iter_append_basic: fn(*mut Opaque, c_int, *const c_void) -> u32;
    dbus_message_iter_open_container: fn(*mut Opaque, c_int, *const c_char, *mut Opaque) -> u32;
    dbus_message_iter_close_container: fn(*mut Opaque, *mut Opaque) -> u32;
    dbus_message_iter_get_arg_type: fn(*mut Opaque) -> c_int;
    dbus_message_iter_get_basic: fn(*mut Opaque, *mut c_void);
    dbus_message_iter_next: fn(*mut Opaque) -> u32;
    dbus_message_iter_recurse: fn(*mut Opaque, *mut Opaque);
}

// The functions are plain C entry points of a library never unloaded.
unsafe impl Send for Lib {}
unsafe impl Sync for Lib {}

impl Lib {
    fn get() -> Option<&'static Lib> {
        static LIB: OnceLock<Option<Lib>> = OnceLock::new();
        LIB.get_or_init(|| {
            ["libdbus-1.so.3\0", "libdbus-1.so\0"]
                .iter()
                .find_map(|name| {
                    let handle = unsafe {
                        libc::dlopen(name.as_ptr().cast(), libc::RTLD_LAZY | libc::RTLD_LOCAL)
                    };
                    (!handle.is_null()).then(|| Lib::load(handle)).flatten()
                })
        })
        .as_ref()
    }
}

/// A `DBusError`, freed when dropped.
struct Error<'a> {
    lib: &'a Lib,
    raw: Box<Opaque>,
}

impl<'a> Error<'a> {
    fn new(lib: &'a Lib) -> Self {
        let mut raw = Box::new(Opaque([0; 128]));
        unsafe { (lib.dbus_error_init)(&mut *raw) };
        Self { lib, raw }
    }

    fn is_set(&self) -> bool {
        unsafe { (self.lib.dbus_error_is_set)(&*self.raw) != 0 }
    }
}

impl Drop for Error<'_> {
    fn drop(&mut self) {
        unsafe { (self.lib.dbus_error_free)(&mut *self.raw) };
    }
}

/// A message, unreferenced when dropped.
struct Message<'a> {
    lib: &'a Lib,
    raw: *mut c_void,
}

impl Drop for Message<'_> {
    fn drop(&mut self) {
        unsafe { (self.lib.dbus_message_unref)(self.raw) };
    }
}

/// A private connection to the session bus, closed when dropped.
struct Connection<'a> {
    lib: &'a Lib,
    raw: *mut c_void,
}

impl<'a> Connection<'a> {
    fn session(lib: &'a Lib) -> Option<Self> {
        let mut error = Error::new(lib);
        let raw = unsafe { (lib.dbus_bus_get_private)(0, &mut *error.raw) };
        if raw.is_null() || error.is_set() {
            return None;
        }
        // A bus going away must not end the program.
        unsafe { (lib.dbus_connection_set_exit_on_disconnect)(raw, 0) };
        Some(Self { lib, raw })
    }

    fn unique_name(&self) -> Option<String> {
        let name = unsafe { (self.lib.dbus_bus_get_unique_name)(self.raw) };
        (!name.is_null()).then(|| {
            unsafe { CStr::from_ptr(name) }
                .to_string_lossy()
                .into_owned()
        })
    }

    fn listen(&self, path: &str) {
        let rule = format!(
            "type='signal',sender='org.freedesktop.portal.Desktop',path='{path}',\
             interface='org.freedesktop.portal.Request',member='Response'"
        );
        let Ok(rule) = CString::new(rule) else { return };
        let mut error = Error::new(self.lib);
        unsafe {
            (self.lib.dbus_bus_add_match)(self.raw, rule.as_ptr(), &mut *error.raw);
            (self.lib.dbus_connection_flush)(self.raw);
        }
    }

    fn call(&self, message: &Message) -> Option<Message<'a>> {
        let mut error = Error::new(self.lib);
        let raw = unsafe {
            (self.lib.dbus_connection_send_with_reply_and_block)(
                self.raw,
                message.raw,
                -1,
                &mut *error.raw,
            )
        };
        if raw.is_null() || error.is_set() {
            if !raw.is_null() {
                unsafe { (self.lib.dbus_message_unref)(raw) };
            }
            return None;
        }
        Some(Message { lib: self.lib, raw })
    }

    /// The Response signal on one of `paths`, read as the dialog's answer;
    /// a bus gone before it counts as cancelled.
    fn wait_response(&self, paths: &[String]) -> Answer {
        loop {
            if unsafe { (self.lib.dbus_connection_read_write)(self.raw, -1) } == 0 {
                return None;
            }
            loop {
                let raw = unsafe { (self.lib.dbus_connection_pop_message)(self.raw) };
                if raw.is_null() {
                    break;
                }
                let message = Message { lib: self.lib, raw };
                let response = unsafe {
                    (self.lib.dbus_message_is_signal)(
                        raw,
                        c"org.freedesktop.portal.Request".as_ptr(),
                        c"Response".as_ptr(),
                    ) != 0
                };
                let path = unsafe { (self.lib.dbus_message_get_path)(raw) };
                if response
                    && !path.is_null()
                    && paths
                        .iter()
                        .any(|p| p.as_bytes() == unsafe { CStr::from_ptr(path) }.to_bytes())
                {
                    return read_response(self.lib, &message);
                }
            }
        }
    }
}

impl Drop for Connection<'_> {
    fn drop(&mut self) {
        unsafe {
            (self.lib.dbus_connection_close)(self.raw);
            (self.lib.dbus_connection_unref)(self.raw);
        }
    }
}

/// A message iterator, reading or appending.
struct Iter<'a> {
    lib: &'a Lib,
    raw: Box<Opaque>,
}

impl<'a> Iter<'a> {
    fn blank(lib: &'a Lib) -> Self {
        Self {
            lib,
            raw: Box::new(Opaque([0; 128])),
        }
    }

    fn read(lib: &'a Lib, message: &Message) -> Option<Self> {
        let mut iter = Self::blank(lib);
        (unsafe { (lib.dbus_message_iter_init)(message.raw, &mut *iter.raw) } != 0).then_some(iter)
    }

    fn append(lib: &'a Lib, message: &Message) -> Self {
        let mut iter = Self::blank(lib);
        unsafe { (lib.dbus_message_iter_init_append)(message.raw, &mut *iter.raw) };
        iter
    }

    fn kind(&mut self) -> c_int {
        unsafe { (self.lib.dbus_message_iter_get_arg_type)(&mut *self.raw) }
    }

    fn next(&mut self) -> bool {
        unsafe { (self.lib.dbus_message_iter_next)(&mut *self.raw) != 0 }
    }

    fn inner(&mut self) -> Self {
        let mut sub = Self::blank(self.lib);
        unsafe { (self.lib.dbus_message_iter_recurse)(&mut *self.raw, &mut *sub.raw) };
        sub
    }

    /// The string (or object path) here.
    fn string(&mut self, kind: c_int) -> Option<String> {
        if self.kind() != kind {
            return None;
        }
        let mut text: *const c_char = std::ptr::null();
        unsafe { (self.lib.dbus_message_iter_get_basic)(&mut *self.raw, (&raw mut text).cast()) };
        (!text.is_null()).then(|| {
            unsafe { CStr::from_ptr(text) }
                .to_string_lossy()
                .into_owned()
        })
    }

    fn u32(&mut self) -> Option<u32> {
        if self.kind() != DBUS_TYPE_UINT32 {
            return None;
        }
        let mut value = 0u32;
        unsafe { (self.lib.dbus_message_iter_get_basic)(&mut *self.raw, (&raw mut value).cast()) };
        Some(value)
    }

    fn put_string(&mut self, text: &str) {
        let text = CString::new(text.replace('\0', "")).unwrap_or_default();
        let ptr = text.as_ptr();
        unsafe {
            (self.lib.dbus_message_iter_append_basic)(
                &mut *self.raw,
                DBUS_TYPE_STRING,
                (&raw const ptr).cast(),
            )
        };
    }

    fn put_basic<T>(&mut self, kind: c_int, value: T) {
        unsafe {
            (self.lib.dbus_message_iter_append_basic)(
                &mut *self.raw,
                kind,
                (&raw const value).cast(),
            )
        };
    }

    fn container(&mut self, kind: c_int, signature: Option<&CStr>, fill: impl FnOnce(&mut Self)) {
        let mut sub = Self::blank(self.lib);
        let signature = signature.map_or(std::ptr::null(), CStr::as_ptr);
        unsafe {
            (self.lib.dbus_message_iter_open_container)(
                &mut *self.raw,
                kind,
                signature,
                &mut *sub.raw,
            )
        };
        fill(&mut sub);
        unsafe { (self.lib.dbus_message_iter_close_container)(&mut *self.raw, &mut *sub.raw) };
    }

    /// One `{sv}` entry of an options dictionary.
    fn entry(&mut self, key: &str, signature: &CStr, value: impl FnOnce(&mut Self)) {
        self.container(DBUS_TYPE_DICT_ENTRY, None, |entry| {
            entry.put_string(key);
            entry.container(DBUS_TYPE_VARIANT, Some(signature), value);
        });
    }
}

/// One file type as the portal takes it: a name and its globs.
fn put_filter(iter: &mut Iter, name: &str, extensions: &[String]) {
    iter.container(DBUS_TYPE_STRUCT, None, |filter| {
        filter.put_string(name);
        filter.container(DBUS_TYPE_ARRAY, Some(c"(us)"), |globs| {
            for ext in extensions {
                globs.container(DBUS_TYPE_STRUCT, None, |glob| {
                    glob.put_basic(DBUS_TYPE_UINT32, 0u32);
                    glob.put_string(&if ext.is_empty() || ext == "*" {
                        "*".to_string()
                    } else {
                        format!("*.{ext}")
                    });
                });
            }
        });
    });
}

/// The FileChooser.SaveFile call.
fn save_call<'a>(lib: &'a Lib, request: &SaveRequest, token: &str) -> Option<Message<'a>> {
    let raw = unsafe {
        (lib.dbus_message_new_method_call)(
            c"org.freedesktop.portal.Desktop".as_ptr(),
            c"/org/freedesktop/portal/desktop".as_ptr(),
            c"org.freedesktop.portal.FileChooser".as_ptr(),
            c"SaveFile".as_ptr(),
        )
    };
    if raw.is_null() {
        return None;
    }
    let message = Message { lib, raw };
    let filters: Vec<_> = request
        .filters
        .iter()
        .filter(|(_, e)| !e.is_empty())
        .collect();
    let mut args = Iter::append(lib, &message);
    args.put_string("");
    args.put_string(&request.title);
    args.container(DBUS_TYPE_ARRAY, Some(c"{sv}"), |options| {
        options.entry("handle_token", c"s", |v| v.put_string(token));
        if let Some(name) = &request.file_name {
            options.entry("current_name", c"s", |v| v.put_string(name));
        }
        if let Some(dir) = request.directory.as_ref().filter(|d| d.is_dir()) {
            options.entry("current_folder", c"ay", |v| {
                v.container(DBUS_TYPE_ARRAY, Some(c"y"), |bytes| {
                    for &b in dir.as_os_str().as_bytes().iter().chain(&[0]) {
                        bytes.put_basic(DBUS_TYPE_BYTE, b);
                    }
                });
            });
        }
        if !filters.is_empty() {
            options.entry("filters", c"a(sa(us))", |v| {
                v.container(DBUS_TYPE_ARRAY, Some(c"(sa(us))"), |list| {
                    for (name, exts) in &filters {
                        put_filter(list, name, exts);
                    }
                });
            });
            // The list starts on the suggested name's type, so only a type
            // the user picks there differs from it.
            let ext = request
                .file_name
                .as_deref()
                .and_then(|n| std::path::Path::new(n).extension())
                .and_then(|e| e.to_str());
            let current = ext.and_then(|ext| {
                filters
                    .iter()
                    .find(|(_, exts)| exts.iter().any(|e| e.eq_ignore_ascii_case(ext)))
            });
            if let Some((name, exts)) = current {
                options.entry("current_filter", c"(sa(us))", |v| put_filter(v, name, exts));
            }
        }
    });
    Some(message)
}

/// The Response signal's code, path and chosen file type.
fn read_response(lib: &Lib, message: &Message) -> Answer {
    let mut iter = Iter::read(lib, message)?;
    if iter.u32()? != 0 || !iter.next() || iter.kind() != DBUS_TYPE_ARRAY {
        return None;
    }
    let (mut path, mut chosen) = (None, None);
    let mut entries = iter.inner();
    while entries.kind() == DBUS_TYPE_DICT_ENTRY {
        let mut entry = entries.inner();
        let key = entry.string(DBUS_TYPE_STRING).unwrap_or_default();
        entry.next();
        let mut value = entry.inner();
        match key.as_str() {
            "uris" if value.kind() == DBUS_TYPE_ARRAY => {
                path = value
                    .inner()
                    .string(DBUS_TYPE_STRING)
                    .and_then(|uri| file_path(&uri));
            }
            "current_filter" if value.kind() == DBUS_TYPE_STRUCT => {
                chosen = value.inner().string(DBUS_TYPE_STRING);
            }
            _ => {}
        }
        entries.next();
    }
    path.map(|p| (p, chosen))
}

/// The local path of a `file://` URI, its escapes undone.
pub(crate) fn file_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (
            bytes[i],
            bytes.get(i + 1).and_then(|&b| hex(b)),
            bytes.get(i + 2).and_then(|&b| hex(b)),
        ) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (b, ..) => {
                out.push(b);
                i += 1;
            }
        }
    }
    // A host part ("file://host/path") is left out: the path starts at '/'.
    let start = out.iter().position(|&b| b == b'/')?;
    Some(PathBuf::from(std::ffi::OsString::from_vec(
        out.split_off(start),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_portals_file_uris_become_paths() {
        assert_eq!(
            file_path("file:///home/ana/Imagens/desenho%20novo.png"),
            Some(PathBuf::from("/home/ana/Imagens/desenho novo.png"))
        );
        assert_eq!(
            file_path("file:///tmp/a%C3%A7%C3%BAcar.svg"),
            Some(PathBuf::from("/tmp/açúcar.svg"))
        );
        assert_eq!(file_path("https://example.com/a.svg"), None);
    }
}
