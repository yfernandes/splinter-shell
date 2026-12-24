//! `screen.capture`, `screen.captured` and `screen.capture_failed`, through `libwayshot`.
//! Spec: `docs/services.md` -> screencopy.
//!
//! `libwayshot` opens a Wayland connection of its own and blocks on it, and a full-output PNG is
//! slow to encode, so none of that may run on the main thread. A command is therefore planned
//! here ([`plan`], plain functions), answered at once with a `request_id`, and handed to a
//! worker thread. The worker connects, captures, crops, encodes and writes the file, then sends
//! the outcome back through a calloop channel, which wakes the loop; [`Screencopy::pump`]
//! publishes it. Nothing polls.
//!
//! Differences from zig-shell, which captured only whole outputs:
//!
//! - an absent `monitor_id` means the first output by id (zig took slot 0, the first output it
//!   heard of); an unknown id is refused instead of being a silent "capture failed to start";
//! - `region` crops a part of the output, in logical pixels from its corner. It must lie inside
//!   the output; an empty or overflowing region is refused;
//! - an absent `path` becomes `$XDG_RUNTIME_DIR/splinter/captures/capture-<ms>-<id>.png` (a
//!   private directory) instead of the shared, fixed `/tmp/zig-shell-capture.png`;
//! - an existing file is never replaced (zig overwrote it): the capture fails instead;
//! - at most [`MAX_ACTIVE`] captures run at once (zig allowed 8); a further one is refused
//!   rather than queued, since each holds full-size buffers.
//!
//! The image is the output's native resolution (physical pixels, rotated upright). A region is
//! cut from it with its logical edges multiplied by physical/logical size and rounded, so on a
//! scale 1.5 output a 100x100 region at (0,0) is 150x150 pixels, and neighbouring regions never
//! overlap or leave a gap.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel as mpsc_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use calloop::LoopHandle;
use calloop::channel::{Channel, Event, Sender, channel};
use image::{DynamicImage, ImageEncoder, codecs::png::PngEncoder};
use rustix::fs::{Mode, OFlags};
use serde_json::Value;
use smithay_client_toolkit::reexports::client::{QueueHandle, globals::GlobalList};
use splinter_ipc::broker::Broker;
use splinter_ipc::schema::SchemaError;
use splinter_ipc::schema::screen::{
    ScreenCaptureArgs, ScreenCaptureFailed, ScreenCaptureReply, ScreenCaptured, ScreenRegion,
};
use splinter_ipc::schema::shell::{MonitorInfo, MonitorList};

use super::{Queue, register_queued};
use crate::app::App;

const CAPTURED: &str = "screen.captured";
const FAILED: &str = "screen.capture_failed";

/// Captures that may run at once. Each holds the compositor's buffer, a converted copy and the
/// encoder's output, a few hundred MiB on a large output, and the caller can wait for the first
/// one before asking again, so there is no queue behind this.
pub(crate) const MAX_ACTIVE: usize = 2;

/// How long a capture may take from start to file. Hyprland answers a frame in tens of
/// milliseconds, so a longer wait means the compositor will not finish it: the output is off
/// (DPMS), it went away mid-capture, or the compositor is stuck. A large output being encoded
/// takes about a second, so this leaves room without leaving a caller waiting for ever.
pub(crate) const CAPTURE_LIMIT: Duration = Duration::from_secs(15);

/// Captures that timed out and whose threads are still blocked. Each still holds the buffers it
/// had, so past this many new captures are refused until some of them end.
pub(crate) const MAX_ABANDONED: usize = 2;

/// Everything a capture needs, decided on the main thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Job {
    /// The output's connector name, the key that is the same on `libwayshot`'s connection.
    connector: String,
    /// The output's logical size, which `region` was checked against.
    logical: (u32, u32),
    region: Option<ScreenRegion>,
    cursor: bool,
    path: PathBuf,
}

/// The environment [`resolve_path`] reads, passed in so tests don't touch the real one.
#[derive(Debug, Clone, Default)]
pub(crate) struct PathEnv {
    pub runtime_dir: Option<PathBuf>,
    pub home: Option<PathBuf>,
}

impl PathEnv {
    fn from_env() -> Self {
        let absolute = |name| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        Self {
            runtime_dir: absolute("XDG_RUNTIME_DIR"),
            home: absolute("HOME"),
        }
    }
}

/// The output `monitor_id` names: the one with that id, or the lowest id when absent.
pub(crate) fn pick_monitor(
    monitors: &[MonitorInfo],
    monitor_id: Option<u32>,
) -> Result<&MonitorInfo, String> {
    match monitor_id {
        Some(id) => monitors
            .iter()
            .find(|monitor| monitor.id == id)
            .ok_or_else(|| format!("no output with id {id}")),
        None => monitors
            .iter()
            .min_by_key(|monitor| monitor.id)
            .ok_or_else(|| "no output is connected".to_owned()),
    }
}

/// Check `region` against an output of `logical` size.
pub(crate) fn check_region(region: &ScreenRegion, logical: (u32, u32)) -> Result<(), String> {
    if region.width == 0 || region.height == 0 {
        return Err("the region is empty".to_owned());
    }
    let right = u64::from(region.x) + u64::from(region.width);
    let bottom = u64::from(region.y) + u64::from(region.height);
    if right > u64::from(logical.0) || bottom > u64::from(logical.1) {
        return Err(format!(
            "the region reaches outside the output, which is {}x{} logical pixels",
            logical.0, logical.1
        ));
    }
    Ok(())
}

/// The pixels of an `image`-sized capture that `region` covers, as `(x, y, width, height)`.
/// `logical` is the output's logical size. Each edge is scaled and rounded on its own, so
/// regions that touch in logical space touch in pixels too, and the result is never empty.
pub(crate) fn crop_rect(
    region: &ScreenRegion,
    logical: (u32, u32),
    image: (u32, u32),
) -> Result<(u32, u32, u32, u32), String> {
    check_region(region, logical)?;
    let edge = |logical_pos: u32, logical_len: u32, pixels: u32| -> u32 {
        // Rounded integer division of pos * pixels / len.
        let scaled = u64::from(logical_pos) * u64::from(pixels);
        let len = u64::from(logical_len);
        u32::try_from((scaled * 2 + len) / (len * 2)).unwrap_or(pixels)
    };
    let x0 = edge(region.x, logical.0, image.0).min(image.0.saturating_sub(1));
    let y0 = edge(region.y, logical.1, image.1).min(image.1.saturating_sub(1));
    let x1 = edge(region.x + region.width, logical.0, image.0).clamp(x0 + 1, image.0.max(x0 + 1));
    let y1 = edge(region.y + region.height, logical.1, image.1).clamp(y0 + 1, image.1.max(y0 + 1));
    Ok((x0, y0, x1 - x0, y1 - y0))
}

/// Where the file goes. `~` and `~/...` mean the home directory; any other path has to be
/// absolute, since the shell's working directory is nothing a caller can know.
pub(crate) fn resolve_path(
    requested: Option<&str>,
    env: &PathEnv,
    id: u32,
    now_ms: i64,
) -> Result<PathBuf, String> {
    let Some(requested) = requested else {
        let runtime = env
            .runtime_dir
            .as_ref()
            .ok_or("no XDG_RUNTIME_DIR to put the file in; pass a path")?;
        return Ok(runtime
            .join("splinter")
            .join("captures")
            .join(format!("capture-{now_ms}-{id}.png")));
    };
    if requested.is_empty() || requested.contains('\0') {
        return Err("the path is empty or has a NUL byte".to_owned());
    }
    if requested == "~" {
        return Err("the path has no file name".to_owned());
    }
    let path = if requested.starts_with("~/") {
        let home = env
            .home
            .as_ref()
            .ok_or("the path needs ~ but HOME is not set")?;
        home.join(requested.trim_start_matches('~').trim_start_matches('/'))
    } else {
        PathBuf::from(requested)
    };
    if !path.is_absolute() {
        return Err("the path must be absolute or start with ~/".to_owned());
    }
    // A directory, or `/x/..`, has no file name to write.
    match path.file_name() {
        Some(_) if !requested.ends_with('/') => Ok(path),
        _ => Err("the path has no file name".to_owned()),
    }
}

/// Turn a command into a [`Job`], or the reason it can't start. `active` is how many captures
/// are running now.
pub(crate) fn plan(
    args: &ScreenCaptureArgs,
    monitors: &[MonitorInfo],
    env: &PathEnv,
    active: usize,
    abandoned: usize,
    id: u32,
    now_ms: i64,
) -> Result<Job, String> {
    if abandoned >= MAX_ABANDONED {
        return Err(format!(
            "{abandoned} earlier captures are stuck waiting for the compositor (is an output off?); try again later"
        ));
    }
    if active >= MAX_ACTIVE {
        return Err(format!(
            "{active} captures are already running (at most {MAX_ACTIVE}); try again when one is done"
        ));
    }
    let monitor = pick_monitor(monitors, args.monitor_id)?;
    let logical = (monitor.width, monitor.height);
    if logical.0 == 0 || logical.1 == 0 {
        return Err("the output's size is not known yet".to_owned());
    }
    if let Some(region) = &args.region {
        check_region(region, logical)?;
    }
    Ok(Job {
        connector: monitor.connector.clone(),
        logical,
        region: args.region,
        cursor: args.cursor.unwrap_or(false),
        path: resolve_path(args.path.as_deref(), env, id, now_ms)?,
    })
}

// ---------------------------------------------------------------------------------------------
// The file
// ---------------------------------------------------------------------------------------------

/// Make the directory of `path` (private, if it has to be created) and refuse a `path` that
/// already exists, as a file, a link or anything else. The check repeats, atomically, in
/// [`write_png`]; this one lets the capture fail before it costs anything.
fn prepare(path: &Path) -> Result<(), String> {
    let dir = path.parent().ok_or("the path has no directory")?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| format!("creating {}: {e}", dir.display()))?;
    match fs::symlink_metadata(path) {
        Ok(_) => Err(format!("{} already exists", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("looking at {}: {e}", path.display())),
    }
}

/// Removes a half-written file on every way out that didn't [`keep`](Self::keep) it.
struct Partial(Option<PathBuf>);

impl Partial {
    fn keep(&mut self) {
        self.0 = None;
    }
}

impl Drop for Partial {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = fs::remove_file(path);
        }
    }
}

static PARTS: AtomicU32 = AtomicU32::new(0);

/// Write `image` as a PNG at `path`, which must not exist, so that nobody sees half an image
/// and nothing is replaced. The bytes go to a private (0600) file with no name (`O_TMPFILE`),
/// which is linked into place when complete: a crash or a shutdown in between leaves nothing
/// behind, and the link fails if anything, even a dangling symlink, is already at `path`.
/// Where the file system has no unnamed files, a hidden file next to `path` stands in.
fn write_png(image: &DynamicImage, path: &Path, claim: &Claim) -> Result<(), String> {
    write_png_with(image, path, true, claim)
}

fn write_png_with(
    image: &DynamicImage,
    path: &Path,
    unnamed: bool,
    claim: &Claim,
) -> Result<(), String> {
    let dir = path.parent().ok_or("the path has no directory")?;
    let exists = |e: std::io::Error| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            format!("{} already exists", path.display())
        } else {
            format!("creating {}: {e}", path.display())
        }
    };
    if unnamed && let Ok(fd) = open_unnamed(dir) {
        let proc_path = format!("/proc/self/fd/{}", fd.as_raw_fd());
        let file = File::from(fd);
        encode(image, &file).map_err(|e| format!("writing {}: {e}", path.display()))?;
        claim.take()?;
        // The proc link is how an unnamed file is given a name, and it follows the link.
        return rustix::fs::linkat(
            rustix::fs::CWD,
            proc_path.as_str(),
            rustix::fs::CWD,
            path,
            rustix::fs::AtFlags::SYMLINK_FOLLOW,
        )
        .map_err(|e| exists(e.into()));
    }
    let part = dir.join(format!(
        ".splinter-capture-{}-{}.part",
        std::process::id(),
        PARTS.fetch_add(1, Ordering::Relaxed)
    ));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&part)
        .map_err(|e| format!("creating {}: {e}", part.display()))?;
    let mut partial = Partial(Some(part.clone()));
    encode(image, &file).map_err(|e| format!("writing {}: {e}", part.display()))?;
    claim.take()?;
    fs::hard_link(&part, path).map_err(exists)?;
    // The link is the file now; the part name goes either way.
    partial.keep();
    let _ = fs::remove_file(&part);
    Ok(())
}

/// A private file in `dir` that has no name yet.
fn open_unnamed(dir: &Path) -> rustix::io::Result<OwnedFd> {
    rustix::fs::open(
        dir,
        OFlags::TMPFILE | OFlags::WRONLY | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o600),
    )
}

fn encode(image: &DynamicImage, file: &File) -> Result<(), String> {
    let mut out = BufWriter::new(file);
    PngEncoder::new(&mut out)
        .write_image(
            image.as_bytes(),
            image.width(),
            image.height(),
            image.color().into(),
        )
        .map_err(|e| e.to_string())?;
    out.flush().map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------------------------
// The worker
// ---------------------------------------------------------------------------------------------

/// What a worker reports.
#[derive(Debug)]
pub(crate) struct Done {
    id: u32,
    result: Result<PathBuf, String>,
}

/// Run `work`, turning a panic into a failure, so every capture ends in exactly one report.
fn guarded(work: impl FnOnce() -> Result<PathBuf, String>) -> Result<PathBuf, String> {
    match catch_unwind(AssertUnwindSafe(work)) {
        Ok(result) => result,
        Err(_) => Err("the capture thread crashed".to_owned()),
    }
}

/// Where one capture stands between its worker and the thread that waits for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Running,
    /// The capture is about to put its file in place; the wait can no longer give up.
    Claimed,
    /// The wait gave up and reported a failure; the capture must not put a file anywhere.
    Cancelled,
    /// The capture's thread is over.
    Done,
}

/// The one state both sides claim from, so a late capture and a timeout can't both win.
#[derive(Debug)]
pub(crate) struct Claim(Mutex<Phase>);

/// Threads that were given up on and have not ended yet.
static ABANDONED: AtomicUsize = AtomicUsize::new(0);

impl Claim {
    fn new() -> Self {
        Self(Mutex::new(Phase::Running))
    }

    fn phase(&self) -> std::sync::MutexGuard<'_, Phase> {
        // Nothing here panics while it holds the lock; a poisoned one is still valid data.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Called by the capture right before its file would appear. Fails if the wait already
    /// gave up, in which case nothing may be written.
    fn take(&self) -> Result<(), String> {
        let mut phase = self.phase();
        if *phase == Phase::Cancelled {
            return Err("the capture finished after it was given up on".to_owned());
        }
        *phase = Phase::Claimed;
        Ok(())
    }

    /// Called by the wait at the limit. `true` if the capture is now cancelled, `false` if it
    /// is already putting its file in place (or is over) and its result is due.
    fn cancel(&self) -> bool {
        let mut phase = self.phase();
        if *phase != Phase::Running {
            return false;
        }
        *phase = Phase::Cancelled;
        ABANDONED.fetch_add(1, Ordering::SeqCst);
        true
    }

    /// The capture's thread ends: it stops counting as abandoned.
    fn finish(&self) {
        let mut phase = self.phase();
        if *phase == Phase::Cancelled {
            ABANDONED.fetch_sub(1, Ordering::SeqCst);
        }
        *phase = Phase::Done;
    }
}

/// Run `work` on a thread of its own and wait at most `limit` for it, so that every capture
/// ends in one report. After the limit the thread is left to finish by itself (nothing can stop
/// a thread blocked in the compositor's socket); it is cancelled first, so it can't write the
/// file afterwards, and it counts in [`ABANDONED`] until it ends. The thread is the only thing
/// running while it waits: there is no timer.
fn run_limited(
    limit: Duration,
    work: impl FnOnce(&Claim) -> Result<PathBuf, String> + Send + 'static,
) -> Result<PathBuf, String> {
    let claim = Arc::new(Claim::new());
    let (sender, receiver) = mpsc_channel();
    let inner = claim.clone();
    let spawned = std::thread::Builder::new()
        .name("screencopy-capture".to_owned())
        .spawn(move || {
            let result = guarded(|| work(&inner));
            let _ = sender.send(result);
            inner.finish();
        });
    if let Err(e) = spawned {
        return Err(format!("starting the capture thread: {e}"));
    }
    match receiver.recv_timeout(limit) {
        Ok(result) => result,
        Err(RecvTimeoutError::Timeout) => {
            if claim.cancel() {
                Err(format!(
                    "the compositor did not deliver the image within {} seconds (is the output off?)",
                    limit.as_secs()
                ))
            } else {
                // The capture has claimed the file: one link call is left, and it ends soon.
                receiver
                    .recv()
                    .unwrap_or_else(|_| Err("the capture thread crashed".to_owned()))
            }
        }
        Err(RecvTimeoutError::Disconnected) => Err("the capture thread crashed".to_owned()),
    }
}

/// The capture itself, on a worker thread: its own connection, the output by connector name,
/// then crop and write.
fn capture(job: &Job, claim: &Claim) -> Result<PathBuf, String> {
    prepare(&job.path)?;
    let wayshot = libwayshot::WayshotConnection::new()
        .map_err(|e| format!("connecting to the compositor for the capture: {e}"))?;
    let output = wayshot
        .get_all_outputs()
        .iter()
        .find(|output| output.name == job.connector)
        .ok_or_else(|| format!("output {} is gone", job.connector))?;
    let mut image = wayshot
        .screenshot_single_output(output, job.cursor)
        .map_err(|e| format!("the compositor refused the capture: {e}"))?;
    if let Some(region) = &job.region {
        let (x, y, width, height) =
            crop_rect(region, job.logical, (image.width(), image.height()))?;
        image = image.crop_imm(x, y, width, height);
    }
    write_png(&image, &job.path, claim)?;
    Ok(job.path.clone())
}

// ---------------------------------------------------------------------------------------------
// Glue
// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
enum Command {
    Capture(ScreenCaptureArgs),
}

/// The protocol's state in the [`App`].
pub(crate) struct Screencopy {
    /// Whether the compositor has a protocol `libwayshot` can capture with.
    available: bool,
    queue: Queue<Command>,
    /// Reports from the workers, put here by the channel's source.
    done: Rc<RefCell<VecDeque<Done>>>,
    sender: Sender<Done>,
    /// Until [`attach`](Self::attach) hands it to the loop.
    receiver: Option<Channel<Done>>,
    active: usize,
    next_id: u32,
    env: PathEnv,
}

impl Screencopy {
    pub fn bind(globals: &GlobalList, _qh: &QueueHandle<App>) -> Self {
        // wlr-screencopy at version 3 (what libwayshot binds), or ext-image-copy-capture.
        let available = globals.contents().with_list(|list| {
            list.iter().any(|global| {
                (global.interface == "zwlr_screencopy_manager_v1" && global.version >= 3)
                    || global.interface == "ext_image_copy_capture_manager_v1"
            })
        });
        if !available {
            tracing::info!(
                "no screen capture (zwlr_screencopy_manager_v1 v3 or ext_image_copy_capture_manager_v1)"
            );
        }
        let (sender, receiver) = channel();
        Self {
            available,
            queue: Queue::default(),
            done: Rc::default(),
            sender,
            receiver: Some(receiver),
            active: 0,
            next_id: 1,
            env: PathEnv::from_env(),
        }
    }

    pub fn register(&self, broker: &mut Broker) -> Result<(), SchemaError> {
        register_queued(broker, &self.queue, "screen.capture", Command::Capture)
    }

    /// Let the worker reports wake `handle`'s loop. Called once, after the [`App`] exists.
    pub fn attach(&mut self, handle: &LoopHandle<'static, App>) -> Result<(), String> {
        let Some(receiver) = self.receiver.take() else {
            return Ok(());
        };
        let done = self.done.clone();
        handle
            .insert_source(receiver, move |event, _, _| {
                if let Event::Msg(report) = event {
                    done.borrow_mut().push_back(report);
                }
            })
            .map(|_| ())
            .map_err(|e| format!("listening for screen captures: {e}"))
    }

    /// Start the queued captures, answering each, and publish the ones that finished. `monitors`
    /// is asked for only when a command needs it.
    pub fn pump(&mut self, broker: &mut Broker, monitors: &impl Fn() -> MonitorList) -> bool {
        let mut did = false;
        loop {
            let next = self.queue.borrow_mut().pop_front();
            let Some((request, Command::Capture(args))) = next else {
                break;
            };
            did = true;
            let reply = match self.start(&args, &monitors().monitors) {
                Ok(id) => ScreenCaptureReply {
                    ok: true,
                    request_id: Some(id),
                    error: None,
                },
                Err(error) => ScreenCaptureReply {
                    ok: false,
                    request_id: None,
                    error: Some(error),
                },
            };
            broker.complete(
                request,
                Ok(serde_json::to_value(reply).expect("a reply is plain data")),
            );
        }
        // After the replies: a report is always for an earlier turn, but the order is explicit.
        loop {
            let next = self.done.borrow_mut().pop_front();
            let Some(report) = next else {
                break;
            };
            did = true;
            self.active = self.active.saturating_sub(1);
            publish_done(broker, report);
        }
        did
    }

    /// Plan the capture and give it to a thread. Returns its `request_id`.
    fn start(&mut self, args: &ScreenCaptureArgs, monitors: &[MonitorInfo]) -> Result<u32, String> {
        if !self.available {
            return Err("the compositor has no screen capture support".to_owned());
        }
        let id = self.next_id;
        let abandoned = ABANDONED.load(Ordering::SeqCst);
        let job = plan(
            args,
            monitors,
            &self.env,
            self.active,
            abandoned,
            id,
            now_ms(),
        )?;
        let sender = self.sender.clone();
        std::thread::Builder::new()
            .name("screencopy".to_owned())
            .spawn(move || {
                let result = run_limited(CAPTURE_LIMIT, move |claim| capture(&job, claim));
                // The loop is gone at shutdown; nobody is left to tell.
                let _ = sender.send(Done { id, result });
            })
            .map_err(|e| format!("starting the capture thread: {e}"))?;
        // Zero is no id in zig; keep it out after a wrap too.
        self.next_id = self.next_id.checked_add(1).unwrap_or(1);
        self.active += 1;
        Ok(id)
    }
}

/// The channel and payload that tell how `report` ended.
fn outcome(report: Done) -> Result<(&'static str, Value), serde_json::Error> {
    match report.result {
        Ok(path) => Ok((
            CAPTURED,
            serde_json::to_value(ScreenCaptured {
                request_id: report.id,
                path: path.to_string_lossy().into_owned(),
            })?,
        )),
        Err(reason) => {
            tracing::warn!("capture {} failed: {reason}", report.id);
            Ok((
                FAILED,
                serde_json::to_value(ScreenCaptureFailed {
                    request_id: report.id,
                    reason,
                })?,
            ))
        }
    }
}

fn publish_done(broker: &mut Broker, report: Done) {
    match outcome(report) {
        Ok((channel, payload)) => {
            if let Err(err) = broker.publish(channel, payload) {
                tracing::warn!("publishing {channel}: {err}");
            }
        }
        Err(err) => tracing::warn!("encoding a capture report: {err}"),
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_millis()).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use image::{Rgba, RgbaImage};

    use super::*;

    fn monitor(id: u32, connector: &str, width: u32, height: u32) -> MonitorInfo {
        MonitorInfo {
            id,
            connector: connector.to_owned(),
            x: 0,
            y: 0,
            width,
            height,
            scale: 1.0,
        }
    }

    fn region(x: u32, y: u32, width: u32, height: u32) -> ScreenRegion {
        ScreenRegion {
            x,
            y,
            width,
            height,
        }
    }

    fn args() -> ScreenCaptureArgs {
        ScreenCaptureArgs {
            monitor_id: None,
            region: None,
            cursor: None,
            path: Some("/tmp/a.png".to_owned()),
        }
    }

    fn env() -> PathEnv {
        PathEnv {
            runtime_dir: Some("/run/user/1000".into()),
            home: Some("/home/me".into()),
        }
    }

    /// A scratch directory that goes away with the test.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "splinter-screencopy-test-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn picture() -> DynamicImage {
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(4, 3, Rgba([1, 2, 3, 255])))
    }

    #[test]
    fn absent_monitor_is_the_lowest_id() {
        let monitors = [monitor(9, "B", 10, 10), monitor(2, "A", 10, 10)];
        assert_eq!(pick_monitor(&monitors, None).unwrap().connector, "A");
        assert_eq!(pick_monitor(&monitors, Some(9)).unwrap().connector, "B");
    }

    #[test]
    fn unknown_monitor_and_no_monitors_are_refused() {
        let monitors = [monitor(2, "A", 10, 10)];
        assert!(
            pick_monitor(&monitors, Some(3))
                .unwrap_err()
                .contains("id 3")
        );
        assert!(pick_monitor(&[], None).is_err());
    }

    #[test]
    fn region_must_be_non_empty_and_inside() {
        let size = (100, 50);
        assert!(check_region(&region(0, 0, 100, 50), size).is_ok());
        assert!(check_region(&region(99, 49, 1, 1), size).is_ok());
        assert!(check_region(&region(0, 0, 0, 5), size).is_err());
        assert!(check_region(&region(0, 0, 5, 0), size).is_err());
        assert!(check_region(&region(1, 0, 100, 50), size).is_err());
        assert!(check_region(&region(0, 1, 100, 50), size).is_err());
        // The sum must not wrap around.
        assert!(check_region(&region(u32::MAX, 0, 2, 1), size).is_err());
    }

    #[test]
    fn crop_on_scale_one_is_the_region() {
        let rect = crop_rect(&region(10, 20, 30, 40), (100, 100), (100, 100));
        assert_eq!(rect, Ok((10, 20, 30, 40)));
    }

    #[test]
    fn crop_on_scale_two_doubles() {
        let rect = crop_rect(&region(10, 20, 30, 40), (100, 100), (200, 200));
        assert_eq!(rect, Ok((20, 40, 60, 80)));
    }

    #[test]
    fn crop_on_scale_one_and_a_half_rounds_each_edge() {
        // 1280x720 logical, 1920x1080 physical.
        let size = ((1280, 720), (1920, 1080));
        assert_eq!(
            crop_rect(&region(0, 0, 100, 100), size.0, size.1),
            Ok((0, 0, 150, 150))
        );
        // 1 * 1.5 = 1.5 rounds to 2, (1 + 3) * 1.5 = 6: width 4, not the truncated 4.5.
        assert_eq!(
            crop_rect(&region(1, 1, 3, 3), size.0, size.1),
            Ok((2, 2, 4, 4))
        );
        // The whole output is the whole image.
        assert_eq!(
            crop_rect(&region(0, 0, 1280, 720), size.0, size.1),
            Ok((0, 0, 1920, 1080))
        );
    }

    #[test]
    fn neighbouring_regions_meet_without_gap_or_overlap() {
        let size = ((1280, 720), (1920, 1080));
        for split in [1, 3, 101, 641, 1279] {
            let left = crop_rect(&region(0, 0, split, 10), size.0, size.1).unwrap();
            let right = crop_rect(&region(split, 0, 1280 - split, 10), size.0, size.1).unwrap();
            assert_eq!(left.0 + left.2, right.0, "split at {split}");
        }
    }

    #[test]
    fn crop_on_a_rotated_output_uses_the_logical_orientation() {
        // A 90 degree output: 1920x1080 mode, 1080x1920 logical, and the image comes upright,
        // 1080x1920 pixels at scale 1.
        let rect = crop_rect(&region(0, 1800, 1080, 120), (1080, 1920), (1080, 1920));
        assert_eq!(rect, Ok((0, 1800, 1080, 120)));
        // Rotated and scaled: 720x1280 logical at 1.5.
        let rect = crop_rect(&region(0, 640, 720, 640), (720, 1280), (1080, 1920));
        assert_eq!(rect, Ok((0, 960, 1080, 960)));
    }

    #[test]
    fn crop_is_never_empty_even_when_downscaled() {
        // An image smaller than the logical size (scale below one).
        let rect = crop_rect(&region(0, 0, 1, 1), (100, 100), (50, 50)).unwrap();
        assert!(rect.2 >= 1 && rect.3 >= 1);
        let rect = crop_rect(&region(99, 99, 1, 1), (100, 100), (50, 50)).unwrap();
        assert!(rect.0 + rect.2 <= 50 && rect.1 + rect.3 <= 50 && rect.2 >= 1);
    }

    #[test]
    fn crop_refuses_what_check_refuses() {
        assert!(crop_rect(&region(0, 0, 0, 1), (10, 10), (10, 10)).is_err());
        assert!(crop_rect(&region(5, 5, 6, 1), (10, 10), (10, 10)).is_err());
    }

    #[test]
    fn default_path_is_in_the_runtime_dir() {
        let path = resolve_path(None, &env(), 7, 1234).unwrap();
        assert_eq!(
            path,
            PathBuf::from("/run/user/1000/splinter/captures/capture-1234-7.png")
        );
        assert!(resolve_path(None, &PathEnv::default(), 7, 1).is_err());
    }

    #[test]
    fn paths_are_absolute_or_home_relative() {
        let ok = |p| resolve_path(Some(p), &env(), 1, 1);
        assert_eq!(ok("/tmp/a.png").unwrap(), PathBuf::from("/tmp/a.png"));
        assert_eq!(
            ok("~/pics/a.png").unwrap(),
            PathBuf::from("/home/me/pics/a.png")
        );
        assert!(ok("a.png").is_err());
        assert!(ok("./a.png").is_err());
        assert!(ok("~other/a.png").is_err());
        assert!(ok("").is_err());
        assert!(ok("/tmp/dir/").is_err());
        assert!(ok("/").is_err());
        assert!(ok("~").is_err());
        assert!(ok("/tmp/a\0b.png").is_err());
        assert!(resolve_path(Some("~/a.png"), &PathEnv::default(), 1, 1).is_err());
    }

    #[test]
    fn plan_builds_a_job_from_the_args() {
        let monitors = [monitor(4, "DP-1", 1280, 720)];
        let mut a = args();
        a.region = Some(region(1, 2, 3, 4));
        a.cursor = Some(true);
        let job = plan(&a, &monitors, &env(), 0, 0, 1, 1).unwrap();
        assert_eq!(job.connector, "DP-1");
        assert_eq!(job.logical, (1280, 720));
        assert_eq!(job.region, Some(region(1, 2, 3, 4)));
        assert!(job.cursor);
        assert_eq!(job.path, PathBuf::from("/tmp/a.png"));
        assert!(!plan(&args(), &monitors, &env(), 0, 0, 1, 1).unwrap().cursor);
    }

    #[test]
    fn plan_refuses_with_a_reason() {
        let monitors = [monitor(4, "DP-1", 100, 100)];
        let mut bad_id = args();
        bad_id.monitor_id = Some(5);
        let mut bad_region = args();
        bad_region.region = Some(region(90, 0, 20, 5));
        let mut bad_path = args();
        bad_path.path = Some("rel.png".to_owned());
        for bad in [bad_id, bad_region, bad_path] {
            assert!(plan(&bad, &monitors, &env(), 0, 0, 1, 1).is_err());
        }
        let unsized_monitor = [monitor(4, "DP-1", 0, 0)];
        assert!(plan(&args(), &unsized_monitor, &env(), 0, 0, 1, 1).is_err());
    }

    #[test]
    fn plan_limits_concurrent_captures() {
        let monitors = [monitor(4, "DP-1", 100, 100)];
        assert!(plan(&args(), &monitors, &env(), MAX_ACTIVE - 1, 0, 1, 1).is_ok());
        let err = plan(&args(), &monitors, &env(), MAX_ACTIVE, 0, 1, 1).unwrap_err();
        assert!(err.contains("already running"), "{err}");
    }

    #[test]
    fn plan_refuses_while_too_many_threads_are_stuck() {
        let monitors = [monitor(4, "DP-1", 100, 100)];
        assert!(plan(&args(), &monitors, &env(), 0, MAX_ABANDONED - 1, 1, 1).is_ok());
        let err = plan(&args(), &monitors, &env(), 0, MAX_ABANDONED, 1, 1).unwrap_err();
        assert!(err.contains("stuck"), "{err}");
    }

    /// Tests that give up on a thread share the global count, so they take turns.
    static TURNS: Mutex<()> = Mutex::new(());

    const SHORT: Duration = Duration::from_millis(100);

    #[test]
    fn a_capture_in_time_reports_its_result() {
        let result = run_limited(Duration::from_secs(5), |claim| {
            claim.take()?;
            Ok(PathBuf::from("/x"))
        });
        assert_eq!(result, Ok(PathBuf::from("/x")));
    }

    #[test]
    fn a_capture_that_fails_in_time_reports_the_failure() {
        let result = run_limited(Duration::from_secs(5), |_| Err("no".to_owned()));
        assert_eq!(result, Err("no".to_owned()));
    }

    #[test]
    fn a_hanging_capture_times_out_and_may_not_write_afterwards() {
        let _turn = TURNS.lock().unwrap_or_else(|e| e.into_inner());
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let (verdict, seen) = std::sync::mpsc::channel();
        let before = ABANDONED.load(Ordering::SeqCst);
        let result = run_limited(SHORT, move |claim| {
            // Hangs until the test lets go, then tries to put its file in place.
            let _ = wait.recv();
            let taken = claim.take();
            let _ = verdict.send(taken.clone());
            taken.map(|()| PathBuf::from("/late"))
        });
        let reason = result.unwrap_err();
        assert!(reason.contains("did not deliver"), "{reason}");
        assert!(ABANDONED.load(Ordering::SeqCst) > before);
        release.send(()).unwrap();
        // The late capture is refused the file, and stops counting once it ends.
        assert!(seen.recv_timeout(Duration::from_secs(5)).unwrap().is_err());
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while ABANDONED.load(Ordering::SeqCst) > before && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(ABANDONED.load(Ordering::SeqCst), before);
    }

    #[test]
    fn a_capture_that_claimed_the_file_is_waited_for() {
        // It claims at once, then is slow to finish past the limit: the file is going to
        // exist, so the report has to say so instead of giving up.
        let result = run_limited(SHORT, |claim| {
            claim.take()?;
            std::thread::sleep(SHORT * 3);
            Ok(PathBuf::from("/claimed"))
        });
        assert_eq!(result, Ok(PathBuf::from("/claimed")));
    }

    #[test]
    fn a_late_panic_after_the_limit_is_harmless() {
        let _turn = TURNS.lock().unwrap_or_else(|e| e.into_inner());
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let result = run_limited(SHORT, move |_| {
            let _ = wait.recv();
            panic!("late boom")
        });
        assert!(result.is_err());
        release.send(()).unwrap();
        std::thread::sleep(SHORT);
    }

    #[test]
    fn a_panic_in_time_is_a_failure() {
        let result = run_limited(Duration::from_secs(5), |_| panic!("boom"));
        assert_eq!(result, Err("the capture thread crashed".to_owned()));
    }

    #[test]
    fn a_panic_becomes_a_failure() {
        let result = guarded(|| panic!("boom"));
        assert_eq!(result, Err("the capture thread crashed".to_owned()));
        assert_eq!(guarded(|| Ok(PathBuf::from("/x"))), Ok(PathBuf::from("/x")));
    }

    #[test]
    fn the_named_fallback_behaves_the_same() {
        let scratch = Scratch::new();
        let path = scratch.0.join("a.png");
        write_png_with(&picture(), &path, false, &Claim::new()).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(image::open(&path).unwrap().to_rgba8().dimensions(), (4, 3));
        assert!(
            write_png_with(&picture(), &path, false, &Claim::new())
                .unwrap_err()
                .contains("already exists")
        );
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
    }

    #[test]
    fn write_creates_a_private_png_with_the_pixels() {
        let scratch = Scratch::new();
        let path = scratch.0.join("deep/er/a.png");
        prepare(&path).unwrap();
        write_png(&picture(), &path, &Claim::new()).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        // The directories made on the way are private too.
        let dir_mode = fs::metadata(scratch.0.join("deep"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(dir_mode & 0o777, 0o700);
        let back = image::open(&path).unwrap().to_rgba8();
        assert_eq!(back.dimensions(), (4, 3));
        assert_eq!(back.get_pixel(3, 2).0, [1, 2, 3, 255]);
        // Only the finished file is left.
        let names: Vec<_> = fs::read_dir(path.parent().unwrap()).unwrap().collect();
        assert_eq!(names.len(), 1);
    }

    #[test]
    fn an_existing_file_is_never_replaced() {
        let scratch = Scratch::new();
        let path = scratch.0.join("a.png");
        fs::write(&path, b"mine").unwrap();
        assert!(prepare(&path).unwrap_err().contains("already exists"));
        // Even when prepare was skipped or lost a race.
        assert!(
            write_png(&picture(), &path, &Claim::new())
                .unwrap_err()
                .contains("already exists")
        );
        assert_eq!(fs::read(&path).unwrap(), b"mine");
        // No part file stays behind after the failure.
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
    }

    #[test]
    fn a_symlink_is_not_followed() {
        let scratch = Scratch::new();
        let target = scratch.0.join("target");
        let link = scratch.0.join("link.png");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(prepare(&link).is_err());
        assert!(write_png(&picture(), &link, &Claim::new()).is_err());
        assert!(
            !target.exists(),
            "the link's target was created through the link"
        );
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
    }

    #[test]
    fn a_directory_that_cannot_be_made_fails_cleanly() {
        let scratch = Scratch::new();
        let blocker = scratch.0.join("file");
        fs::write(&blocker, b"x").unwrap();
        let path = blocker.join("sub/a.png");
        assert!(prepare(&path).unwrap_err().contains("creating"));
    }

    #[test]
    fn a_failed_write_leaves_no_part_file() {
        let scratch = Scratch::new();
        // The directory is gone by the time of the write.
        let path = scratch.0.join("gone/a.png");
        assert!(write_png(&picture(), &path, &Claim::new()).is_err());
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 0);
    }

    #[test]
    fn reports_name_their_request_and_pass_the_schema() {
        let ok = outcome(Done {
            id: 3,
            result: Ok("/tmp/a.png".into()),
        })
        .unwrap();
        assert_eq!(ok.0, "screen.captured");
        assert_eq!(
            ok.1,
            serde_json::json!({ "request_id": 3, "path": "/tmp/a.png" })
        );
        let failed = outcome(Done {
            id: 4,
            result: Err("nope".to_owned()),
        })
        .unwrap();
        assert_eq!(failed.0, "screen.capture_failed");
        assert_eq!(
            failed.1,
            serde_json::json!({ "request_id": 4, "reason": "nope" })
        );
        for (channel, payload) in [ok, failed] {
            splinter_ipc::schema::validate_event(channel, &payload).unwrap();
        }
    }
}
