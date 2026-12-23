//! Actions of the image editing mode (Bitmaps > Edit Inside): the
//! commands and effects run while recording are kept, named, and played
//! again on the picture being edited (one undo step) or on many picture
//! files at once (Batch), each saved as an exported picture.
//!
//! What can be recorded: the picture's turns, mirrors, crops, greys and
//! black and white, the selection commands, delete, red eye, flatten and
//! every effect and adjustment applied from the Effects panel (with its
//! settings).

use crate::pixel_edit::{self, PixelImage};
use crate::ui::pixel_cmds::PixelCmd;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;

/// One recorded step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Step {
    /// A command, by its name (`PixelCmd`'s).
    Cmd(String),
    /// An effect with its settings.
    Effect(tracedraw_core::BitmapEffect),
}

impl Step {
    /// The step as the Actions list shows it.
    pub fn label(&self) -> String {
        match self {
            Step::Cmd(name) => PixelCmd::from_id(&format!("pixel:{name}"))
                .map(|c| crate::i18n::tr(c.key()))
                .unwrap_or_else(|| name.clone()),
            Step::Effect(e) => crate::i18n::tr(&format!("fx.{}", e.id)),
        }
    }
}

/// A named list of steps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PixelAction {
    pub name: String,
    pub steps: Vec<Step>,
}

/// The commands a recording keeps.
pub fn recordable(c: PixelCmd) -> bool {
    matches!(
        c,
        PixelCmd::FlipH
            | PixelCmd::FlipV
            | PixelCmd::TurnRight
            | PixelCmd::TurnLeft
            | PixelCmd::Turn180
            | PixelCmd::AutoCrop
            | PixelCmd::Crop
            | PixelCmd::Grayscale
            | PixelCmd::BlackWhite
            | PixelCmd::Flatten
            | PixelCmd::SelectAll
            | PixelCmd::SelectNone
            | PixelCmd::InvertSelection
            | PixelCmd::Delete
            | PixelCmd::RedEye
            | PixelCmd::ContentFill
            | PixelCmd::Shadows
            | PixelCmd::Midtones
            | PixelCmd::Highlights
    )
}

thread_local! {
    static RECORDING: RefCell<Option<Vec<Step>>> = const { RefCell::new(None) };
}

/// Start recording (what was recorded before is dropped).
pub fn start_recording() {
    RECORDING.with(|r| *r.borrow_mut() = Some(Vec::new()));
}

/// Stop recording: the steps recorded, `None` when none was under way.
pub fn stop_recording() -> Option<Vec<Step>> {
    RECORDING.with(|r| r.borrow_mut().take())
}

pub fn is_recording() -> bool {
    RECORDING.with(|r| r.borrow().is_some())
}

/// How many steps the recording holds so far.
pub fn recorded_len() -> usize {
    RECORDING.with(|r| r.borrow().as_ref().map_or(0, Vec::len))
}

/// Keep command `c` when recording (and it is one that can be).
pub fn record_cmd(c: PixelCmd) {
    if recordable(c) {
        RECORDING.with(|r| {
            if let Some(v) = r.borrow_mut().as_mut() {
                v.push(Step::Cmd(format!("{c:?}")));
            }
        });
    }
}

/// Keep effect `e` when recording.
pub fn record_effect(e: &tracedraw_core::BitmapEffect) {
    RECORDING.with(|r| {
        if let Some(v) = r.borrow_mut().as_mut() {
            v.push(Step::Effect(e.clone()));
        }
    });
}

/// Run one step on `pi`; false when it changed nothing (or is unknown).
pub fn run_step(pi: &mut PixelImage, step: &Step) -> bool {
    let (w, h) = pi.img.dimensions();
    match step {
        Step::Effect(e) => pixel_edit::apply_effect(pi, e).is_some(),
        Step::Cmd(name) => {
            let Some(c) = PixelCmd::from_id(&format!("pixel:{name}")) else {
                return false;
            };
            let whole = |pi: &PixelImage| Some([0, 0, pi.img.width(), pi.img.height()]);
            let changed = match c {
                PixelCmd::FlipH | PixelCmd::FlipV => {
                    pixel_edit::flip(pi, c == PixelCmd::FlipH);
                    whole(pi)
                }
                PixelCmd::TurnRight => crate::pixel_ops::turn(pi, 1),
                PixelCmd::Turn180 => crate::pixel_ops::turn(pi, 2),
                PixelCmd::TurnLeft => crate::pixel_ops::turn(pi, 3),
                PixelCmd::AutoCrop => crate::pixel_ops::auto_crop(pi),
                PixelCmd::Crop => pixel_edit::crop_to_selection(pi),
                PixelCmd::Grayscale => crate::pixel_ops::grayscale(pi),
                PixelCmd::BlackWhite => crate::pixel_ops::black_and_white(pi, 128),
                PixelCmd::Flatten => pi.flatten().then(|| whole(pi)).flatten(),
                PixelCmd::SelectAll => {
                    pi.sel = Some(image::GrayImage::from_pixel(w, h, image::Luma([255])));
                    whole(pi)
                }
                PixelCmd::SelectNone => {
                    pi.sel = None;
                    whole(pi)
                }
                PixelCmd::InvertSelection => {
                    pi.sel = Some(pixel_edit::invert(pi.sel.as_ref(), w, h));
                    whole(pi)
                }
                PixelCmd::Delete => pixel_edit::clear_selection(pi),
                PixelCmd::RedEye => pixel_edit::red_eye_selection(pi),
                PixelCmd::ContentFill => pixel_edit::content_fill(pi),
                PixelCmd::Shadows | PixelCmd::Midtones | PixelCmd::Highlights => {
                    let t = match c {
                        PixelCmd::Shadows => pixel_edit::Tones::Shadows,
                        PixelCmd::Midtones => pixel_edit::Tones::Midtones,
                        _ => pixel_edit::Tones::Highlights,
                    };
                    pi.sel = Some(pixel_edit::tone_mask(&pi.img, t));
                    whole(pi)
                }
                _ => None,
            };
            changed.is_some()
        }
    }
}

/// Run every step of `steps` on `pi`: the box of what changed (the whole
/// picture) when any did.
pub fn run_all(pi: &mut PixelImage, steps: &[Step]) -> Option<pixel_edit::Dirty> {
    let mut any = false;
    for s in steps {
        any |= run_step(pi, s);
    }
    any.then(|| [0, 0, pi.img.width(), pi.img.height()])
}

/// What a batch did: the files written and those that failed, with why.
#[derive(Debug, Default, Clone)]
pub struct BatchReport {
    pub written: Vec<std::path::PathBuf>,
    pub failed: Vec<(std::path::PathBuf, String)>,
}

/// The file a batch writes for `src` into `dir` in format `ext`: the
/// same name, with `suffix` added (a number added when that is taken by
/// another file of the batch).
pub fn batch_target(src: &std::path::Path, dir: &std::path::Path, ext: &str, suffix: &str, taken: &[std::path::PathBuf]) -> std::path::PathBuf {
    let stem = src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "picture".into());
    let mut n = 1;
    loop {
        let name = if n == 1 {
            format!("{stem}{suffix}.{ext}")
        } else {
            format!("{stem}{suffix} ({n}).{ext}")
        };
        let p = dir.join(name);
        if !taken.contains(&p) && !crate::files::same_path(&p, src) {
            return p;
        }
        n += 1;
    }
}

/// Play `steps` on each picture file of `files` and export what is seen
/// into `dir` as `opts` says (layered .psd/.tif keep their layers while
/// the steps run).
pub fn run_batch(
    files: &[std::path::PathBuf],
    steps: &[Step],
    opts: &crate::pixel_files::ExportOpts,
    dir: &std::path::Path,
    suffix: &str,
) -> BatchReport {
    let mut rep = BatchReport::default();
    for f in files {
        let res = (|| -> Result<std::path::PathBuf, String> {
            let bytes = crate::files::read(f).map_err(|e| e.to_string())?;
            let mut pi = crate::pixel_files::open_layered(&bytes).ok_or_else(|| crate::i18n::tr("pixel.batch.unreadable"))?;
            run_all(&mut pi, steps);
            let dpi = crate::image_dpi::resolution(&bytes).map(|d| d.0).unwrap_or(96.0);
            let out = crate::pixel_files::export(&pi.composite(), opts, dpi)?;
            let target = batch_target(f, dir, &opts.format, suffix, &rep.written);
            crate::files::write(&target, out).map_err(|e| e.to_string())?;
            Ok(target)
        })();
        match res {
            Ok(p) => rep.written.push(p),
            Err(e) => rep.failed.push((f.clone(), e)),
        }
    }
    rep
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    #[test]
    fn a_recording_keeps_the_commands_it_can_and_plays_them_again() {
        start_recording();
        assert!(is_recording());
        record_cmd(PixelCmd::TurnRight);
        record_cmd(PixelCmd::ZoomIn); // not kept
        record_cmd(PixelCmd::Grayscale);
        record_effect(&crate::fx::new_effect("invert_colors"));
        assert_eq!(recorded_len(), 3);
        let steps = stop_recording().unwrap();
        assert!(!is_recording());
        let mut pi = PixelImage::new(RgbaImage::from_pixel(4, 2, Rgba([200, 10, 10, 255])));
        assert!(run_all(&mut pi, &steps).is_some());
        assert_eq!(pi.img.dimensions(), (2, 4), "turned");
        let q = pi.img.get_pixel(0, 0);
        assert_eq!(q[0], q[1], "grey");
        assert!(steps.iter().all(|s| !s.label().is_empty()));
        // Saved and read back.
        let a = PixelAction {
            name: "Test".into(),
            steps,
        };
        let json = serde_json::to_string(&a).unwrap();
        assert_eq!(serde_json::from_str::<PixelAction>(&json).unwrap(), a);
    }

    #[test]
    fn a_batch_exports_each_picture_with_the_steps_run() {
        let dir = std::env::temp_dir().join(format!("td_batch_{}", std::process::id()));
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let a = dir.join("a.png");
        RgbaImage::from_pixel(6, 3, Rgba([0, 0, 255, 255])).save(&a).unwrap();
        let bad = dir.join("b.png");
        std::fs::write(&bad, b"not a picture").unwrap();
        let steps = vec![Step::Cmd("TurnLeft".into())];
        let opts = crate::pixel_files::ExportOpts {
            format: "jpg".into(),
            ..Default::default()
        };
        let rep = run_batch(&[a.clone(), bad], &steps, &opts, &out, "");
        assert_eq!(rep.written.len(), 1);
        assert_eq!(rep.failed.len(), 1);
        let back = image::open(&rep.written[0]).unwrap();
        assert_eq!((back.width(), back.height()), (3, 6));
        assert!(rep.written[0].ends_with("a.jpg"));
        // Two pictures of one name get two files.
        let t = batch_target(&a, &out, "jpg", "", &rep.written);
        assert!(t.to_string_lossy().ends_with("a (2).jpg"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
