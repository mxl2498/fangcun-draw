//! A native CDR larger than the available stream budget still carries
//! both pictures, in document order, through the disk-backed reader.
#![cfg(all(
    target_pointer_width = "64",
    any(target_os = "linux", target_os = "macos", windows)
))]

use std::io::{self, Cursor, Read, Write};
use tracedraw_core::{Document, Rect, Shape, ShapeKind, Size};
use zip::write::SimpleFileOptions;

fn drawing() -> Vec<u8> {
    let mut doc = Document::new("Pictures", Size::new(120.0, 60.0));
    for (index, colour) in [[0u8, 80, 200, 255], [240, 10, 40, 255]]
        .into_iter()
        .enumerate()
    {
        let mut png = Cursor::new(Vec::new());
        let image = image::RgbaImage::from_pixel(2, 2, image::Rgba(colour));
        image.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let x = 10.0 + index as f64 * 30.0;
        let id = doc.ids_mut().shape();
        doc.pages[0].layers[0].shapes.push(Shape::new(
            id,
            ShapeKind::Bitmap {
                rect: Rect::new(x, 10.0, x + 20.0, 30.0),
                width_px: 2,
                height_px: 2,
                png: png.into_inner().into(),
                fx: None,
            },
        ));
    }
    tracedraw_cdr::write::document_to_cdr(&doc)
}

fn padded_drawing(original: &[u8], bitmap_padding: u64, extra_stream_size: u64) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(original)).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(1));
    let mut padded = false;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).unwrap();
        let name = file.name().unwrap().into_owned();
        output.start_file(&name, opts).unwrap();
        io::copy(&mut file, &mut output).unwrap();
        if name == "content/data/Bitmaps.dat" {
            io::copy(&mut io::repeat(0).take(bitmap_padding), &mut output).unwrap();
            padded = true;
        }
        if name == "content/dataFileList.dat" && extra_stream_size > 0 {
            output.write_all(b"\nPadding.dat").unwrap();
        }
    }
    assert!(padded, "fixture has an external bitmap stream");
    if extra_stream_size > 0 {
        output
            .start_file("content/data/Padding.dat", opts)
            .unwrap();
        io::copy(&mut io::repeat(0).take(extra_stream_size), &mut output).unwrap();
    }
    output.finish().unwrap().into_inner()
}

#[test]
fn native_spilled_cdr_matches_the_in_memory_drawing() {
    let original = drawing();
    let (expected, expected_report) = tracedraw_cdr::open_bytes(&original, "pictures").unwrap();
    assert_eq!(expected_report.shapes, 2);
    let bytes = padded_drawing(&original, 68 << 20, 0);
    tracedraw_cdr::set_open_ram(32 << 20);
    assert!(matches!(
        tracedraw_cdr::open_bytes(&bytes, "pictures"),
        Err(tracedraw_cdr::Error::NeedsMemory { .. })
    ));
    // Exercise the same native callbacks used by both the UI and the CLI.
    // A scratch write that fails must never publish an incomplete drawing.
    let disk_full: tracedraw_cdr::container::StoreStream = |_, _| {
        Err(io::Error::new(
            io::ErrorKind::StorageFull,
            "scratch disk full",
        ))
    };
    assert!(matches!(tracedraw_cdr::open_reader_with_storage(
        Cursor::new(&bytes), "pictures", || Ok(()), Some(disk_full)
    ), Err(tracedraw_cdr::Error::Io(e)) if e.kind() == io::ErrorKind::StorageFull));
    let (actual, report) = tracedraw_cdr::open_reader_with_storage(
        Cursor::new(&bytes),
        "pictures",
        || Ok(()),
        Some(tracedraw_io::scratch_stream::store),
    )
    .unwrap();
    assert_eq!(report.shapes, expected_report.shapes);
    assert_eq!(report.skipped_objects, 0);
    assert_eq!(report.warnings, expected_report.warnings);
    let pictures = |doc: &Document| {
        doc.all_layers()
            .flat_map(|l| &l.shapes)
            .map(|s| match &s.kind {
                ShapeKind::Bitmap {
                    rect,
                    width_px,
                    height_px,
                    png,
                    ..
                } => (
                    *rect,
                    *width_px,
                    *height_px,
                    image::load_from_memory(png).unwrap().to_rgba8(),
                ),
                _ => panic!("expected bitmap"),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(pictures(&actual), pictures(&expected));
}

#[test]
#[ignore = "writes over 4 GiB of scratch data during native platform validation"]
fn native_cli_opens_multiple_gigabyte_streams_and_cleans_its_cache() {
    let bytes_per_stream = (2 << 30) + (32 << 20);
    let bytes = padded_drawing(&drawing(), bytes_per_stream, bytes_per_stream);
    let directory = std::env::temp_dir().join(format!("tracedraw-disk-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let path = directory.join("pictures.cdr");
    std::fs::write(&path, bytes).unwrap();

    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_tracedraw-cli"));
    command.args(["info"]).arg(&path);
    #[cfg(target_os = "linux")]
    let cache = directory.join("cache");
    #[cfg(target_os = "linux")]
    command.env("XDG_CACHE_HOME", &cache);
    #[cfg(target_os = "macos")]
    let cache = directory.join("Library/Caches/TraceDraw");
    #[cfg(target_os = "macos")]
    command.env("HOME", &directory);
    #[cfg(windows)]
    let cache = directory.join("TraceDraw/Cache");
    #[cfg(windows)]
    command.env("LOCALAPPDATA", &directory);

    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("2 object(s)"));
    assert!(std::fs::read_dir(&cache).unwrap().next().is_none());
    std::fs::remove_dir_all(directory).unwrap();
}
