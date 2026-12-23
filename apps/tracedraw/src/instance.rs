//! One window for every start (#646). A start that finds TraceDraw running
//! hands the files it was given to that window, which opens them in tabs of
//! their own, and ends; started with no file it opens a window of its own,
//! as `--new-instance` always does, unless Options > General allows only
//! one TraceDraw at a time (#5188): then it brings the running window to
//! the front and ends.
//!
//! The first start holds a lock on `instance.lock` in the settings folder
//! for as long as it runs (the system lets go of it when the process ends,
//! a crash too, so nothing stale is left in the way) and listens on a port
//! of this computer that `instance.json` names with a token only this user
//! can read. A later start sends one line, `{"token":…,"files":[…]}`, and
//! the window answers `{"ok":true}`. The window only takes the paths in
//! between frames, from a channel ([`open_handed_over`]): one `try_recv` a
//! frame when nothing came.
//!
//! The window comes to the front for the files (#2129). Windows lets only
//! the program the user last started or clicked bring a window to the
//! foreground: that is the start the file manager made for a
//! double-clicked file, not the window that has been running. So the
//! start passes its right on to the window's process before it sends the
//! files ([`allow_foreground`]), and the window comes up in the frame the
//! files arrive, before it reads them, from the app's logic, which a
//! minimized window runs without any ui ([`bring_up_for_handed_over`]).

use crate::app::App;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// The file the running window holds a lock on.
pub const LOCK_FILE: &str = "instance.lock";
/// Where the running window listens: port, token and process.
pub const INFO_FILE: &str = "instance.json";
/// The longest request read, in bytes.
const MAX_REQUEST: u64 = 1 << 20;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Info {
    port: u16,
    token: String,
    pid: u32,
}

#[derive(Debug, Serialize, Deserialize)]
struct Request {
    token: String,
    files: Vec<PathBuf>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Reply {
    ok: bool,
}

/// What a start is.
pub enum Claim {
    /// The first: it keeps the window that later starts hand files to.
    Primary(Primary),
    /// Its files went to the running window: it ends.
    HandedOver,
    /// A window of its own (`--new-instance`, no files given, the running
    /// window could not be reached, no settings folder).
    Alone,
}

/// The running window's hold on the place later starts look for.
pub struct Primary {
    _lock: File,
    /// The window to wake when files arrive (set once it exists).
    pub wake: Arc<OnceLock<egui::Context>>,
    stop: Arc<AtomicBool>,
    /// Set when this start gives up on its window: later starts are told
    /// no and open a window of their own (#570).
    pub decline: Arc<AtomicBool>,
    port: u16,
    file: PathBuf,
}

impl Drop for Primary {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Wake the listening thread so that it sees the stop.
        let _ = TcpStream::connect_timeout(
            &([127, 0, 0, 1], self.port).into(),
            Duration::from_millis(200),
        );
        let _ = std::fs::remove_file(&self.file);
    }
}

/// The files of a start's arguments (every one not starting with `--`),
/// absolute, so that another process finds them.
pub fn file_args(args: &[String]) -> Vec<PathBuf> {
    args.iter()
        .filter(|a| !a.starts_with("--"))
        .map(|a| {
            let p = PathBuf::from(a);
            std::fs::canonicalize(&p)
                .or_else(|_| std::path::absolute(&p))
                .unwrap_or(p)
        })
        .collect()
}

/// A start with these arguments hands its files to a running window: not
/// with `--new-instance` and not the starts that open no window or change
/// the settings.
pub fn hands_over(args: &[String]) -> bool {
    !args.iter().any(|a| {
        matches!(
            a.as_str(),
            "--new-instance" | "--mcp" | "--mcp-window" | "--reset-settings"
        )
    })
}

/// [`claim_with`] as before the option: a start without files opens a
/// window of its own.
#[cfg(test)]
pub fn claim(dir: Option<&Path>, files: &[PathBuf], inbox: Sender<Vec<PathBuf>>) -> Claim {
    claim_with(dir, files, inbox, false)
}

/// Become the first start in `dir` (the settings folder), or hand `files`
/// to the window that is (waiting up to three seconds for one just
/// starting). Files that arrive later go to `inbox`. With `one_window`
/// (Options > General, only one TraceDraw at a time, #5188) a start
/// without files goes to the running window too: it comes to the front
/// and this start ends.
pub fn claim_with(
    dir: Option<&Path>,
    files: &[PathBuf],
    inbox: Sender<Vec<PathBuf>>,
    one_window: bool,
) -> Claim {
    let Some(dir) = dir else {
        return Claim::Alone;
    };
    if std::fs::create_dir_all(dir).is_err() {
        return Claim::Alone;
    }
    let Ok(lock) = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(LOCK_FILE))
    else {
        return Claim::Alone;
    };
    match lock.try_lock() {
        Ok(()) => match listen(dir, lock, inbox) {
            Ok(p) => Claim::Primary(p),
            Err(e) => {
                log::warn!("no single window: {e}");
                Claim::Alone
            }
        },
        Err(std::fs::TryLockError::WouldBlock) => {
            if (!files.is_empty() || one_window) && hand_over(dir, files, Duration::from_secs(3))
            {
                Claim::HandedOver
            } else {
                Claim::Alone
            }
        }
        Err(_) => Claim::Alone,
    }
}

/// Listen on a free port of this computer and name it in `dir`.
fn listen(dir: &Path, lock: File, inbox: Sender<Vec<PathBuf>>) -> std::io::Result<Primary> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    let info = Info {
        port,
        token: crate::mcp_link::new_token(),
        pid: std::process::id(),
    };
    let file = dir.join(INFO_FILE);
    write_private(
        &file,
        &serde_json::to_vec(&info).map_err(std::io::Error::other)?,
    )?;
    let stop = Arc::new(AtomicBool::new(false));
    let decline = Arc::new(AtomicBool::new(false));
    let wake: Arc<OnceLock<egui::Context>> = Arc::new(OnceLock::new());
    let (token, stopped, woken) = (info.token.clone(), stop.clone(), wake.clone());
    let declined = decline.clone();
    std::thread::Builder::new()
        .name("tracedraw-instance".into())
        .spawn(move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::Relaxed) {
                    break;
                }
                if let Ok(stream) = stream {
                    let inbox = (!declined.load(Ordering::Relaxed)).then_some(&inbox);
                    serve(stream, &token, inbox, &woken);
                }
            }
        })?;
    Ok(Primary {
        _lock: lock,
        wake,
        stop,
        decline,
        port,
        file,
    })
}

/// Write `bytes` to `path` readable by this user only, whole or not at all.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp)?;
    f.write_all(bytes)?;
    drop(f);
    // No flush to the disk: the file names a running window and is useless
    // after a power loss anyway, and waiting for the disk here held the
    // window back at every start.
    std::fs::rename(&tmp, path)
}

/// Answer one start: its files go to `inbox` when the token is right; no
/// inbox (the window gave up, #570) answers no.
fn serve(
    stream: TcpStream,
    token: &str,
    inbox: Option<&Sender<Vec<PathBuf>>>,
    wake: &OnceLock<egui::Context>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let Ok(read) = stream.try_clone() else {
        return;
    };
    let mut line = String::new();
    if BufReader::new(read.take(MAX_REQUEST))
        .read_line(&mut line)
        .is_err()
    {
        return;
    }
    let Ok(req) = serde_json::from_str::<Request>(line.trim()) else {
        return;
    };
    if req.token != token {
        return;
    }
    let ok = inbox.is_some_and(|i| i.send(req.files).is_ok());
    if ok {
        if let Some(ctx) = wake.get() {
            ctx.request_repaint();
        }
    }
    let mut out = stream;
    let _ = serde_json::to_writer(&mut out, &Reply { ok });
    let _ = out.write_all(b"\n");
}

/// Send `files` to the window named in `dir`, trying again until `wait`
/// is over (a window may be starting, or `instance.json` left by a crash).
/// True when the window took them.
pub fn hand_over(dir: &Path, files: &[PathBuf], wait: Duration) -> bool {
    let end = Instant::now() + wait;
    loop {
        if let Some(answer) = try_hand_over(dir, files) {
            return answer;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Let the window of process `pid` come to the foreground (#2129). On
/// Windows a program may only bring its window to the front when the user
/// last started or clicked it, or when the program that has this right
/// passes it on: the start made for a double-clicked file has it and the
/// running window does not, so its window stayed minimized or behind the
/// others with only its taskbar button flashing. Nothing to do on the
/// other systems.
#[cfg(windows)]
fn allow_foreground(pid: u32) {
    // SAFETY: the call takes a process id by value and keeps nothing; a
    // process that is gone, or a start without the right, only makes it
    // fail.
    let ok = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid) };
    if ok == 0 {
        log::debug!("the running window was not given the foreground");
    }
}

#[cfg(not(windows))]
fn allow_foreground(_pid: u32) {}

/// One try: `Some(true)` delivered, `Some(false)` declined, `None` the
/// window not reached.
fn try_hand_over(dir: &Path, files: &[PathBuf]) -> Option<bool> {
    try_hand_over_with(dir, files, allow_foreground)
}

/// [`try_hand_over`]; `allow` is told the window's process once it is
/// reached and before it gets the files, so that it may come to the front
/// when it takes them.
fn try_hand_over_with(dir: &Path, files: &[PathBuf], allow: impl FnOnce(u32)) -> Option<bool> {
    let info: Info = serde_json::from_slice(&std::fs::read(dir.join(INFO_FILE)).ok()?).ok()?;
    let mut stream =
        TcpStream::connect_timeout(&([127, 0, 0, 1], info.port).into(), Duration::from_secs(1))
            .ok()?;
    allow(info.pid);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let req = Request {
        token: info.token,
        files: files.to_vec(),
    };
    let mut line = serde_json::to_vec(&req).ok()?;
    line.push(b'\n');
    stream.write_all(&line).ok()?;
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer).ok()?;
    serde_json::from_str::<Reply>(answer.trim())
        .ok()
        .map(|r| r.ok)
}

/// Files the system asked the running window to open (macOS sends them
/// as an event, not on the command line, #646): into the window's inbox,
/// and the window woken to open them (when it exists; the first frame
/// reads the inbox anyway). They are kept too, for a start with another
/// renderer (see [`with_files_opened_by_system`]).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn deliver_opened(
    inbox: &Sender<Vec<PathBuf>>,
    wake: Option<&egui::Context>,
    files: Vec<PathBuf>,
) {
    if files.is_empty() {
        return;
    }
    if let Ok(mut kept) = OPENED_BY_SYSTEM.lock() {
        kept.extend(files.iter().cloned());
    }
    let _ = inbox.send(files);
    if let Some(ctx) = wake {
        ctx.request_repaint();
    }
}

/// The files the system asked this start to open (macOS), which a start
/// with another renderer must open in its stead: they never were on the
/// command line.
static OPENED_BY_SYSTEM: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// `args` with the files the system asked this start to open after them,
/// for a start that takes this one's place (`gpu::restart_with`, the
/// renderer watch): a window that failed to open, or came back black,
/// had them in its inbox only.
pub fn with_files_opened_by_system(args: &[String]) -> Vec<String> {
    let files = OPENED_BY_SYSTEM
        .lock()
        .map(|f| f.clone())
        .unwrap_or_default();
    with_files(args, &files)
}

/// `args` with `files` after them, each once.
fn with_files(args: &[String], files: &[PathBuf]) -> Vec<String> {
    let mut out = args.to_vec();
    for f in files {
        let f = f.to_string_lossy().into_owned();
        if !out.contains(&f) {
            out.push(f);
        }
    }
    out
}

/// The files later starts handed over: the channel they arrive on, and
/// the one they wait on until [`open_handed_over`] opens them.
pub struct Inbox {
    arriving: Receiver<Vec<PathBuf>>,
    waiting: (Sender<Vec<PathBuf>>, Receiver<Vec<PathBuf>>),
    /// Files came in this frame: they are opened from the next one on.
    fresh: bool,
}

impl Inbox {
    pub fn new(arriving: Receiver<Vec<PathBuf>>) -> Self {
        Inbox {
            arriving,
            waiting: std::sync::mpsc::channel(),
            fresh: false,
        }
    }
}

/// Bring the window up for files later starts handed over: restored when
/// it was minimized, focused and its taskbar button lit, before any of
/// them is read. The files wait for [`take_handed_over`] to open them.
///
/// This runs from the app's logic, which the window runs while it is
/// minimized too: a minimized window draws nothing, so it runs no ui at
/// all, and when this ran with the ui the files waited, unread and the
/// window down, until the user restored it from the taskbar (#2129). True
/// when files arrived.
pub fn bring_up_for_handed_over(ctx: &egui::Context, inbox: &mut Inbox) -> bool {
    let mut arrived = false;
    while let Ok(files) = inbox.arriving.try_recv() {
        arrived |= inbox.waiting.0.send(files).is_ok();
    }
    if arrived {
        inbox.fresh = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
            egui::UserAttentionType::Informational,
        ));
    }
    arrived
}

/// Bring the window up for the files later starts handed over
/// ([`bring_up_for_handed_over`]), then open them with
/// [`open_handed_over`]. The window comes up in the frame the files
/// arrive, whatever it shows (a question too: it is what the files wait
/// for), and before the files are read: a large drawing takes a while, and
/// Windows takes the right to come to the front back at the user's next
/// click or key (#2129). The files are opened from the next frame on. True
/// when files arrived or were opened (another frame is wanted).
pub fn take_handed_over(app: &mut App, ctx: &egui::Context, inbox: &mut Inbox) -> bool {
    bring_up_for_handed_over(ctx, inbox);
    if std::mem::take(&mut inbox.fresh) {
        return true;
    }
    open_handed_over(app, ctx, &inbox.waiting.1)
}

/// Open the files later starts handed over, each in a tab of its own (or
/// the tab of a drawing open from it, see `App::open_path`), and bring the
/// window up. Waits while a question or a dialog is up, or the drawings are
/// being closed. True when something was opened.
pub fn open_handed_over(app: &mut App, ctx: &egui::Context, rx: &Receiver<Vec<PathBuf>>) -> bool {
    if app.closing_all || !matches!(app.dialog, crate::ui::dialogs::Dialog::None) {
        return false;
    }
    let mut any = false;
    while let Ok(files) = rx.try_recv() {
        for f in files {
            app.open_path(f);
        }
        any = true;
    }
    if any {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
            egui::UserAttentionType::Informational,
        ));
    }
    any
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tracedraw-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    /// Files are made absolute and flags left out; some flags open a
    /// window of their own.
    #[test]
    fn file_arguments_are_absolute_and_flags_are_skipped() {
        let args: Vec<String> = ["--no-splash", "a.cdr", "--renderer=gl", "/x/b.tdraw"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let files = file_args(&args);
        assert_eq!(files.len(), 2);
        assert!(files.iter().all(|f| f.is_absolute()), "{files:?}");
        assert!(files[0].ends_with("a.cdr"));
        assert!(hands_over(&args));
        for flag in [
            "--new-instance",
            "--mcp",
            "--mcp-window",
            "--reset-settings",
        ] {
            assert!(!hands_over(&[flag.to_string()]), "{flag}");
        }
    }

    /// A start that gave up on its window (its renderer hung, #570) tells
    /// later starts no at once, so they open a window of their own instead
    /// of handing their files to one that never shows.
    #[test]
    fn a_start_without_its_window_declines_files() {
        let dir = temp_dir("instance-decline");
        let (tx, rx) = channel();
        let Claim::Primary(first) = claim(Some(&dir), &[], tx) else {
            panic!("the first start keeps the window");
        };
        first.decline.store(true, Ordering::Relaxed);
        let file = dir.join("a.cdr");
        let (tx2, _rx2) = channel();
        let asked = Instant::now();
        assert!(matches!(
            claim(Some(&dir), std::slice::from_ref(&file), tx2),
            Claim::Alone
        ));
        assert!(asked.elapsed() < Duration::from_secs(2), "no waiting");
        assert!(rx.try_recv().is_err());
        drop(first);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A second start hands its files to the first, which wakes its
    /// window; one with no files opens a window of its own; once the
    /// first is gone, the next start is the first.
    #[test]
    fn a_second_start_hands_its_files_to_the_first() {
        let dir = temp_dir("instance-hand-over");
        let (tx, rx) = channel();
        let Claim::Primary(first) = claim(Some(&dir), &[], tx) else {
            panic!("the first start keeps the window");
        };
        let ctx = egui::Context::default();
        let _ = first.wake.set(ctx.clone());
        let file = dir.join("a.cdr");
        let (tx2, rx2) = channel();
        assert!(matches!(
            claim(Some(&dir), std::slice::from_ref(&file), tx2.clone()),
            Claim::HandedOver
        ));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).ok(),
            Some(vec![file])
        );
        assert!(ctx.has_requested_repaint());
        assert!(matches!(claim(Some(&dir), &[], tx2), Claim::Alone));
        assert!(rx2.try_recv().is_err());
        drop(first);
        assert!(!dir.join(INFO_FILE).exists());
        let (tx3, _rx3) = channel();
        assert!(matches!(claim(Some(&dir), &[], tx3), Claim::Primary(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #5188: with only one TraceDraw allowed (read from the settings
    /// file), a second start without files goes to the running window,
    /// which is woken to come to the front with nothing to open, and
    /// ends; off (no file, or the option unticked) it opens its own.
    #[test]
    fn one_window_only_sends_a_bare_start_to_the_running_window() {
        let dir = temp_dir("instance-one-window");
        assert!(!crate::settings::one_window_only(Some(&dir)));
        std::fs::write(dir.join("settings.json"), r#"{"single_instance":false}"#).expect("write");
        assert!(!crate::settings::one_window_only(Some(&dir)));
        std::fs::write(
            dir.join("settings.json"),
            r#"{"theme":"dark","single_instance":true,"other":1}"#,
        )
        .expect("write");
        let one = crate::settings::one_window_only(Some(&dir));
        assert!(one);
        let (tx, rx) = channel();
        let Claim::Primary(first) = claim_with(Some(&dir), &[], tx, one) else {
            panic!("the first start keeps the window");
        };
        let ctx = egui::Context::default();
        let _ = first.wake.set(ctx.clone());
        let (tx2, _rx2) = channel();
        assert!(matches!(
            claim_with(Some(&dir), &[], tx2.clone(), one),
            Claim::HandedOver
        ));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).ok(), Some(vec![]));
        assert!(ctx.has_requested_repaint());
        // The window comes up for it, with nothing to open.
        let mut inbox = Inbox::new(rx);
        let (tx_back, rx_back) = channel();
        let _ = tx_back.send(Vec::new());
        inbox.arriving = rx_back;
        assert!(bring_up_for_handed_over(&ctx, &mut inbox));
        // Off: a window of its own.
        assert!(matches!(
            claim_with(Some(&dir), &[], tx2, false),
            Claim::Alone
        ));
        drop(first);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An `instance.json` left by a crash (nobody holds the lock) is not
    /// in the way: the start becomes the first and names its own port.
    #[test]
    fn a_crash_leaves_nothing_in_the_way() {
        let dir = temp_dir("instance-crash");
        let dead = TcpListener::bind(("127.0.0.1", 0)).expect("port");
        let port = dead.local_addr().expect("addr").port();
        drop(dead);
        let stale = Info {
            port,
            token: "old".into(),
            pid: 1,
        };
        std::fs::write(
            dir.join(INFO_FILE),
            serde_json::to_vec(&stale).expect("json"),
        )
        .expect("write");
        let (tx, _rx) = channel();
        let Claim::Primary(p) = claim(Some(&dir), &[dir.join("x.cdr")], tx) else {
            panic!("the first start");
        };
        let info: Info = serde_json::from_slice(&std::fs::read(dir.join(INFO_FILE)).expect("info"))
            .expect("json");
        assert_eq!(info.port, p.port);
        assert_ne!(info.token, "old");
        drop(p);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A wrong token or garbage reaches nothing.
    #[test]
    fn strangers_are_refused() {
        let dir = temp_dir("instance-strangers");
        let (tx, rx) = channel();
        let Claim::Primary(p) = claim(Some(&dir), &[], tx) else {
            panic!("the first start");
        };
        for line in [
            b"{\"token\":\"nope\",\"files\":[\"/etc/passwd\"]}\n".to_vec(),
            b"garbage\n".to_vec(),
        ] {
            let mut s = TcpStream::connect(("127.0.0.1", p.port)).expect("connect");
            s.write_all(&line).expect("write");
            let mut answer = String::new();
            let _ = BufReader::new(s).read_line(&mut answer);
            assert!(!answer.contains("true"), "{answer}");
        }
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        drop(p);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Starts at the same time make one window; the others' files reach it.
    #[test]
    fn starts_at_the_same_time_make_one_window() {
        let dir = temp_dir("instance-together");
        let (tx, rx) = channel();
        let handles: Vec<_> = (0..4)
            .map(|i| {
                let (dir, tx) = (dir.clone(), tx.clone());
                std::thread::spawn(move || {
                    match claim(Some(&dir), &[dir.join(format!("f{i}.cdr"))], tx) {
                        Claim::Primary(p) => Some(p),
                        Claim::HandedOver => None,
                        Claim::Alone => panic!("start {i} found no window"),
                    }
                })
            })
            .collect();
        let firsts: Vec<Primary> = handles
            .into_iter()
            .filter_map(|h| h.join().expect("thread"))
            .collect();
        assert_eq!(firsts.len(), 1);
        let mut got = 0;
        while got < 3 {
            got += rx
                .recv_timeout(Duration::from_secs(3))
                .expect("files")
                .len();
        }
        drop(firsts);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Files macOS asks the window to open (#646) go to its inbox, and a
    /// start that takes the place (another renderer) gets them on its
    /// command line, each once, after the arguments it had.
    #[test]
    fn files_the_system_opens_reach_the_inbox_and_a_restart() {
        let (tx, rx) = channel();
        deliver_opened(&tx, None, Vec::new());
        assert!(rx.try_recv().is_err());
        let files = vec![PathBuf::from("/Users/a/b c.cdr"), PathBuf::from("/x.tdraw")];
        deliver_opened(&tx, None, files.clone());
        assert_eq!(rx.try_recv().ok(), Some(files.clone()));
        let args: Vec<String> = vec!["--no-splash".into(), "/x.tdraw".into()];
        assert_eq!(
            with_files(&args, &files),
            ["--no-splash", "/x.tdraw", "/Users/a/b c.cdr"]
        );
        let again = with_files_opened_by_system(&args);
        assert!(again.iter().any(|a| a == "/Users/a/b c.cdr"));
        assert_eq!(again.iter().filter(|a| *a == "/x.tdraw").count(), 1);
        assert_eq!(
            file_args(&again),
            [PathBuf::from("/x.tdraw"), PathBuf::from("/Users/a/b c.cdr")]
        );
    }

    /// The start that hands its files over lets the running window come
    /// to the front (#2129): the window's process, as `instance.json`
    /// names it, is given the right once the window is reached and before
    /// it gets the files; a window that cannot be reached is given
    /// nothing.
    #[test]
    fn the_start_lets_the_window_come_to_the_front_before_it_sends_the_files() {
        let dir = temp_dir("instance-foreground");
        let (tx, rx) = channel();
        let Claim::Primary(first) = claim(Some(&dir), &[], tx) else {
            panic!("the first start keeps the window");
        };
        let file = dir.join("a.tdraw");
        let mut allowed = None;
        let sent = try_hand_over_with(&dir, std::slice::from_ref(&file), |pid| {
            // Nothing reached the window yet.
            allowed = Some((pid, rx.try_recv().is_err()));
        });
        assert_eq!(sent, Some(true));
        assert_eq!(allowed, Some((std::process::id(), true)));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).ok(),
            Some(vec![file.clone()])
        );
        drop(first);
        // No window: nobody is given the right.
        let mut asked = false;
        assert_eq!(
            try_hand_over_with(&dir, &[file], |_| asked = true),
            None,
            "no window"
        );
        assert!(!asked);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The viewport commands `ctx` was sent since its last frame.
    fn sent_commands(ctx: &egui::Context) -> Vec<egui::ViewportCommand> {
        let mut out = ctx.run_ui(Default::default(), |_| {});
        out.textures_delta.clear();
        out.viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.commands.clone())
            .unwrap_or_default()
    }

    /// The window comes up in the frame the files arrive, restored from
    /// the taskbar and focused, before any of them is read and even while
    /// a question is up (#2129); the files open in the frames after it.
    #[test]
    fn the_window_comes_up_when_the_files_arrive_and_before_they_are_read() {
        let dir = temp_dir("instance-raise");
        let path = dir.join("art.tdraw");
        let doc =
            tracedraw_core::Document::new("Art", tracedraw_core::geometry::Size::new(50.0, 50.0));
        std::fs::write(&path, doc.to_json().expect("json")).expect("write");
        let mut app = App::headless();
        let ctx = egui::Context::default();
        let _ = sent_commands(&ctx);
        let tabs = app.docs.len();
        let (tx, rx) = channel();
        let mut inbox = Inbox::new(rx);
        // Nothing came: nothing is asked of the window.
        assert!(!take_handed_over(&mut app, &ctx, &mut inbox));
        assert!(sent_commands(&ctx).is_empty());
        // The files arrive while a question is up.
        app.dialog = crate::ui::dialogs::Dialog::ConfirmResetSettings;
        tx.send(vec![path.clone()]).expect("send");
        assert!(take_handed_over(&mut app, &ctx, &mut inbox));
        assert_eq!(app.docs.len(), tabs, "not read yet");
        let sent = sent_commands(&ctx);
        let restore = sent
            .iter()
            .position(|c| *c == egui::ViewportCommand::Minimized(false))
            .expect("restored when minimized");
        let focus = sent
            .iter()
            .position(|c| *c == egui::ViewportCommand::Focus)
            .expect("brought to the front");
        assert!(restore < focus, "restored first: {sent:?}");
        // The question keeps the file waiting; the window is not asked
        // to come up over and over.
        assert!(!take_handed_over(&mut app, &ctx, &mut inbox));
        assert_eq!(app.docs.len(), tabs);
        assert!(sent_commands(&ctx).is_empty());
        // The question answered: the file opens.
        app.dialog = crate::ui::dialogs::Dialog::None;
        assert!(take_handed_over(&mut app, &ctx, &mut inbox));
        assert_eq!(app.docs.len(), tabs + 1);
        assert_eq!(app.file.as_deref(), Some(path.as_path()));
        assert!(
            !take_handed_over(&mut app, &ctx, &mut inbox),
            "nothing more"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A minimized window runs the app's logic and no ui: the files that
    /// arrive while it is down bring it up from there, and open once it
    /// is drawn again (#2129, still down on 0.44.0).
    #[test]
    fn a_minimized_window_comes_up_for_the_files_from_its_logic() {
        let dir = temp_dir("instance-minimized");
        let path = dir.join("art.tdraw");
        let doc =
            tracedraw_core::Document::new("Art", tracedraw_core::geometry::Size::new(50.0, 50.0));
        std::fs::write(&path, doc.to_json().expect("json")).expect("write");
        let mut app = App::headless();
        let ctx = egui::Context::default();
        let _ = sent_commands(&ctx);
        let tabs = app.docs.len();
        let (tx, rx) = channel();
        let mut inbox = Inbox::new(rx);
        let down = egui::RawInput::default();
        let logic = |ctx: &egui::Context, inbox: &mut Inbox| {
            let mut arrived = false;
            let out = ctx.run_logic(&down, |ctx| {
                arrived = bring_up_for_handed_over(ctx, inbox);
            });
            let sent = out
                .viewport_commands
                .get(&egui::ViewportId::ROOT)
                .cloned()
                .unwrap_or_default();
            (arrived, sent)
        };
        // Nothing came: the window is left down.
        let (arrived, sent) = logic(&ctx, &mut inbox);
        assert!(!arrived);
        assert!(sent.is_empty(), "{sent:?}");
        // The files arrive: the window is restored and brought forward
        // with no ui pass.
        tx.send(vec![path.clone()]).expect("send");
        let (arrived, sent) = logic(&ctx, &mut inbox);
        assert!(arrived);
        let restore = sent
            .iter()
            .position(|c| *c == egui::ViewportCommand::Minimized(false))
            .expect("restored");
        let focus = sent
            .iter()
            .position(|c| *c == egui::ViewportCommand::Focus)
            .expect("brought to the front");
        assert!(restore < focus, "{sent:?}");
        assert_eq!(app.docs.len(), tabs, "not read while down");
        // Drawn again: the first frame shows the window, the next opens
        // the file, and the window is not asked to come up twice for it.
        assert!(take_handed_over(&mut app, &ctx, &mut inbox));
        assert_eq!(app.docs.len(), tabs);
        assert!(take_handed_over(&mut app, &ctx, &mut inbox));
        assert_eq!(app.docs.len(), tabs + 1);
        assert_eq!(app.file.as_deref(), Some(path.as_path()));
        let (arrived, _) = logic(&ctx, &mut inbox);
        assert!(!arrived);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A handed-over file opens in a tab of its own once no dialog is up.
    #[test]
    fn a_handed_over_file_opens_in_a_tab_once_no_question_is_up() {
        let dir = temp_dir("instance-open");
        let path = dir.join("art.tdraw");
        let doc =
            tracedraw_core::Document::new("Art", tracedraw_core::geometry::Size::new(50.0, 50.0));
        std::fs::write(&path, doc.to_json().expect("json")).expect("write");
        let mut app = App::headless();
        let ctx = egui::Context::default();
        let tabs = app.docs.len();
        let (tx, rx) = channel();
        tx.send(vec![path.clone()]).expect("send");
        app.dialog = crate::ui::dialogs::Dialog::ConfirmResetSettings;
        assert!(
            !open_handed_over(&mut app, &ctx, &rx),
            "waits for the question"
        );
        app.dialog = crate::ui::dialogs::Dialog::None;
        assert!(open_handed_over(&mut app, &ctx, &rx));
        assert_eq!(app.docs.len(), tabs + 1);
        assert_eq!(app.file.as_deref(), Some(path.as_path()));
        assert!(!open_handed_over(&mut app, &ctx, &rx), "nothing more");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The Linux launcher gives every file selected to one start.
    #[test]
    fn the_linux_launcher_starts_once_for_several_files() {
        let desktop = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/linux/tracedraw.desktop"),
        )
        .expect("desktop file");
        assert!(desktop.contains("Exec=tracedraw %F"), "{desktop}");
    }
}
