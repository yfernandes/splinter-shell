//! Watches the bundle files and reports one debounced change.
//!
//! Editors and Vite replace a file by writing a temporary one and renaming it over the target, so
//! a watch on the file itself would stay on the old inode. Rebuilds also delete and recreate
//! `dist/`. So the watches are on **directories**: the parent of each file or, while that doesn't
//! exist, its nearest existing ancestor. Every event that touches a path leading to a bundle file
//! (a directory appearing, going away or moving) re-arms: stale watches are dropped and missing
//! ones added. Files that already exist in a directory watched for the first time count as
//! changed, which covers the gap between the directory appearing and the watch.
//!
//! A change is one of: a bundle file created, moved in, closed after writing or touched. A
//! deletion alone is not one; the reload that matters follows the file coming back. Further
//! changes within [`DEBOUNCE`] of the last one join it. Nothing runs between events.
//!
//! A bundle file that is a symlink is not followed: replacing its target elsewhere goes unseen.

use std::collections::{BTreeSet, HashMap};
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use inotify::{EventMask, EventOwned, Inotify, WatchDescriptor, WatchMask, Watches};
use tokio::io::Interest;
use tokio::io::unix::AsyncFd;
use tokio::time::{Instant, sleep_until};

/// Quiet time after the last change before it is reported, as zig-shell.
pub const DEBOUNCE: Duration = Duration::from_millis(300);

const MASK: WatchMask = WatchMask::CREATE
    .union(WatchMask::MOVED_TO)
    .union(WatchMask::MOVED_FROM)
    .union(WatchMask::CLOSE_WRITE)
    .union(WatchMask::ATTRIB)
    .union(WatchMask::DELETE)
    .union(WatchMask::DELETE_SELF)
    .union(WatchMask::MOVE_SELF)
    .union(WatchMask::ONLYDIR);

/// What the events in `dir` named `name` mean for the bundle files `targets`.
#[derive(Debug, PartialEq, Eq)]
enum Relevance<'a> {
    /// It is this bundle file.
    File(&'a Path),
    /// It is a directory on the way to a bundle file, or the watched directory itself.
    OnPath,
    Unrelated,
}

fn relevance<'a>(dir: &Path, name: Option<&OsStr>, targets: &'a [PathBuf]) -> Relevance<'a> {
    let Some(name) = name else {
        // The watched directory itself.
        return Relevance::OnPath;
    };
    let path = dir.join(name);
    if let Some(target) = targets.iter().find(|target| **target == path) {
        Relevance::File(target)
    } else if targets.iter().any(|target| target.starts_with(&path)) {
        Relevance::OnPath
    } else {
        Relevance::Unrelated
    }
}

/// The directories to watch: for each target its parent, or the nearest ancestor that `is_dir`.
fn watch_dirs(targets: &[PathBuf], is_dir: impl Fn(&Path) -> bool) -> BTreeSet<PathBuf> {
    targets
        .iter()
        .filter_map(|target| {
            target
                .ancestors()
                .skip(1)
                .find(|dir| is_dir(dir))
                .map(Path::to_path_buf)
        })
        .collect()
}

/// Coalesces changes: ready once nothing has changed for `quiet`.
#[derive(Debug)]
struct Debounce {
    quiet: Duration,
    last: Option<Instant>,
}

impl Debounce {
    fn new(quiet: Duration) -> Self {
        Self { quiet, last: None }
    }

    fn change(&mut self, now: Instant) {
        self.last = Some(now);
    }

    /// When the pending change is due, if there is one.
    fn due(&self) -> Option<Instant> {
        self.last.map(|last| last + self.quiet)
    }

    /// Whether the pending change is due at `now`; if so, clears it.
    fn take(&mut self, now: Instant) -> bool {
        match self.due() {
            Some(due) if due <= now => {
                self.last = None;
                true
            }
            _ => false,
        }
    }
}

/// The inotify watcher. Drive it with [`next_change`](Self::next_change).
pub struct Watcher {
    targets: Vec<PathBuf>,
    fd: AsyncFd<Inotify>,
    watches: Watches,
    armed: HashMap<WatchDescriptor, PathBuf>,
    debounce: Debounce,
    /// Changed files since the last report.
    pending: BTreeSet<PathBuf>,
}

impl Watcher {
    /// Starts watching `files`. Relative paths are made absolute against the current directory.
    pub fn new(files: &[PathBuf], quiet: Duration) -> io::Result<Self> {
        let targets = files
            .iter()
            .map(std::path::absolute)
            .collect::<io::Result<Vec<_>>>()?;
        let inotify = Inotify::init()?;
        let watches = inotify.watches();
        // SAFETY: `Inotify` owns its descriptor until it is dropped, which only the `AsyncFd`
        // does, and the descriptor never changes.
        let fd = unsafe { AsyncFd::register_with_interest(inotify, Interest::READABLE) }
            .map_err(io::Error::from)?;
        let mut watcher = Self {
            targets,
            fd,
            watches,
            armed: HashMap::new(),
            debounce: Debounce::new(quiet),
            pending: BTreeSet::new(),
        };
        watcher.arm(false);
        Ok(watcher)
    }

    /// Waits for the bundle to change and then to be quiet for the debounce time. Returns the
    /// changed files. Safe to use in `tokio::select!`.
    pub async fn next_change(&mut self) -> io::Result<Vec<PathBuf>> {
        loop {
            let due = self.debounce.due();
            enum Woke {
                Events(io::Result<Vec<EventOwned>>),
                Quiet,
            }
            let woke = tokio::select! {
                events = read_events(&mut self.fd) => Woke::Events(events),
                () = async {
                    match due {
                        Some(due) => sleep_until(due).await,
                        None => std::future::pending().await,
                    }
                } => Woke::Quiet,
            };
            match woke {
                Woke::Events(events) => self.apply(events?),
                Woke::Quiet => {
                    if self.debounce.take(Instant::now()) {
                        return Ok(std::mem::take(&mut self.pending).into_iter().collect());
                    }
                }
            }
        }
    }

    fn apply(&mut self, events: Vec<EventOwned>) {
        let mut rearm = false;
        for event in events {
            if event.mask.contains(EventMask::Q_OVERFLOW) {
                // Events were lost: assume every file changed.
                self.changed(self.targets.clone());
                rearm = true;
                continue;
            }
            if event
                .mask
                .intersects(EventMask::IGNORED | EventMask::MOVE_SELF | EventMask::DELETE_SELF)
            {
                // The watch is gone or follows a directory that moved away. Forget it.
                if let Some(_dir) = self.armed.remove(&event.wd) {
                    let _ = self.watches.remove(event.wd.clone());
                }
                rearm = true;
                continue;
            }
            let Some(dir) = self.armed.get(&event.wd) else {
                continue;
            };
            match relevance(dir, event.name.as_deref(), &self.targets) {
                Relevance::File(target) => {
                    let wrote = EventMask::CREATE
                        | EventMask::MOVED_TO
                        | EventMask::CLOSE_WRITE
                        | EventMask::ATTRIB;
                    if event.mask.intersects(wrote) && !event.mask.contains(EventMask::ISDIR) {
                        self.changed(vec![target.to_path_buf()]);
                    }
                }
                Relevance::OnPath => rearm = true,
                Relevance::Unrelated => {}
            }
        }
        if rearm {
            self.arm(true);
        }
    }

    fn changed(&mut self, files: Vec<PathBuf>) {
        self.pending.extend(files);
        self.debounce.change(Instant::now());
    }

    /// Makes the watches match [`watch_dirs`]. With `report`, a bundle file found in a directory
    /// that wasn't watched until now counts as changed: it may have been written before the watch.
    fn arm(&mut self, report: bool) {
        let wanted = watch_dirs(&self.targets, Path::is_dir);
        let stale: Vec<_> = self
            .armed
            .iter()
            .filter(|(_, dir)| !wanted.contains(*dir))
            .map(|(wd, _)| wd.clone())
            .collect();
        for wd in stale {
            self.armed.remove(&wd);
            // Fails when the kernel dropped the watch already.
            let _ = self.watches.remove(wd);
        }
        for dir in wanted {
            if self.armed.values().any(|armed| *armed == dir) {
                continue;
            }
            match self.watches.add(&dir, MASK) {
                Ok(wd) => {
                    // The same directory under another name, or one reached again after a
                    // rename, gives the descriptor it already had.
                    self.armed.insert(wd, dir.clone());
                    if report {
                        let found: Vec<_> = self
                            .targets
                            .iter()
                            .filter(|target| target.parent() == Some(dir.as_path()))
                            .filter(|target| target.exists())
                            .cloned()
                            .collect();
                        if !found.is_empty() {
                            self.changed(found);
                        }
                    }
                }
                // It vanished since `watch_dirs` looked: its parent's event re-arms again.
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => tracing::warn!("watching {}: {err}", dir.display()),
            }
        }
    }
}

/// Waits until the fd is readable and reads one batch of events.
pub(crate) async fn read_events(fd: &mut AsyncFd<Inotify>) -> io::Result<Vec<EventOwned>> {
    let mut buffer = [0_u8; 4096];
    loop {
        let mut guard = fd.readable_mut().await?;
        match guard.try_io(|fd| {
            fd.get_mut()
                .read_events(&mut buffer)
                .map(|events| events.map(|event| event.to_owned()).collect::<Vec<_>>())
        }) {
            Ok(events) => return events,
            Err(_would_block) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    use tokio::time::timeout;

    use super::*;

    fn p(path: &str) -> PathBuf {
        PathBuf::from(path)
    }

    #[test]
    fn relevance_tells_files_from_the_path_to_them() {
        let targets = [p("/app/dist/ui.js"), p("/app/fonts/a.ttf")];
        assert_eq!(
            relevance(Path::new("/app/dist"), Some(OsStr::new("ui.js")), &targets),
            Relevance::File(&targets[0])
        );
        assert_eq!(
            relevance(
                Path::new("/app/dist"),
                Some(OsStr::new("ui.js.map")),
                &targets
            ),
            Relevance::Unrelated
        );
        // The temporary file of an atomic replace is not a bundle file.
        assert_eq!(
            relevance(
                Path::new("/app/dist"),
                Some(OsStr::new(".ui.js.tmp")),
                &targets
            ),
            Relevance::Unrelated
        );
        assert_eq!(
            relevance(Path::new("/app"), Some(OsStr::new("dist")), &targets),
            Relevance::OnPath
        );
        assert_eq!(
            relevance(Path::new("/app"), Some(OsStr::new("src")), &targets),
            Relevance::Unrelated
        );
        // `/app/dist` is not the prefix of `/app/dist2/x`, though its name is.
        assert_eq!(
            relevance(Path::new("/app"), Some(OsStr::new("dis")), &targets),
            Relevance::Unrelated
        );
        assert_eq!(
            relevance(Path::new("/app/dist"), None, &targets),
            Relevance::OnPath
        );
    }

    #[test]
    fn watch_dirs_fall_back_to_the_nearest_existing_ancestor() {
        let targets = [
            p("/app/dist/ui.js"),
            p("/app/dist/ui.css"),
            p("/app/f/a.ttf"),
        ];
        let exists = |dir: &Path| dir == Path::new("/app") || dir == Path::new("/");
        let dirs = watch_dirs(&targets, exists);
        assert_eq!(dirs, BTreeSet::from([p("/app")]));
        let exists = |dir: &Path| dir != Path::new("/app/f") && dir != Path::new("/app/f/a.ttf");
        let dirs = watch_dirs(&targets, exists);
        assert_eq!(dirs, BTreeSet::from([p("/app"), p("/app/dist")]));
    }

    #[test]
    fn debounce_waits_for_quiet_and_extends() {
        let start = Instant::now();
        let mut debounce = Debounce::new(Duration::from_millis(300));
        assert_eq!(debounce.due(), None);
        assert!(!debounce.take(start));
        debounce.change(start);
        assert!(!debounce.take(start + Duration::from_millis(299)));
        // Another change pushes it back.
        debounce.change(start + Duration::from_millis(200));
        assert!(!debounce.take(start + Duration::from_millis(499)));
        assert!(debounce.take(start + Duration::from_millis(500)));
        // Reported once.
        assert_eq!(debounce.due(), None);
        assert!(!debounce.take(start + Duration::from_secs(5)));
    }

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "splinter-dev-watcher-test-{}-{id}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self, rel: &str) -> PathBuf {
            self.0.join(rel)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const QUIET: Duration = Duration::from_millis(100);
    /// Far longer than any change needs, so only a missing one times out.
    const PATIENCE: Duration = Duration::from_secs(10);

    async fn change(watcher: &mut Watcher) -> Vec<PathBuf> {
        timeout(PATIENCE, watcher.next_change())
            .await
            .expect("no change reported")
            .unwrap()
    }

    /// Asserts nothing is reported for a while.
    async fn quiet(watcher: &mut Watcher) {
        let result = timeout(QUIET * 4, watcher.next_change()).await;
        assert!(result.is_err(), "unexpected change: {result:?}");
    }

    #[tokio::test]
    async fn a_burst_of_writes_is_one_change() {
        let dir = TempDir::new();
        fs::create_dir(dir.path("dist")).unwrap();
        let ui = dir.path("dist/ui.js");
        fs::write(&ui, "0").unwrap();
        let mut watcher = Watcher::new(std::slice::from_ref(&ui), QUIET).unwrap();
        quiet(&mut watcher).await;
        for n in 1..=5 {
            fs::write(&ui, n.to_string()).unwrap();
        }
        assert_eq!(change(&mut watcher).await, vec![ui]);
        quiet(&mut watcher).await;
    }

    #[tokio::test]
    async fn unrelated_files_are_ignored() {
        let dir = TempDir::new();
        let ui = dir.path("ui.js");
        let mut watcher = Watcher::new(std::slice::from_ref(&ui), QUIET).unwrap();
        fs::write(dir.path("ui.js.map"), "x").unwrap();
        fs::write(dir.path("notes.txt"), "x").unwrap();
        quiet(&mut watcher).await;
        fs::write(&ui, "x").unwrap();
        assert_eq!(change(&mut watcher).await, vec![ui]);
    }

    #[tokio::test]
    async fn an_atomic_replace_is_seen_again_and_again() {
        let dir = TempDir::new();
        let ui = dir.path("ui.js");
        fs::write(&ui, "0").unwrap();
        let mut watcher = Watcher::new(std::slice::from_ref(&ui), QUIET).unwrap();
        for n in 1..=3 {
            let temp = dir.path(".ui.js.tmp");
            fs::write(&temp, n.to_string()).unwrap();
            fs::rename(&temp, &ui).unwrap();
            assert_eq!(change(&mut watcher).await, vec![ui.clone()]);
        }
    }

    #[tokio::test]
    async fn a_deleted_and_recreated_dist_is_followed() {
        let dir = TempDir::new();
        fs::create_dir(dir.path("dist")).unwrap();
        let ui = dir.path("dist/ui.js");
        let css = dir.path("dist/ui.css");
        fs::write(&ui, "0").unwrap();
        fs::write(&css, "0").unwrap();
        let mut watcher = Watcher::new(&[ui.clone(), css.clone()], QUIET).unwrap();

        fs::remove_dir_all(dir.path("dist")).unwrap();
        // A deletion alone is not a change.
        quiet(&mut watcher).await;

        fs::create_dir(dir.path("dist")).unwrap();
        fs::write(&ui, "1").unwrap();
        fs::write(&css, "1").unwrap();
        assert_eq!(change(&mut watcher).await, vec![css.clone(), ui.clone()]);
        quiet(&mut watcher).await;

        // Watching works inside the new directory, and again after another round.
        fs::write(&ui, "2").unwrap();
        assert_eq!(change(&mut watcher).await, vec![ui.clone()]);
        fs::remove_dir_all(dir.path("dist")).unwrap();
        fs::create_dir(dir.path("dist")).unwrap();
        fs::write(&css, "3").unwrap();
        assert_eq!(change(&mut watcher).await, vec![css]);
    }

    #[tokio::test]
    async fn a_dist_that_appears_later_with_files_already_in_it_is_reported() {
        let dir = TempDir::new();
        let ui = dir.path("a/b/ui.js");
        let mut watcher = Watcher::new(std::slice::from_ref(&ui), QUIET).unwrap();
        // Built elsewhere and moved in whole: no event names the file.
        fs::create_dir_all(dir.path("stage/b")).unwrap();
        fs::write(dir.path("stage/b/ui.js"), "x").unwrap();
        fs::create_dir(dir.path("a")).unwrap();
        quiet(&mut watcher).await;
        fs::rename(dir.path("stage/b"), dir.path("a/b")).unwrap();
        assert_eq!(change(&mut watcher).await, vec![ui]);
    }

    #[tokio::test]
    async fn the_directory_moving_away_and_back_is_followed() {
        let dir = TempDir::new();
        fs::create_dir(dir.path("dist")).unwrap();
        let ui = dir.path("dist/ui.js");
        fs::write(&ui, "0").unwrap();
        let mut watcher = Watcher::new(std::slice::from_ref(&ui), QUIET).unwrap();
        fs::rename(dir.path("dist"), dir.path("old")).unwrap();
        fs::create_dir(dir.path("dist")).unwrap();
        quiet(&mut watcher).await;
        // Writes to the moved directory are not the bundle's.
        fs::write(dir.path("old/ui.js"), "stale").unwrap();
        quiet(&mut watcher).await;
        fs::write(&ui, "1").unwrap();
        assert_eq!(change(&mut watcher).await, vec![ui]);
    }
}
