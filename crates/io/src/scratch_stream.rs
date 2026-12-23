//! A private disk-backed stream for native 64-bit readers.
use bytes::Bytes;
use memmap2::Mmap;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Store a stream on the user's cache filesystem. The OS reclaims the
/// temporary file once the last mapping or handle is dropped.
pub fn store(
    expected: u64,
    fill: &mut dyn FnMut(&mut dyn Write) -> io::Result<()>,
) -> io::Result<Bytes> {
    let cache =
        cache_dir().ok_or_else(|| io::Error::other("no cache directory for the drawing streams"))?;
    std::fs::create_dir_all(&cache)?;
    store_in(&cache, expected, fill)
}

#[cfg(target_os = "linux")]
fn cache_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".cache")))
}

#[cfg(target_os = "macos")]
fn cache_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|p| PathBuf::from(p).join("Library/Caches/TraceDraw"))
}

#[cfg(windows)]
fn cache_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("TraceDraw").join("Cache"))
}

fn store_in(
    dir: &Path,
    expected: u64,
    fill: &mut dyn FnMut(&mut dyn Write) -> io::Result<()>,
) -> io::Result<Bytes> {
    let mut file = private_file(dir)?;
    #[cfg(unix)]
    let available = {
        let fs = rustix::fs::fstatvfs(&file)?;
        fs.f_bavail.saturating_mul(fs.f_frsize)
    };
    #[cfg(windows)]
    let available = available_space(dir)?;
    if expected > available {
        return Err(io::Error::new(
            io::ErrorKind::StorageFull,
            "not enough disk space for drawing streams",
        ));
    }
    fill(&mut file)?;
    // Surface delayed write errors before lending any bytes to the parser.
    // Clean writes stay in the page cache for the parser and can be reclaimed
    // by the kernel when memory is needed.
    file.sync_data()?;
    if file.metadata()?.len() == 0 {
        return Ok(Bytes::new());
    }
    // SAFETY: On Linux the file has no name and cannot be linked. On macOS
    // the path has been unlinked before writing. On Windows an exclusive
    // handle denies other opens for reading, writing or deleting. The
    // callback sees only Write, and after mapping no handle writes again.
    let map = unsafe { Mmap::map(&file)? };
    #[cfg(unix)]
    let _ = map.advise(memmap2::Advice::Sequential);
    #[cfg(windows)]
    let map = PrivateMapping { map, _file: file };
    Ok(Bytes::from_owner(map))
}

#[cfg(windows)]
struct PrivateMapping {
    // Drop the view before closing the exclusive delete-on-close handle.
    map: Mmap,
    _file: File,
}

#[cfg(windows)]
impl AsRef<[u8]> for PrivateMapping {
    fn as_ref(&self) -> &[u8] {
        &self.map
    }
}

#[cfg(target_os = "linux")]
fn private_file(dir: &Path) -> io::Result<File> {
    use rustix::fs::{open, Mode, OFlags};

    let fd = open(
        dir,
        OFlags::TMPFILE | OFlags::EXCL | OFlags::RDWR | OFlags::CLOEXEC,
        Mode::RUSR | Mode::WUSR,
    )?;
    let file = File::from(fd);
    // A tmpfs would charge the drawing back to RAM, defeating the spill.
    // Filesystem IDs from linux/magic.h (tmpfs and ramfs).
    if matches!(
        rustix::fs::fstatfs(&file)?.f_type as u32,
        0x0102_1994 | 0x8584_58f6
    ) {
        return Err(io::Error::other(
            "the drawing cache is on a memory filesystem",
        ));
    }
    Ok(file)
}

#[cfg(any(target_os = "macos", windows, test))]
fn scratch_path(dir: &Path) -> io::Result<PathBuf> {
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(dir.join(format!(
        "tracedraw-cdr-{:032x}.tmp",
        u128::from_ne_bytes(random)
    )))
}

#[cfg(target_os = "macos")]
fn private_file(dir: &Path) -> io::Result<File> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

    let path = scratch_path(dir)?;
    // The creating descriptor keeps access. The name has no read or write
    // permissions before it is removed, and no drawing data exists yet.
    let file = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o000)
        .open(&path)?;
    std::fs::remove_file(path)?;
    if file.metadata()?.nlink() != 0 {
        return Err(io::Error::other("the drawing scratch file still has a name"));
    }
    Ok(file)
}

#[cfg(windows)]
fn private_file(dir: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE;

    File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(scratch_path(dir)?)
}

#[cfg(windows)]
fn available_space(dir: &Path) -> io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let path: Vec<u16> = dir
        .canonicalize()?
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    let mut available = 0;
    // SAFETY: path is null-terminated and available is a writable u64.
    // The two output pointers the caller does not need may be null.
    if unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut available, null_mut(), null_mut()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(available)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unnamed_scratch_stream_lives_as_long_as_its_bytes() {
        let cache = scratch_path(&std::env::current_dir().unwrap()).unwrap();
        std::fs::create_dir(&cache).unwrap();
        // The standard test checkout on Linux supports anonymous disk files.
        // On a memory-only or unsupported filesystem the adapter reports it.
        let map = match store_in(&cache, 6, &mut |w| w.write_all(b"abcdef")) {
            Ok(map) => map,
            Err(e)
                if cfg!(target_os = "linux")
                    && (matches!(
                        e.kind(),
                        io::ErrorKind::Unsupported | io::ErrorKind::ReadOnlyFilesystem
                    ) || e.to_string().contains("memory filesystem")) =>
            {
                std::fs::remove_dir(&cache).unwrap();
                return;
            }
            Err(e) => panic!("scratch stream: {e}"),
        };
        #[cfg(unix)]
        assert!(std::fs::read_dir(&cache).unwrap().next().is_none());
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION};

            let entry = std::fs::read_dir(&cache).unwrap().next().unwrap().unwrap();
            let error = File::open(entry.path()).unwrap_err();
            assert!(matches!(
                error.raw_os_error().map(|code| code as u32),
                Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION)
            ));
        }
        let range = map.slice(2..5);
        drop(map);
        assert_eq!(&range[..], b"cde");
        drop(range);
        assert!(std::fs::read_dir(&cache).unwrap().next().is_none());

        let error = store_in(&cache, u64::MAX, &mut |_| {
            panic!("a stream larger than the volume must not be written")
        })
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::StorageFull);

        for kind in [io::ErrorKind::Interrupted, io::ErrorKind::StorageFull] {
            let error = store_in(&cache, 6, &mut |w| {
                w.write_all(b"abc")?;
                Err(kind.into())
            })
            .unwrap_err();
            assert_eq!(error.kind(), kind);
            assert!(std::fs::read_dir(&cache).unwrap().next().is_none());
        }
        std::fs::remove_dir(&cache).unwrap();
    }
}
