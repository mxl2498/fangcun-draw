//! Publish complete, verified files without ever replacing an existing path.
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io,
    path::Path,
};

pub(super) fn publish(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<String> {
    let hash = format!("{:x}", Sha256::digest(bytes));
    publish_from(dir, name, bytes, &hash, |_| Ok(()))
}

// Check the private copy, never link an older user-accessible file as output.
pub(super) fn publish_from(
    dir: &Path,
    name: &str,
    mut source: impl io::Read,
    hash: &str,
    validate: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<String> {
    let nonce = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = dir.join(format!(".{name}.{nonce}.part"));
    let mut out = File::create_new(&tmp)?;
    let result = (|| {
        io::copy(&mut source, &mut out)?;
        out.sync_all()?;
        drop(out);
        let mut copy = File::open(&tmp)?;
        let mut check = Sha256::new();
        io::copy(&mut copy, &mut check)?;
        if format!("{:x}", check.finalize()) != hash {
            return Err(io::Error::other("SHA-256"));
        }
        validate(&mut copy)?;
        drop(copy);
        // Atomic no-clobber, even if another job raced the initial check.
        fs::hard_link(&tmp, dir.join(name))?;
        Ok(hash.to_owned())
    })();
    fs::remove_file(tmp)?;
    result
}

#[cfg(test)]
pub(super) fn save(
    dir: &Path,
    input: &str,
    records: usize,
    kind: &str,
    mut encode: impl FnMut(usize) -> io::Result<Vec<u8>>,
) -> io::Result<()> {
    let merged = kind == "sheets";
    let count = if merged { 1 } else { records };
    let name = |i| {
        if merged {
            "sheets.pdf".to_owned()
        } else {
            format!("record-{:04}.{kind}", i + 1)
        }
    };
    let manifest = "batch.csv";
    for file in (0..count)
        .map(name)
        .chain(std::iter::once(manifest.to_owned()))
    {
        if dir.join(&file).try_exists()? {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, file));
        }
    }
    let task = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let mut report = "task,record,file,input_sha256,output_sha256,status\n".to_owned();
    for i in 0..count {
        let file = name(i);
        let result = encode(i).and_then(|bytes| publish(dir, &file, &bytes));
        let (hash, status) = match &result {
            Ok(h) => (h.as_str(), "ok"),
            Err(_) => ("", "failed"),
        };
        let first = if merged { 1 } else { i + 1 };
        let last = if merged { records } else { i + 1 };
        for row in first..=last {
            report.push_str(&format!("{task},{row},{file},{input},{hash},{status}\n"));
        }
        if let Err(err) = result {
            publish(dir, manifest, report.as_bytes())?;
            return Err(err);
        }
    }
    publish(dir, manifest, report.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn outputs_are_verified_and_never_overwritten() {
        let dir = std::env::temp_dir().join(format!("p07-store-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        for mode in ["png", "pdf", "sheets"] {
            let d = dir.join(mode);
            fs::create_dir(&d).unwrap();
            save(&d, "sample", 3, mode, |i| Ok(vec![i as u8])).unwrap();
            let report = fs::read_to_string(d.join("batch.csv")).unwrap();
            assert_eq!(report.lines().count(), 4);
            assert!(report.contains(&format!("{:x}", Sha256::digest([0]))));
            assert_eq!(
                fs::read_dir(&d).unwrap().count(),
                if mode == "sheets" { 2 } else { 4 }
            );
            assert_eq!(
                save(&d, "sample", 3, mode, |_| unreachable!())
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::AlreadyExists
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn failed_record_is_reported_without_writing_partial_bytes() {
        let dir = std::env::temp_dir().join(format!("p07-fail-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        assert!(save(&dir, "sample", 3, "png", |i| if i == 1 {
            Err(io::Error::other("fixture"))
        } else {
            Ok(vec![1])
        })
        .is_err());
        assert!(fs::read_to_string(dir.join("batch.csv"))
            .unwrap()
            .contains(",2,record-0002.png,sample,,failed"));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(dir).unwrap();
    }
}
