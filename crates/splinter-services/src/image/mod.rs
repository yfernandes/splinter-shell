//! Resized copies of images, made in the background and kept as files.
//!
//! A shell asks for a picture at a size (`image.cache`), gets `{ queued }` at once, and later an
//! `image.ready` event with the path of the file. `image.cache_path_for` answers the same question
//! without starting anything: the path if the file is already there, else nothing.
//!
//! - `image.cache`: `queued: true` when the file exists already (an `image.ready` follows
//!   immediately, with no decoding) or a job is queued or already running for the same request.
//!   `queued: false` when the request can't be served: a target of zero or beyond 8K, a source
//!   that is not a readable regular file, no cache directory, or too many jobs waiting.
//! - `image.ready` is **ephemeral**: a shell that subscribes late is not told about files made
//!   earlier. It should ask `image.cache_path_for` first, or `image.cache` again, which is a hit.
//!   `width` and `height` are the requested box, not the size of the file (`fit` makes a file
//!   smaller than the box).
//! - A source that can't be decoded (broken, truncated, too large, not an image) is logged and no
//!   event follows, as in zig. The reply was already `queued: true`; there is no failure event in
//!   the schema.
//!
//! # Jobs
//!
//! One task per distinct request waits for one of [`WORKERS`] permits, then decodes and resizes
//! on `spawn_blocking`. A request identical to one in flight is not run twice: it is answered
//! `queued: true` and shares the one `image.ready`. A panic inside a decoder ends that job only
//! (tokio catches it in the blocking task), and the permit goes back. A job that outlives the
//! service finishes in the background, since a blocking call can't be cancelled; its result is
//! written but never announced.
//!
//! # Files
//!
//! `<cache_dir>/images/<key>-<w>x<h>-<mode>.png`, with `<cache_dir>` as `$XDG_CACHE_HOME/<app_id>`
//! like the pixmap cache. The key is in [`key`]: it includes the source's mtime and size, so an
//! edited source is a new file. A result is written to a temp name in the same directory and
//! renamed, so a reader never sees half a file.
//!
//! **Nothing is ever deleted** (zig did not prune either). Because the key follows the source's
//! mtime, every edit of a wallpaper leaves the old file behind, and a new size or mode adds
//! another. The directory grows without bound, and temp files left by a crash stay too. This is a
//! known gap; the pixmap cache's pruning is the model for a fix when a policy is decided.
//!
//! The source is stat'ed when the key is made and read later, so a file replaced in between is
//! stored under the old key. The next request sees the new mtime and makes a fresh entry.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufWriter};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use splinter_ipc::schema::image::{
    ImageCacheArgs, ImageCachePathForReply, ImageCacheReply, ImageReadyEvent,
};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::ctx::{Command, Commands, ServiceCtx, ServiceResult};
use crate::runtime::Service;

pub mod key;
pub mod resize;

use key::{FillMode, Stamp};

const READY: &str = "image.ready";
const CACHE: &str = "image.cache";
const CACHE_PATH_FOR: &str = "image.cache_path_for";

/// Directory under the app's cache directory.
const SUBDIR: &str = "images";

/// Images decoded at once. zig used 2 as well: a decoded 8K frame is 100 to 130 MB.
pub const WORKERS: usize = 2;

/// Most distinct jobs running or waiting. More are refused with `queued: false`, so a shell that
/// asks for a thousand thumbnails can't pile up a thousand tasks.
pub const MAX_JOBS: usize = 256;

/// Declares the service: one ephemeral event and two commands.
///
/// `cache_dir` is the app's cache directory; files go in `<cache_dir>/images/`. Without one,
/// every request is refused.
pub fn service(cache_dir: Option<PathBuf>) -> Service {
    Service::new("image", move |ctx, commands| {
        run(ctx, commands, cache_dir.clone())
    })
    .ephemeral(READY)
    .command(CACHE)
    .command(CACHE_PATH_FOR)
}

/// One request that passed validation.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Job {
    /// As the shell sent it, which is what `image.ready` echoes.
    source: String,
    cache_file: PathBuf,
    width: u32,
    height: u32,
    mode: FillMode,
}

#[derive(Debug, PartialEq, Eq)]
enum Lookup {
    /// Can't be served.
    Refused,
    /// The file is there.
    Hit(Job),
    /// The file has to be made.
    Miss(Job),
}

/// Validates the request and checks the cache. Blocking: stats the source and the cache file.
/// Never decodes anything.
fn lookup(dir: &Path, args: &ImageCacheArgs) -> Lookup {
    let Some((width, height)) = resize::target_ok(args.width, args.height) else {
        tracing::warn!(
            "image request for {:?} refused: a target of {}x{} is not usable",
            args.path,
            args.width,
            args.height
        );
        return Lookup::Refused;
    };
    // Not `exists()`: a FIFO or a device would block a worker for ever.
    let meta = match fs::metadata(&args.path) {
        Ok(meta) if meta.is_file() => meta,
        Ok(_) => {
            tracing::warn!(
                "image request refused: {:?} is not a regular file",
                args.path
            );
            return Lookup::Refused;
        }
        Err(err) => {
            tracing::warn!("image request refused: {:?}: {err}", args.path);
            return Lookup::Refused;
        }
    };
    let Some(stamp) = Stamp::of(&meta) else {
        tracing::warn!(
            "image request refused: {:?} has no modification time",
            args.path
        );
        return Lookup::Refused;
    };
    let mode = FillMode::parse(&args.fill_mode);
    let name = key::file_name(&args.path, stamp, width, height, mode);
    let job = Job {
        source: args.path.clone(),
        cache_file: dir.join(name),
        width,
        height,
        mode,
    };
    if is_hit(&job.cache_file) {
        Lookup::Hit(job)
    } else {
        Lookup::Miss(job)
    }
}

/// A non-empty regular file. An empty one is what a crash can leave after a rename without a
/// sync, so it is made again.
fn is_hit(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0)
}

/// What a finished task hands back to the loop.
enum Done {
    Looked {
        command: Command,
        paths_only: bool,
        found: Lookup,
    },
    Finished {
        job: Job,
        result: Result<(), String>,
    },
}

async fn run(ctx: ServiceCtx, mut commands: Commands, cache_dir: Option<PathBuf>) -> ServiceResult {
    let dir = cache_dir.map(|dir| Arc::new(dir.join(SUBDIR)));
    if dir.is_none() {
        tracing::warn!("no cache directory: image.cache refuses every request");
    }
    let permits = Arc::new(Semaphore::new(WORKERS));
    // Lookups and jobs both. A slow stat on a network mount holds up only its own command.
    let mut tasks: JoinSet<Done> = JoinSet::new();
    // Cache files being made. A request for one of them joins the job instead of starting another.
    let mut running: HashSet<PathBuf> = HashSet::new();
    loop {
        tokio::select! {
            command = commands.recv() => {
                let Some(command) = command else { return Ok(()) };
                let paths_only = match command.channel() {
                    CACHE => false,
                    CACHE_PATH_FOR => true,
                    other => {
                        tracing::error!("image was given the command '{other}'");
                        // Dropping it answers with an error.
                        continue;
                    }
                };
                let args = match command.args::<ImageCacheArgs>() {
                    Ok(args) => args,
                    Err(err) => {
                        ctx.fail(command, err);
                        continue;
                    }
                };
                let Some(dir) = dir.clone() else {
                    answer_refused(&ctx, command, paths_only);
                    continue;
                };
                tasks.spawn(async move {
                    let found = tokio::task::spawn_blocking(move || lookup(&dir, &args))
                        .await
                        .unwrap_or_else(|err| {
                            tracing::error!("looking up an image panicked: {err}");
                            Lookup::Refused
                        });
                    Done::Looked { command, paths_only, found }
                });
            }
            Some(done) = tasks.join_next(), if !tasks.is_empty() => match done {
                Ok(Done::Looked { command, paths_only, found }) => {
                    looked(&ctx, &permits, &mut tasks, &mut running, command, paths_only, found);
                }
                Ok(Done::Finished { job, result }) => {
                    running.remove(&job.cache_file);
                    match result {
                        Ok(()) => ready(&ctx, &job),
                        Err(err) => tracing::warn!("caching {:?} failed: {err}", job.source),
                    }
                }
                // A lookup's command is dropped with it, which answers it with an error.
                Err(err) => tracing::error!("an image task failed: {err}"),
            },
        }
    }
}

fn answer_refused(ctx: &ServiceCtx, command: Command, paths_only: bool) {
    if paths_only {
        ctx.reply(command, &ImageCachePathForReply { cache_path: None });
    } else {
        ctx.reply(command, &ImageCacheReply { queued: false });
    }
}

fn looked(
    ctx: &ServiceCtx,
    permits: &Arc<Semaphore>,
    tasks: &mut JoinSet<Done>,
    running: &mut HashSet<PathBuf>,
    command: Command,
    paths_only: bool,
    found: Lookup,
) {
    if paths_only {
        let cache_path = match found {
            Lookup::Hit(job) => Some(path_string(&job.cache_file)),
            Lookup::Miss(_) | Lookup::Refused => None,
        };
        ctx.reply(command, &ImageCachePathForReply { cache_path });
        return;
    }
    match found {
        Lookup::Refused => ctx.reply(command, &ImageCacheReply { queued: false }),
        Lookup::Hit(job) => {
            // Answer first, so the event never arrives before the reply it belongs to.
            ctx.reply(command, &ImageCacheReply { queued: true });
            ready(ctx, &job);
        }
        Lookup::Miss(job) => {
            if running.contains(&job.cache_file) {
                ctx.reply(command, &ImageCacheReply { queued: true });
            } else if running.len() >= MAX_JOBS {
                tracing::warn!(
                    "image queue is full ({MAX_JOBS}), refusing {:?}",
                    job.source
                );
                ctx.reply(command, &ImageCacheReply { queued: false });
            } else {
                running.insert(job.cache_file.clone());
                tasks.spawn(work(Arc::clone(permits), job));
                ctx.reply(command, &ImageCacheReply { queued: true });
            }
        }
    }
}

/// Waits for a free worker, then renders. Never fails: the outcome is the result.
async fn work(permits: Arc<Semaphore>, job: Job) -> Done {
    run_job(&permits, job, make).await
}

/// `work` with the blocking step passed in, so a test can make it panic or count.
async fn run_job<F>(permits: &Semaphore, job: Job, step: F) -> Done
where
    F: FnOnce(&Job) -> Result<(), Box<dyn std::error::Error + Send + Sync>> + Send + 'static,
{
    // Held until the blocking call ends, panic or not.
    let _permit = permits.acquire().await;
    let again = job.clone();
    let result = match tokio::task::spawn_blocking(move || step(&again)).await {
        Ok(result) => result.map_err(|err| err.to_string()),
        Err(err) => Err(format!("the decoder panicked: {err}")),
    };
    Done::Finished { job, result }
}

fn ready(ctx: &ServiceCtx, job: &Job) {
    ctx.publish(
        READY,
        &ImageReadyEvent {
            path: job.source.clone(),
            cache_path: path_string(&job.cache_file),
            width: i64::from(job.width),
            height: i64::from(job.height),
        },
    );
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Decodes, resizes and stores one job. Blocking.
fn make(job: &Job) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let raster = resize::render(Path::new(&job.source), job.width, job.height, job.mode)?;
    store(&job.cache_file, &raster)?;
    Ok(())
}

/// Writes the file under a temp name next to its final one, then renames it.
fn store(
    dest: &Path,
    raster: &resize::Raster,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let dir = dest.parent().ok_or("a cache file has a directory")?;
    fs::create_dir_all(dir)?;
    let name = dest.file_name().ok_or("a cache file has a name")?;
    let tmp = dir.join(format!(
        ".{}.{}.{}.tmp",
        name.to_string_lossy(),
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let written = (|| -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let mut out = BufWriter::new(File::create(&tmp)?);
        raster.write_png(&mut out)?;
        out.into_inner()
            .map_err(io::IntoInnerError::into_error)?
            .sync_all()?;
        fs::rename(&tmp, dest)?;
        Ok(())
    })();
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use image::{ImageBuffer, Rgb};
    use serde_json::{Value, json};
    use splinter_ipc::{Envelope, MessageType};

    use super::*;
    use crate::runtime::testing::{self, Harness};

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("splinter-image-test-{}-{id}", std::process::id()));
            fs::create_dir_all(&path).expect("temp dir");
            Self(path)
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }

        fn png(&self, name: &str, w: u32, h: u32) -> PathBuf {
            let path = self.path(name);
            ImageBuffer::from_fn(w, h, |x, y| Rgb([(x % 256) as u8, (y % 256) as u8, 7]))
                .save(&path)
                .expect("png");
            path
        }

        fn images(&self) -> PathBuf {
            self.0.join(SUBDIR)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn args(path: &Path, w: i64, h: i64, mode: &str) -> ImageCacheArgs {
        ImageCacheArgs {
            path: path.to_string_lossy().into_owned(),
            width: w,
            height: h,
            fill_mode: mode.to_owned(),
        }
    }

    fn miss(found: Lookup) -> Job {
        match found {
            Lookup::Miss(job) => job,
            other => panic!("expected a miss, got {other:?}"),
        }
    }

    #[test]
    fn a_hit_answers_without_decoding_the_source() {
        let tmp = TempDir::new();
        // Not an image at all: decoding it would fail, so a hit proves nothing was decoded.
        let source = tmp.path("broken.png");
        fs::write(&source, b"this is not a png").unwrap();
        let request = args(&source, 64, 64, "crop");

        let job = miss(lookup(&tmp.images(), &request));
        fs::create_dir_all(tmp.images()).unwrap();
        fs::write(&job.cache_file, b"already made").unwrap();

        assert_eq!(lookup(&tmp.images(), &request), Lookup::Hit(job));
    }

    #[test]
    fn an_empty_cache_file_is_not_a_hit() {
        let tmp = TempDir::new();
        let source = tmp.png("a.png", 8, 8);
        let job = miss(lookup(&tmp.images(), &args(&source, 4, 4, "crop")));
        fs::create_dir_all(tmp.images()).unwrap();
        fs::write(&job.cache_file, b"").unwrap();
        assert!(matches!(
            lookup(&tmp.images(), &args(&source, 4, 4, "crop")),
            Lookup::Miss(_)
        ));
    }

    #[test]
    fn a_source_changed_on_disk_is_a_miss_with_a_new_file() {
        let tmp = TempDir::new();
        let source = tmp.png("a.png", 8, 8);
        let request = args(&source, 4, 4, "crop");
        let before = miss(lookup(&tmp.images(), &request));
        fs::create_dir_all(tmp.images()).unwrap();
        fs::write(&before.cache_file, b"old thumbnail").unwrap();

        // Same path, different content and size.
        tmp.png("a.png", 16, 16);
        let after = miss(lookup(&tmp.images(), &request));
        assert_ne!(before.cache_file, after.cache_file);
    }

    #[test]
    fn a_touched_source_with_the_same_content_is_a_new_file_too() {
        let tmp = TempDir::new();
        let source = tmp.png("a.png", 8, 8);
        let request = args(&source, 4, 4, "crop");
        let before = miss(lookup(&tmp.images(), &request));
        let file = File::options().write(true).open(&source).unwrap();
        file.set_modified(std::time::SystemTime::now() + Duration::from_secs(5))
            .unwrap();
        let after = miss(lookup(&tmp.images(), &request));
        assert_ne!(before.cache_file, after.cache_file);
    }

    #[test]
    fn what_cannot_be_served_is_refused() {
        let tmp = TempDir::new();
        let source = tmp.png("a.png", 8, 8);
        let dir = tmp.images();
        for (w, h) in [
            (0, 10),
            (10, 0),
            (-4, 10),
            (10, -4),
            (9000, 10),
            (8192, 8192),
        ] {
            assert_eq!(lookup(&dir, &args(&source, w, h, "crop")), Lookup::Refused);
        }
        assert_eq!(
            lookup(&dir, &args(&tmp.path("missing.png"), 4, 4, "crop")),
            Lookup::Refused
        );
        // A directory is not a source.
        assert_eq!(lookup(&dir, &args(&tmp.0, 4, 4, "crop")), Lookup::Refused);
    }

    #[test]
    fn the_aliases_of_a_fill_mode_share_a_file() {
        let tmp = TempDir::new();
        let source = tmp.png("a.png", 8, 8);
        let dir = tmp.images();
        let crop = miss(lookup(&dir, &args(&source, 4, 4, "crop")));
        let cover = miss(lookup(&dir, &args(&source, 4, 4, "cover")));
        let fit = miss(lookup(&dir, &args(&source, 4, 4, "fit")));
        assert_eq!(crop.cache_file, cover.cache_file);
        assert_ne!(crop.cache_file, fit.cache_file);
    }

    #[test]
    fn make_writes_a_png_of_the_right_size_and_leaves_no_temp_file() {
        let tmp = TempDir::new();
        let source = tmp.png("wide.png", 200, 50);
        let job = miss(lookup(&tmp.images(), &args(&source, 40, 40, "fit")));
        make(&job).unwrap();
        let written = image::open(&job.cache_file).unwrap();
        assert_eq!((written.width(), written.height()), (40, 10));
        let names: Vec<_> = fs::read_dir(tmp.images())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.len(), 1, "{names:?}");
        assert!(!names[0].ends_with(".tmp"));
    }

    #[test]
    fn a_broken_source_is_an_error_and_leaves_nothing_behind() {
        let tmp = TempDir::new();
        let good = tmp.png("good.png", 100, 100);
        let mut truncated = fs::read(&good).unwrap();
        truncated.truncate(truncated.len() / 2);
        let cases: [(&str, Vec<u8>); 4] = [
            ("text.png", b"not an image".to_vec()),
            ("empty.png", Vec::new()),
            ("cut.png", truncated),
            (
                "noise.jpg",
                (0..4096u32).map(|i| (i * 31 % 251) as u8).collect(),
            ),
        ];
        for (name, bytes) in cases {
            let source = tmp.path(name);
            fs::write(&source, bytes).unwrap();
            let job = miss(lookup(&tmp.images(), &args(&source, 32, 32, "crop")));
            assert!(make(&job).is_err(), "{name}");
            assert!(!job.cache_file.exists(), "{name}");
        }
        let left = fs::read_dir(tmp.images()).map(|d| d.count()).unwrap_or(0);
        assert_eq!(left, 0, "temp files left behind");
    }

    #[test]
    fn a_header_that_claims_a_huge_image_is_refused_before_allocating() {
        let tmp = TempDir::new();
        // A valid PNG header and IHDR for 60000 x 60000 with no pixel data after it: a
        // decompression bomb in miniature. The limits refuse it from the header.
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&60000u32.to_be_bytes());
        ihdr.extend_from_slice(&60000u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&ihdr);
        let mut crc_input = b"IHDR".to_vec();
        crc_input.extend_from_slice(&ihdr);
        png.extend_from_slice(&crc32(&crc_input).to_be_bytes());
        let source = tmp.path("bomb.png");
        fs::write(&source, png).unwrap();

        let err = resize::decode(&source).unwrap_err();
        assert!(
            err.to_string().contains("limit") || err.to_string().contains("large"),
            "{err}"
        );
    }

    /// The PNG chunk checksum, for the test above only.
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    #[test]
    fn png_jpeg_webp_and_gif_sources_decode_whatever_their_extension() {
        let tmp = TempDir::new();
        for ext in ["png", "jpg", "webp", "gif"] {
            let real = tmp.path(&format!("a.{ext}"));
            ImageBuffer::from_fn(12, 8, |x, y| Rgb([x as u8 * 20, y as u8 * 30, 9]))
                .save(&real)
                .unwrap_or_else(|e| panic!("saving {ext}: {e}"));
            let img = resize::decode(&real).unwrap_or_else(|e| panic!("{ext}: {e}"));
            assert_eq!((img.width(), img.height()), (12, 8), "{ext}");
            // The format comes from the bytes: a misnamed file is still read.
            let misnamed = tmp.path(&format!("misnamed-{ext}.dat"));
            fs::copy(&real, &misnamed).unwrap();
            assert!(resize::decode(&misnamed).is_ok(), "{ext} misnamed");
        }
    }

    #[test]
    fn an_exif_orientation_turns_the_picture() {
        // A 4 x 2 JPEG whose EXIF says "rotate 90 degrees" comes out 2 x 4.
        let tmp = TempDir::new();
        let source = tmp.path("turned.jpg");
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode(&[128u8; 4 * 2 * 3], 4, 2, image::ExtendedColorType::Rgb8)
            .unwrap();
        // APP1 Exif segment right after SOI, with only the Orientation tag (6 = rotate 90 cw).
        let exif: Vec<u8> = [
            b"Exif\0\0".as_slice(),
            &[b'M', b'M', 0, 42, 0, 0, 0, 8],
            &[
                0, 1, 0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0, 0, 0, 0, 0, 0, 0,
            ],
        ]
        .concat();
        let mut with_exif = jpeg[..2].to_vec();
        with_exif.extend_from_slice(&[0xff, 0xe1]);
        with_exif.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
        with_exif.extend_from_slice(&exif);
        with_exif.extend_from_slice(&jpeg[2..]);
        fs::write(&source, with_exif).unwrap();

        let img = resize::decode(&source).unwrap();
        assert_eq!((img.width(), img.height()), (2, 4));
    }

    #[test]
    fn a_panicking_decoder_fails_its_job_and_frees_its_worker() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(async {
            let permits = Semaphore::new(1);
            let job = Job {
                source: "/x".to_owned(),
                cache_file: PathBuf::from("/y"),
                width: 1,
                height: 1,
                mode: FillMode::Crop,
            };
            let Done::Finished { result, .. } =
                run_job(&permits, job.clone(), |_| panic!("decoder bug")).await
            else {
                panic!("not a finished job");
            };
            assert!(result.unwrap_err().contains("panicked"));
            // The only permit is back, so the next job runs.
            let Done::Finished { result, .. } = run_job(&permits, job, |_| Ok(())).await else {
                panic!("not a finished job");
            };
            assert_eq!(result, Ok(()));
        });
    }

    #[test]
    fn no_more_than_the_worker_count_run_at_once() {
        use std::sync::atomic::AtomicUsize;

        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(async {
            let permits = Arc::new(Semaphore::new(WORKERS));
            let now = Arc::new(AtomicUsize::new(0));
            let peak = Arc::new(AtomicUsize::new(0));
            let mut jobs = JoinSet::new();
            for i in 0..12 {
                let job = Job {
                    source: format!("/x{i}"),
                    cache_file: PathBuf::from(format!("/y{i}")),
                    width: 1,
                    height: 1,
                    mode: FillMode::Crop,
                };
                let (permits, now, peak) = (permits.clone(), now.clone(), peak.clone());
                jobs.spawn(async move {
                    run_job(&permits, job, move |_| {
                        let running = now.fetch_add(1, Ordering::SeqCst) + 1;
                        peak.fetch_max(running, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(15));
                        now.fetch_sub(1, Ordering::SeqCst);
                        Ok(())
                    })
                    .await
                });
            }
            while jobs.join_next().await.is_some() {}
            assert_eq!(peak.load(Ordering::SeqCst), WORKERS);
        });
    }

    // Service tests. The tokio clock is paused, but decoding runs on real threads, so these wait
    // on the real clock between settles.

    async fn until_received(h: &mut Harness, want: usize) -> Vec<Envelope> {
        let mut got = Vec::new();
        for _ in 0..400 {
            h.settle().await;
            got.extend(h.received());
            if got.len() >= want {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        got
    }

    fn payload(envelopes: &[Envelope], channel: &str) -> Vec<Value> {
        envelopes
            .iter()
            .filter(|e| e.channel.as_deref() == Some(channel))
            .map(|e| e.payload.clone())
            .collect()
    }

    fn replies(envelopes: &[Envelope]) -> Vec<(String, Value)> {
        envelopes
            .iter()
            .filter(|e| e.kind == MessageType::Reply)
            .map(|e| (e.id.clone().unwrap_or_default(), e.payload.clone()))
            .collect()
    }

    fn request(path: &Path, w: i64, h: i64, mode: &str) -> Value {
        json!({ "path": path, "width": w, "height": h, "fill_mode": mode })
    }

    #[test]
    fn a_request_is_queued_made_and_announced_once() {
        let tmp = TempDir::new();
        let source = tmp.png("pic.png", 300, 200);
        let cache = tmp.0.clone();
        testing::run(async |mut h: Harness| {
            h.register(service(Some(cache)));
            h.subscribe("image.ready");
            h.settle().await;
            h.received();

            // Three identical requests while the first is in flight: one job, one event.
            for id in ["a", "b", "c"] {
                h.command(id, "image.cache", request(&source, 60, 60, "crop"));
            }
            let got = until_received(&mut h, 4).await;
            let queued: Vec<_> = replies(&got).into_iter().map(|(_, p)| p).collect();
            assert_eq!(queued, vec![json!({"queued": true}); 3]);

            let ready = payload(&got, "image.ready");
            assert_eq!(ready.len(), 1, "{got:?}");
            assert_eq!(ready[0]["path"], json!(source));
            assert_eq!(
                (ready[0]["width"].as_i64(), ready[0]["height"].as_i64()),
                (Some(60), Some(60))
            );
            let made = image::open(ready[0]["cache_path"].as_str().unwrap()).unwrap();
            assert_eq!((made.width(), made.height()), (60, 60));

            // Now it is a hit: cache_path_for knows it, and image.cache announces it again.
            h.command(
                "p",
                "image.cache_path_for",
                request(&source, 60, 60, "cover"),
            );
            h.command("d", "image.cache", request(&source, 60, 60, "crop"));
            let got = until_received(&mut h, 3).await;
            let by_id = replies(&got);
            assert_eq!(
                by_id.iter().find(|(id, _)| id == "p").unwrap().1["cache_path"],
                ready[0]["cache_path"]
            );
            assert_eq!(
                by_id.iter().find(|(id, _)| id == "d").unwrap().1,
                json!({"queued": true})
            );
            assert_eq!(payload(&got, "image.ready").len(), 1);

            let (stopped, _) = h.stop(Duration::from_secs(1)).await;
            assert!(stopped);
        });
    }

    #[test]
    fn broken_images_do_not_stop_the_queue() {
        let tmp = TempDir::new();
        let bad = tmp.path("bad.png");
        fs::write(&bad, b"nope").unwrap();
        let good = tmp.png("good.png", 50, 50);
        let cache = tmp.0.clone();
        testing::run(async |mut h: Harness| {
            h.register(service(Some(cache)));
            h.subscribe("image.ready");
            h.settle().await;
            h.received();

            // More broken jobs than workers, then a good one behind them.
            for i in 0..5 {
                h.command(
                    &format!("bad{i}"),
                    "image.cache",
                    request(&bad, 8 + i, 8, "crop"),
                );
            }
            h.command("good", "image.cache", request(&good, 20, 20, "stretch"));
            let got = until_received(&mut h, 7).await;
            assert_eq!(replies(&got).len(), 6);
            let ready = payload(&got, "image.ready");
            assert_eq!(ready.len(), 1, "{got:?}");
            assert_eq!(ready[0]["path"], json!(good));
            let (stopped, _) = h.stop(Duration::from_secs(1)).await;
            assert!(stopped);
        });
    }

    #[test]
    fn unusable_requests_are_queued_false_and_unknown_modes_still_work() {
        let tmp = TempDir::new();
        let source = tmp.png("a.png", 20, 20);
        let cache = tmp.0.clone();
        testing::run(async |mut h: Harness| {
            h.register(service(Some(cache)));
            h.settle().await;
            h.received();
            h.command("zero", "image.cache", request(&source, 0, 10, "crop"));
            h.command("neg", "image.cache", request(&source, 10, -1, "crop"));
            h.command(
                "gone",
                "image.cache",
                request(&tmp.path("nope.png"), 10, 10, "crop"),
            );
            h.command("pf", "image.cache_path_for", request(&source, 0, 0, "crop"));
            let got = until_received(&mut h, 4).await;
            for (id, body) in replies(&got) {
                if id == "pf" {
                    assert_eq!(body.get("cache_path").and_then(Value::as_str), None);
                } else {
                    assert_eq!(body, json!({"queued": false}), "{id}");
                }
            }
            let (stopped, _) = h.stop(Duration::from_secs(1)).await;
            assert!(stopped);
        });
    }

    #[test]
    fn without_a_cache_directory_everything_is_refused() {
        let tmp = TempDir::new();
        let source = tmp.png("a.png", 20, 20);
        testing::run(async |mut h: Harness| {
            h.register(service(None));
            h.settle().await;
            h.received();
            h.command("c", "image.cache", request(&source, 10, 10, "crop"));
            let got = until_received(&mut h, 1).await;
            assert_eq!(replies(&got)[0].1, json!({"queued": false}));
            let (stopped, _) = h.stop(Duration::from_secs(1)).await;
            assert!(stopped);
        });
    }
}
