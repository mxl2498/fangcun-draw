use sha2::{Digest, Sha256};
use std::{io, path::Path};
use tracedraw_core::Document;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(super) enum Mode {
    #[default]
    Png,
    Pdf,
    Sheets,
}

pub(super) fn input_hash(doc: &Document) -> io::Result<String> {
    let mut hash = Sha256::new();
    doc.write_tdraw_version(&mut hash, tracedraw_core::document::TDRAW_FORMAT_VERSION)
        .map_err(|e| io::Error::other(e.to_string()))?;
    Ok(format!("{:x}", hash.finalize()))
}

pub(super) fn kind(mode: Mode) -> &'static str {
    match mode {
        Mode::Png => "png",
        Mode::Pdf => "pdf",
        Mode::Sheets => "sheets",
    }
}

pub(super) fn write(doc: &Document, records: usize, mode: Mode, dir: &Path) -> io::Result<()> {
    let input = input_hash(doc)?;
    let kind = kind(mode);
    super::resume::save(dir, &input, records, kind, |i| {
        let invalid = || io::Error::other(kind);
        let page = doc.pages.get(i).ok_or_else(invalid)?;
        if mode == Mode::Png {
            let pix = tracedraw_render::render_page_export_image_ss(doc, page.id, 300., true, 1)
                .ok_or_else(invalid)?;
            return pix
                .encode_png()
                .map_err(|e| io::Error::other(e.to_string()));
        }
        let data = if mode == Mode::Sheets {
            tracedraw_io::pdf::document_to_pdf(doc)
        } else {
            tracedraw_io::pdf::document_to_pdf(&doc.with_master_layers_on_pages(&[i]))
        };
        if !data.starts_with(b"%PDF-") || !data.windows(5).rev().take(32).any(|s| s == b"%%EOF") {
            return Err(invalid());
        }
        Ok(data)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn three_formats_from_two_distinct_pages() {
        let mut doc = Document::new("sample", tracedraw_core::geometry::Size::new(25.4, 12.7));
        let mut second = doc.pages.first().unwrap().clone();
        second.id = doc.ids().clone().page();
        second.size.width = 50.8;
        doc.pages.push(second);
        let root = std::env::temp_dir().join(format!("p07-formats-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        for mode in [Mode::Png, Mode::Pdf, Mode::Sheets] {
            let dir = root.join(format!("{mode:?}"));
            fs::create_dir(&dir).unwrap();
            write(&doc, 2, mode, &dir).unwrap();
            if mode == Mode::Png {
                for (i, w) in [(1, 300u32), (2, 600)] {
                    let bytes = fs::read(dir.join(format!("record-{i:04}.png"))).unwrap();
                    assert_eq!(bytes.get(16..20), Some(w.to_be_bytes().as_slice()));
                }
            } else if mode == Mode::Pdf {
                assert_ne!(
                    fs::read(dir.join("record-0001.pdf")).unwrap(),
                    fs::read(dir.join("record-0002.pdf")).unwrap()
                );
            } else {
                assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
                assert!(dir.join("sheets.pdf").is_file());
            }
        }
        fs::remove_dir_all(root).unwrap();
    }
}
