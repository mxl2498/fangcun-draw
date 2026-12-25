//! Upscale with Magnific (#5516): the selected bitmap is sent to the
//! Magnific image upscaler with the user's own API key (Options > AI
//! Service), and the larger picture it sends back takes the bitmap's
//! place, at the same size on the page, as one undo step. Nothing is
//! sent and the menu row does not show until a key is given.
//!
//! The service works in steps: a request starts a task, the task is
//! asked about until it is done, and the finished picture is fetched
//! from the address it gives. All of it runs on a thread of its own; the
//! frame only looks at the channel.

use crate::app::App;
use crate::i18n::{tr, trf};
use base64::Engine as _;
use serde_json::{json, Value};
use tracedraw_core::{Command, ShapeId, ShapeKind};

/// The service's address.
pub const API: &str = "https://api.magnific.com/v1/ai/image-upscaler";
/// The header the key goes in.
const KEY_HEADER: &str = "x-magnific-api-key";
/// The scale factors the service takes.
pub const SCALES: [u8; 4] = [2, 4, 8, 16];
/// The most pixels a finished picture may have.
pub const MAX_PIXELS: u64 = 25_300_000;

/// The Magnific settings: the key (empty: off) and the scale.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct MagnificPrefs {
    pub key: String,
    pub scale: u8,
}

impl Default for MagnificPrefs {
    fn default() -> Self {
        MagnificPrefs {
            key: String::new(),
            scale: 2,
        }
    }
}

impl MagnificPrefs {
    pub fn on(&self) -> bool {
        !self.key.trim().is_empty()
    }
}

/// The body that starts an upscale of `png` by `scale`.
pub fn start_body(png: &[u8], scale: u8) -> String {
    json!({
        "image": base64::engine::general_purpose::STANDARD.encode(png),
        "scale_factor": format!("{scale}x"),
        "optimized_for": "standard",
    })
    .to_string()
}

/// Where a task stands, from the service's answer: its id, whether it
/// failed, and the picture's address once it is done.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskState {
    pub id: String,
    pub failed: bool,
    pub done: Option<String>,
}

pub fn task_state(body: &str) -> Option<TaskState> {
    let v: Value = serde_json::from_str(body).ok()?;
    let d = v.get("data").unwrap_or(&v);
    let id = d.get("task_id")?.as_str()?.to_string();
    let status = d.get("status").and_then(Value::as_str).unwrap_or("");
    let done = (status == "COMPLETED")
        .then(|| {
            d.get("generated")
                .and_then(Value::as_array)
                .and_then(|g| g.first())
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .flatten();
    Some(TaskState {
        id,
        failed: status == "FAILED",
        done,
    })
}

/// The scale that keeps a `w` by `h` picture within the service's size:
/// `scale`, or the largest smaller one that fits; `None` when none does.
pub fn fitting_scale(w: u32, h: u32, scale: u8) -> Option<u8> {
    SCALES
        .iter()
        .copied()
        .filter(|s| *s <= scale)
        .rev()
        .find(|s| u64::from(w) * u64::from(h) * u64::from(*s) * u64::from(*s) <= MAX_PIXELS)
}

/// A job running on its thread.
pub struct MagnificJob {
    pub shape: ShapeId,
    rx: std::sync::mpsc::Receiver<Result<Vec<u8>, String>>,
    /// Enlarged on this computer, without the service (#5562).
    pub simple: bool,
    // Dropping this sender wakes the online worker, even during a retry wait.
    #[cfg(not(target_arch = "wasm32"))]
    _keep_alive: Option<std::sync::mpsc::Sender<()>>,
}

#[cfg(not(target_arch = "wasm32"))]
fn run(
    key: String,
    png: Vec<u8>,
    scale: u8,
    stop: std::sync::mpsc::Receiver<()>,
) -> Result<Vec<u8>, String> {
    let active = || match stop.try_recv() {
        Err(std::sync::mpsc::TryRecvError::Empty) => Ok(()),
        _ => Err(tr("aiimg.off")),
    };
    use crate::net::{send, HttpRequest};
    let headers = vec![
        (KEY_HEADER.to_string(), key),
        ("Content-Type".to_string(), "application/json".to_string()),
    ];
    let body = start_body(&png, scale);
    active()?;
    let start = send(
        &HttpRequest {
            method: "POST",
            url: API.to_string(),
            headers: headers.clone(),
            body,
            bytes: Vec::new(),
        },
        1 << 20,
    )?;
    if start.status != 200 {
        return Err(trf("magnific.failed", &[("e", &format!("{} {}", start.status, start.body))]));
    }
    let mut state = task_state(&start.body).ok_or_else(|| tr("magnific.bad_answer"))?;
    let begun = web_time::Instant::now();
    while state.done.is_none() {
        if state.failed {
            return Err(tr("magnific.task_failed"));
        }
        if begun.elapsed() > std::time::Duration::from_secs(600) {
            return Err(crate::net::TIMED_OUT.to_string());
        }
        if !matches!(
            stop.recv_timeout(std::time::Duration::from_secs(3)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ) {
            return Err(tr("aiimg.off"));
        }
        active()?;
        let r = send(
            &HttpRequest {
                method: "GET",
                url: format!("{API}/{}", state.id),
                headers: headers.clone(),
                body: String::new(),
                bytes: Vec::new(),
            },
            1 << 20,
        )?;
        if r.status != 200 {
            return Err(trf("magnific.failed", &[("e", &format!("{} {}", r.status, r.body))]));
        }
        state = task_state(&r.body).ok_or_else(|| tr("magnific.bad_answer"))?;
    }
    let url = state.done.unwrap_or_default();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(300)))
        .tls_config(crate::net::tls_config())
        .build()
        .into();
    active()?;
    agent
        .get(&url)
        .call()
        .map_err(|e| e.to_string())?
        .into_body()
        .with_config()
        .limit(400 << 20)
        .read_to_vec()
        .map_err(|e| e.to_string())
}

impl App {
    /// Bitmaps > Upscale with Magnific: the selected bitmap goes to the
    /// service; [`Self::poll_magnific`] puts the answer in its place.
    pub fn magnific_upscale(&mut self) {
        if !self.ai_features_on() {
            self.status = tr("aiimg.off");
            return;
        }
        if self.magnific_job.is_some() {
            return;
        }
        let prefs = self.settings.magnific.clone();
        if !prefs.on() {
            self.status = tr("magnific.need_key");
            return;
        }
        let Some((shape, png)) = self.ai_source_bitmap() else {
            self.status = tr("aiimg.need_bitmap");
            return;
        };
        let (w, h) = match self.doc().find_shape(shape).map(|s| &s.kind) {
            Some(ShapeKind::Bitmap {
                width_px, height_px, ..
            }) => (*width_px, *height_px),
            _ => return,
        };
        let Some(scale) = fitting_scale(w, h, prefs.scale) else {
            self.status = tr("magnific.too_big");
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        #[cfg(not(target_arch = "wasm32"))]
        let (keep_alive, stop) = std::sync::mpsc::channel();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let key = prefs.key.trim().to_string();
            let png = png.to_vec();
            std::thread::spawn(move || {
                let _ = tx.send(run(key, png, scale, stop));
            });
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (png, scale);
            let _ = tx.send(Err(tr("magnific.desktop_only")));
        }
        self.magnific_job = Some(MagnificJob {
            shape,
            rx,
            simple: false,
            #[cfg(not(target_arch = "wasm32"))]
            _keep_alive: Some(keep_alive),
        });
        self.status = tr("magnific.working");
    }

    pub(crate) fn cancel_online_upscale(&mut self) {
        if self.magnific_job.as_ref().is_some_and(|job| !job.simple) {
            self.magnific_job = None;
            self.status = tr("aiimg.off");
        }
    }

    /// The answer of a running upscale, if it came: the bitmap gets the
    /// larger picture, at the same place and size. True while one runs.
    pub fn poll_magnific(&mut self) -> bool {
        if !self.ai_features_on() {
            self.cancel_online_upscale();
        }
        let Some(job) = self.magnific_job.as_ref() else {
            return false;
        };
        let answer = match job.rx.try_recv() {
            Ok(a) => a,
            Err(std::sync::mpsc::TryRecvError::Empty) => return true,
            Err(_) => Err(tr("magnific.task_failed")),
        };
        let (shape, simple) = (job.shape, job.simple);
        self.magnific_job = None;
        match answer {
            Ok(bytes) => {
                self.magnific_receive(shape, &bytes);
                if simple {
                    if let Some(ShapeKind::Bitmap {
                        width_px, height_px, ..
                    }) = self.doc().find_shape(shape).map(|s| &s.kind)
                    {
                        self.status = trf(
                            "upscale_simple.done",
                            &[("w", &width_px.to_string()), ("h", &height_px.to_string())],
                        );
                    }
                }
            }
            Err(e) if simple => self.status = e,
            Err(e) => self.status = trf("magnific.failed", &[("e", &e)]),
        }
        false
    }

    /// Bitmaps > Upscale Image (#5562, an option): the selected bitmap
    /// enlarged `factor` times on this computer, without AI, on a thread
    /// of its own; [`Self::poll_magnific`] puts it in place, at the same
    /// size on the page, one undo step.
    pub fn upscale_simple(&mut self, factor: u32) {
        if self.magnific_job.is_some() {
            return;
        }
        let Some((shape, png)) = self.ai_source_bitmap() else {
            self.status = tr("aiimg.need_bitmap");
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let work = move || {
            let pic = crate::bitmap_fx::decode(&png).ok_or_else(|| tr("aiimg.unreadable_image"))?;
            let big = crate::upscale_simple::upscale(&pic, factor)
                .ok_or_else(|| tr("upscale_simple.too_big"))?;
            crate::bitmap_fx::encode(&big).ok_or_else(|| tr("aiimg.unreadable_image"))
        };
        #[cfg(not(target_arch = "wasm32"))]
        if std::thread::Builder::new()
            .name("tracedraw-upscale".into())
            .spawn({
                let tx = tx.clone();
                move || {
                    let _ = tx.send(work());
                }
            })
            .is_err()
        {
            return;
        }
        #[cfg(target_arch = "wasm32")]
        let _ = tx.send(work());
        self.magnific_job = Some(MagnificJob {
            shape,
            rx,
            simple: true,
            #[cfg(not(target_arch = "wasm32"))]
            _keep_alive: None,
        });
        self.status = tr("upscale_simple.working");
    }

    pub(crate) fn magnific_receive(&mut self, shape: ShapeId, bytes: &[u8]) {
        let Some(ShapeKind::Bitmap { rect, .. }) =
            self.doc().find_shape(shape).map(|s| s.kind.clone())
        else {
            self.status = tr("aiimg.source_gone");
            return;
        };
        let Some(pic) = crate::bitmap_fx::decode(bytes) else {
            self.status = tr("aiimg.unreadable_image");
            return;
        };
        let Some(png) = crate::bitmap_fx::encode(&pic) else {
            return;
        };
        let cmd = Command::SetShapeKind {
            shape,
            kind: ShapeKind::Bitmap {
                rect,
                width_px: pic.width(),
                height_px: pic.height(),
                png: png.into(),
                fx: None,
            },
        };
        match self.engine.run_batch("Upscale", &[cmd]) {
            Ok(_) => {
                self.status = trf(
                    "magnific.done",
                    &[("w", &pic.width().to_string()), ("h", &pic.height().to_string())],
                )
            }
            Err(e) => self.status = e.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn u08_stop_disconnects_only_the_online_worker() {
        let mut app = App::headless();
        for simple in [false, true] {
            app.set_ai_enabled(true);
            let (keep_alive, stop) = std::sync::mpsc::channel();
            let (_tx, rx) = std::sync::mpsc::channel();
            app.magnific_job = Some(MagnificJob {
                shape: ShapeId(1),
                rx,
                simple,
                _keep_alive: Some(keep_alive),
            });
            app.set_ai_enabled(false);
            assert_eq!(app.magnific_job.is_some(), simple);
            assert_eq!(app.poll_magnific(), simple);
            assert_eq!(
                stop.try_recv() == Err(std::sync::mpsc::TryRecvError::Disconnected),
                !simple
            );
        }
    }

    /// #5516: the request names the scale and carries the picture; the
    /// task's answers are read for its id, its end and its picture; a
    /// picture that would be too large takes a smaller scale.
    #[test]
    fn the_magnific_task_is_read_and_its_picture_takes_the_place() {
        let body: Value = serde_json::from_str(&start_body(b"png", 4)).unwrap();
        assert_eq!(body["scale_factor"], "4x");
        assert_eq!(body["image"], "cG5n");
        let s = task_state(r#"{"data":{"generated":[],"task_id":"t1","status":"IN_PROGRESS"}}"#)
            .unwrap();
        assert_eq!((s.id.as_str(), s.failed, s.done.clone()), ("t1", false, None));
        let s = task_state(
            r#"{"data":{"generated":["https://x/a.png"],"task_id":"t1","status":"COMPLETED"}}"#,
        )
        .unwrap();
        assert_eq!(s.done.as_deref(), Some("https://x/a.png"));
        assert!(task_state(r#"{"data":{"task_id":"t1","status":"FAILED"}}"#).unwrap().failed);
        assert_eq!(fitting_scale(1000, 1000, 16), Some(4));
        assert_eq!(fitting_scale(100, 100, 2), Some(2));
        assert_eq!(fitting_scale(6000, 6000, 2), None);
        assert!(!MagnificPrefs::default().on());

        // The answer replaces the bitmap at its place, one undo step.
        let mut app = App::headless();
        let small = image::RgbaImage::from_pixel(4, 3, image::Rgba([200, 10, 10, 255]));
        let png = crate::bitmap_fx::encode(&small).unwrap();
        let rect = tracedraw_core::geometry::Rect::new(10.0, 10.0, 50.0, 40.0);
        let id = app
            .new_shape(ShapeKind::Bitmap {
                rect,
                width_px: 4,
                height_px: 3,
                png: png.clone().into(),
                fx: None,
            })
            .unwrap();
        let big = image::RgbaImage::from_pixel(8, 6, image::Rgba([200, 10, 10, 255]));
        app.magnific_receive(id, &crate::bitmap_fx::encode(&big).unwrap());
        match &app.doc().find_shape(id).unwrap().kind {
            ShapeKind::Bitmap {
                rect: r,
                width_px,
                height_px,
                ..
            } => {
                assert_eq!((*width_px, *height_px), (8, 6));
                assert_eq!(*r, rect);
            }
            _ => panic!("a bitmap"),
        }
        app.undo();
        assert!(matches!(
            app.doc().find_shape(id).unwrap().kind,
            ShapeKind::Bitmap { width_px: 4, .. }
        ));
    }
}
