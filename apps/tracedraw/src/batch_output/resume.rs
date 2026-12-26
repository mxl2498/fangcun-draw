use super::store::publish;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io,
    path::Path,
};

// The first recipe is used for new jobs. PNG v2 records its print density.
// Keep v1 byte-for-byte on resume, even before the first file was published.
fn recipes(input: &str, records: usize, kind: &str) -> [Vec<u8>; 2] {
    let recipe = |v| format!("v{v}\n{input}\n{records}\n{kind}\n").into_bytes();
    [recipe(if kind == "png" { 2 } else { 1 }), recipe(1)]
}

// Resume directories are chosen by the user. Reject links and special files
// instead of reading, publishing or cleaning up through them.
fn present(path: &Path, directory: bool) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(meta) if (directory && meta.is_dir()) || (!directory && meta.is_file()) => Ok(true),
        Ok(_) => Err(io::Error::new(io::ErrorKind::AlreadyExists, path.display().to_string())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

// An unrelated file may occupy the recipe or manifest path. One extra
// byte is enough to reject an oversized record without reading it all.
fn read_record(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    File::open(path)?.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn read_receipt(path: &Path) -> io::Result<String> {
    use std::io::Read;
    // A receipt becomes part of a checkpoint name. Never accept a path.
    let mut hash = String::new();
    File::open(path)?.take(65).read_to_string(&mut hash)?;
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid receipt"));
    }
    Ok(hash)
}

// Match render.rs: the PDF marker must start the file and the EOF marker
// must occur at one of the final 32 possible five-byte positions.
fn check_pdf(source: &mut (impl io::Read + io::Seek)) -> io::Result<()> {
    use io::{Read, SeekFrom};
    let mut head = [0; 5];
    let mut tail = Vec::new();
    source.rewind()?;
    source.read_exact(&mut head)?;
    let len = source.seek(SeekFrom::End(0))?;
    source.seek(SeekFrom::Start(len.saturating_sub(36)))?;
    source.take(36).read_to_end(&mut tail)?;
    if &head != b"%PDF-" || !tail.windows(5).any(|s| s == b"%%EOF") {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid PDF"));
    }
    Ok(())
}

fn file_hash(path: &Path, pdf: bool) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut digest = Sha256::new();
    io::copy(&mut file, &mut digest)?;
    if pdf {
        check_pdf(&mut file)?;
    }
    Ok(format!("{:x}", digest.finalize()))
}

pub(super) fn save(
    dir: &Path,
    input: &str,
    records: usize,
    kind: &str,
    mut encode: impl FnMut(usize, bool) -> io::Result<Vec<u8>>,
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
    present(dir, true)?;
    let state = dir.join(".batch-resume-v1");
    match fs::create_dir(&state) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && present(&state, true)? => {}
        Err(e) => return Err(e),
    }
    let recipes = recipes(input, records, kind);
    let mut legacy_png = false;
    let recipe_path = state.join("recipe");
    if present(&recipe_path, false)? {
        let stored = read_record(&recipe_path, recipes[0].len())?;
        if !recipes.contains(&stored) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "recipe changed"));
        }
        legacy_png = stored != recipes[0];
    } else {
        // Never adopt receipts from a different job whose recipe is missing.
        if fs::read_dir(&state)?.next().transpose()?.is_some()
            || present(&dir.join("batch.csv"), false)?
            || (0..count).any(|i| dir.join(name(i)).symlink_metadata().is_ok())
        {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "untracked output"));
        }
        publish(&state, "recipe", &recipes[0])?;
    }
    let pdf = matches!(kind, "pdf" | "sheets");
    let check_job = || -> io::Result<()> {
        if pdf
            && !(present(dir, true)?
                && present(&state, true)?
                && present(&recipe_path, false)?
                && read_record(&recipe_path, recipes[0].len())? == recipes[0])
        {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "recipe changed"));
        }
        Ok(())
    };
    let task = input;
    let mut report = "task,record,file,input_sha256,output_sha256,status\n".to_owned();
    for i in 0..count {
        let file = name(i);
        let receipt = format!("{file}.sha256");
        let receipt_path = state.join(&receipt);
        let output = dir.join(&file);
        let result = (|| {
            check_job()?;
            let expected = if present(&receipt_path, false)? {
                Some(read_receipt(&receipt_path)?)
            } else {
                None
            };
            if present(&output, false)? {
                let actual = file_hash(&output, pdf)?;
                if expected.as_deref() == Some(actual.as_str()) {
                    return Ok(actual);
                }
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, file.clone()));
            }
            let checkpoint = |hash: &str| format!(".{file}.{hash}.pending");
            let check_receipt = |hash: &str| -> io::Result<()> {
                check_job()?;
                if !present(&receipt_path, false)? || read_receipt(&receipt_path)? != hash {
                    return Err(io::Error::other("receipt changed"));
                }
                Ok(())
            };
            let cleanup = |path: &Path, hash: &str| {
                if check_job().is_ok()
                    && matches!(present(&output, false), Ok(true))
                    && matches!(present(path, false), Ok(true))
                    && file_hash(path, true).is_ok_and(|actual| actual == hash)
                    && check_receipt(hash).is_ok()
                {
                    let _ = fs::remove_file(path);
                }
            };
            if let Some(old) = expected.as_deref().filter(|_| pdf) {
                let path = state.join(checkpoint(old));
                if present(&path, false)? {
                    // An old checkpoint may have other links. Stream it to a private
                    // copy, checking the copy's bytes and PDF markers before publish.
                    let source = File::open(&path)?;
                    let limit = source.metadata()?.len();
                    let source = io::Read::take(source, limit);
                    let hash = super::store::publish_from(dir, &file, source, old, |copy| {
                        check_pdf(copy)?;
                        check_receipt(old)
                    })?;
                    cleanup(&path, old);
                    return Ok(hash);
                }
            }
            let bytes = encode(i, legacy_png)?;
            if pdf {
                check_pdf(&mut io::Cursor::new(&bytes))?;
                check_job()?;
            }
            let digest = format!("{:x}", Sha256::digest(&bytes));
            if let Some(old) = expected {
                if old != digest {
                    return Err(io::Error::other("encoded output changed"));
                }
                if pdf {
                    check_receipt(&old)?;
                }
            } else if pdf {
                // PDF dates and IDs vary across runs. Keep the exact bytes before
                // issuing a v1 receipt. Never adopt an orphan, even if identical.
                let name = checkpoint(&digest);
                let path = state.join(&name);
                if present(&path, false)? {
                    return Err(io::Error::new(io::ErrorKind::AlreadyExists, name));
                }
                publish(&state, &name, &bytes)?;
                check_job()?;
                publish(&state, &receipt, digest.as_bytes())?;
                if !present(&path, false)? || file_hash(&path, true)? != digest {
                    return Err(io::Error::other("PDF checkpoint changed"));
                }
                check_receipt(&digest)?;
                // This run created the synced, verified file. Publish it once.
                fs::hard_link(&path, &output)?;
                cleanup(&path, &digest);
                return Ok(digest);
            } else {
                // Persist the expected hash before publishing the output.
                publish(&state, &receipt, digest.as_bytes())?;
            }
            publish(dir, &file, &bytes)
        })();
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
            check_job()?;
            let failure = format!("batch-failed-{:04}.csv", i + 1);
            if present(dir, true)? && !present(&dir.join(&failure), false)? {
                publish(dir, &failure, report.as_bytes())?;
            }
            return Err(err);
        }
    }
    check_job()?;
    let manifest = dir.join("batch.csv");
    if present(&manifest, false)? {
        if read_record(&manifest, report.len())? != report.as_bytes() {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "batch.csv"));
        }
    } else {
        publish(dir, "batch.csv", report.as_bytes())?;
    }
    Ok(())
}

pub(super) fn changed(dir: &Path, input: &str, records: usize, kind: &str) -> io::Result<bool> {
    let path = dir.join(".batch-resume-v1").join("recipe");
    if !present(dir, true)? || !present(&dir.join(".batch-resume-v1"), true)?
        || !present(&path, false)?
    {
        return Ok(false);
    }
    let recipes = recipes(input, records, kind);
    Ok(!recipes.contains(&read_record(&path, recipes[0].len())?))
}

pub(super) fn separate_folder(dir: &Path, input: &str, records: usize, kind: &str) -> io::Result<std::path::PathBuf> {
    present(dir, true)?;
    let path = dir.join(format!("batch-{input}-{records}-{kind}"));
    match fs::create_dir(&path) {
        Ok(()) => Ok(path),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && present(&path, true)? => Ok(path),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_or_incomplete_recipes_never_resume() {
        let dir = std::env::temp_dir().join(format!("png-recipe-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let state = dir.join(".batch-resume-v1");
        fs::create_dir(&state).unwrap();
        for (kind, recipe) in [
            ("png", "v3\nsample\n1\npng\n"),
            ("png", "v1\nsample\n1\npng"),
            ("pdf", "v2\nsample\n1\npdf\n"),
            ("sheets", "v2\nsample\n1\nsheets\n"),
        ] {
            fs::write(state.join("recipe"), recipe).unwrap();
            assert!(changed(&dir, "sample", 1, kind).unwrap());
            let err = save(&dir, "sample", 1, kind, |_, _| unreachable!()).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
            assert_eq!(fs::read_to_string(state.join("recipe")).unwrap(), recipe);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn outputs_are_verified_and_never_overwritten() {
        let dir = std::env::temp_dir().join(format!("p08-store-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        for mode in ["png", "pdf", "sheets"] {
            let d = dir.join(mode);
            fs::create_dir(&d).unwrap();
            let page = |i: usize| {
                if mode == "png" {
                    vec![i as u8]
                } else {
                    format!("%PDF-1.7\npage {i}\n%%EOF").into_bytes()
                }
            };
            save(&d, "sample", 3, mode, |i, _| Ok(page(i))).unwrap();
            let report = fs::read_to_string(d.join("batch.csv")).unwrap();
            assert_eq!(report.lines().count(), 4);
            assert!(report.contains(&format!("{:x}", Sha256::digest(page(0)))));
            assert_eq!(
                fs::read_dir(&d).unwrap().count(),
                if mode == "sheets" { 3 } else { 5 }
            );
            save(&d, "sample", 3, mode, |_, _| unreachable!()).unwrap();
            assert_eq!(save(&d, "changed", 3, mode, |_, _| unreachable!()).unwrap_err().kind(),
                io::ErrorKind::InvalidInput);
        }
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn failed_record_is_reported_without_writing_partial_bytes() {
        let dir = std::env::temp_dir().join(format!("p08-fail-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        assert!(save(&dir, "sample", 3, "png", |i, _| if i == 1 {
            Err(io::Error::other("fixture"))
        } else {
            Ok(vec![1])
        })
        .is_err());
        assert!(!dir.join("batch.csv").exists());
        assert!(dir.join("record-0001.png").is_file());
        assert!(!dir.join("record-0002.png").exists());
        assert!(fs::read_to_string(dir.join("batch-failed-0002.csv"))
            .unwrap()
            .contains(",2,record-0002.png,sample,,failed"));
        save(&dir, "sample", 3, "png", |i, _| {
            assert_ne!(i, 0);
            Ok(vec![1])
        }).unwrap();
        assert!(fs::read_to_string(dir.join("batch.csv")).unwrap().contains(",2,record-0002.png,sample,"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn damaged_or_untracked_files_are_never_skipped_or_replaced() {
        let dir = std::env::temp_dir().join(format!("p08-damage-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        save(&dir, "sample", 1, "png", |_, _| Ok(vec![1])).unwrap();
        fs::write(dir.join("record-0001.png"), [2]).unwrap();
        assert_eq!(save(&dir, "sample", 1, "png", |_, _| unreachable!()).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(dir.join("record-0001.png")).unwrap(), [2]);
        assert!(changed(&dir, "other", 1, "png").unwrap());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn interrupted_pdfs_resume_exact_bytes_before_encoding_again() {
        let root = std::env::temp_dir().join(format!("p08-pdf-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let original = b"%PDF-1.7\n/CreationDate (D:20261224000000Z)\n%%EOF";
        let digest = format!("{:x}", Sha256::digest(original));
        for (kind, name) in [("pdf", "record-0001.pdf"), ("sheets", "sheets.pdf")] {
            let dir = root.join(kind);
            fs::create_dir(&dir).unwrap();
            let state = dir.join(".batch-resume-v1");
            let output = dir.join(name);
            let receipt = state.join(format!("{name}.sha256"));
            let pending = state.join(format!(".{name}.{digest}.pending"));
            // Another writer takes the output after the initial existence check.
            let err = save(&dir, "sample", 2, kind, |_, _| {
                fs::write(&output, b"another writer")?;
                Ok(original.to_vec())
            }).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
            assert_eq!(fs::read(&output).unwrap(), b"another writer");
            assert_eq!(fs::read_to_string(&receipt).unwrap(), digest);
            assert_eq!(fs::read(&pending).unwrap(), original);
            assert!(!dir.join("batch.csv").exists());
            fs::remove_file(&output).unwrap();
            let mut calls = 0;
            save(&dir, "sample", 2, kind, |i, _| {
                assert_eq!((kind, i), ("pdf", 1));
                calls += 1;
                Ok(b"%PDF-1.7\npage two\n%%EOF".to_vec())
            }).unwrap();
            assert_eq!(calls, usize::from(kind == "pdf"));
            assert_eq!(fs::read(&output).unwrap(), original);
            assert!(!pending.exists());
            assert_eq!(fs::read_to_string(&receipt).unwrap(), digest);
            let report = fs::read_to_string(dir.join("batch.csv")).unwrap();
            assert_eq!(report.lines().count(), 3);
            assert!(report.contains(&format!("{digest},ok")));
            save(&dir, "sample", 2, kind, |_, _| unreachable!()).unwrap();
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn corrupt_staging_and_missing_legacy_bytes_never_replace_a_receipt() {
        let root = std::env::temp_dir().join(format!("p08-legacy-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let state = root.join(".batch-resume-v1");
        fs::create_dir(&state).unwrap();
        fs::write(state.join("recipe"), "v1\nsample\n1\nsheets\n").unwrap();
        let old = b"%PDF-1.7\nold\n%%EOF";
        let digest = format!("{:x}", Sha256::digest(old));
        let receipt = state.join("sheets.pdf.sha256");
        fs::write(&receipt, &digest).unwrap();
        let pending = state.join(format!(".sheets.pdf.{digest}.pending"));
        fs::write(&pending, b"corrupt").unwrap();
        assert!(save(&root, "sample", 1, "sheets", |_, _| unreachable!()).is_err());
        assert_eq!(fs::read(&pending).unwrap(), b"corrupt");
        fs::remove_file(&pending).unwrap();
        assert!(save(&root, "sample", 1, "sheets", |_, _| Ok(b"new".to_vec())).is_err());
        assert!(!root.join("batch.csv").exists());
        assert!(!root.join("sheets.pdf").exists());
        assert_eq!(fs::read_to_string(&receipt).unwrap(), digest);
        save(&root, "sample", 1, "sheets", |_, _| Ok(old.to_vec())).unwrap();
        assert_eq!(fs::read(root.join("sheets.pdf")).unwrap(), old);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn pdf_recovery_rejects_unbound_receipts_and_leaves_orphans_alone() {
        let root = std::env::temp_dir().join(format!("p08-orphan-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let state = root.join(".batch-resume-v1");
        fs::create_dir(&state).unwrap();
        let bytes = b"%PDF-1.7\nold\n%%EOF";
        let digest = format!("{:x}", Sha256::digest(bytes));
        let pending = state.join(format!(".sheets.pdf.{digest}.pending"));
        fs::write(&pending, bytes).unwrap();
        let receipt = state.join("sheets.pdf.sha256");
        fs::write(&receipt, &digest).unwrap();
        assert!(save(&root, "another", 1, "sheets", |_, _| unreachable!()).is_err());
        assert!(!state.join("recipe").exists());
        assert!(!root.join("sheets.pdf").exists());
        fs::write(state.join("recipe"), "v1\nsample\n1\nsheets\n").unwrap();
        fs::write(&receipt, "../invalid").unwrap();
        assert!(save(&root, "sample", 1, "sheets", |_, _| unreachable!()).is_err());
        fs::remove_file(&receipt).unwrap();
        let output = root.join("sheets.pdf");
        assert!(save(&root, "sample", 1, "sheets", |_, _| {
            fs::write(&output, b"another writer")?;
            Ok(bytes.to_vec())
        }).is_err());
        assert_eq!(fs::read(&output).unwrap(), b"another writer");
        fs::remove_file(&output).unwrap();
        assert!(save(&root, "sample", 1, "sheets", |_, _| Ok(bytes.to_vec())).is_err());
        assert!(!receipt.exists());
        assert!(!output.exists());
        assert_eq!(fs::read(&pending).unwrap(), bytes);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn pdf_recovery_does_not_follow_foreign_state_or_staging_links() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("p08-links-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let other = root.join("other");
        fs::create_dir(&other).unwrap();
        let state = root.join(".batch-resume-v1");
        symlink(&other, &state).unwrap();
        assert!(save(&root, "sample", 1, "pdf", |_, _| unreachable!()).is_err());
        assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
        fs::remove_file(&state).unwrap();
        fs::create_dir(&state).unwrap();
        fs::write(state.join("recipe"), "v1\nsample\n1\npdf\n").unwrap();
        let bytes = b"%PDF-1.7\nforeign\n%%EOF";
        let digest = format!("{:x}", Sha256::digest(bytes));
        fs::write(state.join("record-0001.pdf.sha256"), &digest).unwrap();
        let target = other.join("protected.pdf");
        fs::write(&target, bytes).unwrap();
        let link = state.join(format!(".record-0001.pdf.{digest}.pending"));
        symlink(&target, &link).unwrap();
        assert!(save(&root, "sample", 1, "pdf", |_, _| unreachable!()).is_err());
        assert!(!root.join("record-0001.pdf").exists());
        assert!(link.is_symlink());
        assert_eq!(fs::read(target).unwrap(), bytes);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_matching_receipt_is_not_proof_of_a_pdf() {
        let root = std::env::temp_dir().join(format!("p08-invalid-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        for (kind, name) in [("pdf", "record-0001.pdf"), ("sheets", "sheets.pdf")] {
            let dir = root.join(kind);
            let state = dir.join(".batch-resume-v1");
            fs::create_dir_all(&state).unwrap();
            fs::write(state.join("recipe"), format!("v1\nsample\n1\n{kind}\n")).unwrap();
            for bytes in [
                b"not a PDF\n%%EOF".as_slice(),
                b"%PDF-1.7\nmissing trailer",
                b"%PDF-1.7\n%%EOF01234567890123456789012345678901",
            ] {
                let digest = format!("{:x}", Sha256::digest(bytes));
                let receipt = state.join(format!("{name}.sha256"));
                fs::write(&receipt, &digest).unwrap();
                let pending = state.join(format!(".{name}.{digest}.pending"));
                fs::write(&pending, bytes).unwrap();
                assert!(save(&dir, "sample", 1, kind, |_, _| unreachable!()).is_err());
                assert!(!dir.join(name).exists());
                assert_eq!(fs::read(&pending).unwrap(), bytes);
                assert_eq!(fs::read_to_string(&receipt).unwrap(), digest);
                fs::rename(&pending, dir.join(name)).unwrap();
                assert!(save(&dir, "sample", 1, kind, |_, _| unreachable!()).is_err());
                assert_eq!(fs::read(dir.join(name)).unwrap(), bytes);
                assert!(!dir.join("batch.csv").exists());
                fs::remove_file(dir.join(name)).unwrap();
            }
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn another_pdf_job_does_not_receive_our_failure_report() {
        let root = std::env::temp_dir().join(format!("p08-other-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        for (kind, name) in [("pdf", "record-0001.pdf"), ("sheets", "sheets.pdf")] {
            let dir = root.join(kind);
            let state = dir.join(".batch-resume-v1");
            fs::create_dir(&dir).unwrap();
            let other = format!("v1\nother\n1\n{kind}\n");
            let result = save(&dir, "sample", 1, kind, |_, _| {
                fs::write(state.join("recipe"), &other)?;
                Ok(b"%PDF-1.7\npage\n%%EOF".to_vec())
            });
            assert!(result.is_err());
            assert_eq!(fs::read_to_string(state.join("recipe")).unwrap(), other);
            assert!(!dir.join("batch-failed-0001.csv").exists());
            assert!(!dir.join("batch.csv").exists());
            assert!(!dir.join(name).exists());
            assert_eq!(fs::read_dir(state).unwrap().count(), 1);
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_verified_output_does_not_require_cleanup_of_old_checkpoints() {
        let dir = std::env::temp_dir().join(format!("p08-published-{}", std::process::id()));
        let state = dir.join(".batch-resume-v1");
        fs::create_dir_all(&state).unwrap();
        let bytes = b"%PDF-1.7\n%%EOF0123456789012345678901234567890";
        let digest = format!("{:x}", Sha256::digest(bytes));
        fs::write(state.join("recipe"), "v1\nsample\n1\nsheets\n").unwrap();
        fs::write(state.join("sheets.pdf.sha256"), &digest).unwrap();
        let pending = state.join(format!(".sheets.pdf.{digest}.pending"));
        fs::write(&pending, bytes).unwrap();
        fs::write(dir.join("sheets.pdf"), bytes).unwrap();
        save(&dir, "sample", 1, "sheets", |_, _| unreachable!()).unwrap();
        assert_eq!(fs::read(&pending).unwrap(), bytes);
        assert_eq!(fs::read(dir.join("sheets.pdf")).unwrap(), bytes);
        fs::remove_dir_all(dir).unwrap();
    }
}
