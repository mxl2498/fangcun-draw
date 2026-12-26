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
    let state = dir.join(".batch-resume-v1");
    match fs::create_dir(&state) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let recipes = recipes(input, records, kind);
    let mut legacy_png = false;
    let recipe_path = state.join("recipe");
    if recipe_path.try_exists()? {
        let stored = fs::read(&recipe_path)?;
        if !recipes.contains(&stored) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "recipe changed"));
        }
        legacy_png = stored != recipes[0];
    } else {
        if dir.join("batch.csv").try_exists()? || (0..count).any(|i| dir.join(name(i)).exists()) {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "untracked output"));
        }
        publish(&state, "recipe", &recipes[0])?;
    }
    let task = input;
    let mut report = "task,record,file,input_sha256,output_sha256,status\n".to_owned();
    for i in 0..count {
        let file = name(i);
        let receipt = format!("{file}.sha256");
        let receipt_path = state.join(&receipt);
        let output = dir.join(&file);
        let result = (|| {
            let expected = if receipt_path.try_exists()? {
                Some(fs::read_to_string(&receipt_path)?)
            } else {
                None
            };
            if output.try_exists()? {
                let mut digest = Sha256::new();
                io::copy(&mut File::open(&output)?, &mut digest)?;
                let actual = format!("{:x}", digest.finalize());
                if expected.as_deref() == Some(actual.as_str()) {
                    return Ok(actual);
                }
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, file.clone()));
            }
            let bytes = encode(i, legacy_png)?;
            let digest = format!("{:x}", Sha256::digest(&bytes));
            if let Some(old) = expected {
                if old != digest {
                    return Err(io::Error::other("encoded output changed"));
                }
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
            let failure = format!("batch-failed-{:04}.csv", i + 1);
            if !dir.join(&failure).try_exists()? {
                publish(dir, &failure, report.as_bytes())?;
            }
            return Err(err);
        }
    }
    let manifest = dir.join("batch.csv");
    if manifest.try_exists()? {
        if fs::read(&manifest)? != report.as_bytes() {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "batch.csv"));
        }
    } else {
        publish(dir, "batch.csv", report.as_bytes())?;
    }
    Ok(())
}

pub(super) fn changed(dir: &Path, input: &str, records: usize, kind: &str) -> io::Result<bool> {
    let path = dir.join(".batch-resume-v1").join("recipe");
    if !path.try_exists()? {
        return Ok(false);
    }
    Ok(!recipes(input, records, kind).contains(&fs::read(path)?))
}

pub(super) fn separate_folder(dir: &Path, input: &str, records: usize, kind: &str) -> io::Result<std::path::PathBuf> {
    let path = dir.join(format!("batch-{input}-{records}-{kind}"));
    match fs::create_dir(&path) {
        Ok(()) => Ok(path),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && path.is_dir() => Ok(path),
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
            save(&d, "sample", 3, mode, |i, _| Ok(vec![i as u8])).unwrap();
            let report = fs::read_to_string(d.join("batch.csv")).unwrap();
            assert_eq!(report.lines().count(), 4);
            assert!(report.contains(&format!("{:x}", Sha256::digest([0]))));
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
}
