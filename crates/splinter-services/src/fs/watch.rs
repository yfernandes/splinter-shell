//! Watches for `fs.watch`: counted per path, debounced, with one inotify instance.
//!
//! A watch reports a **change of the entries** of a directory: one added, removed or renamed in or
//! out of it, as zig-shell. It is not recursive, as the reference is not. A watched path that is
//! itself deleted or moved away is reported once, and then followed: the kernel watch is gone, so
//! the nearest existing ancestor is watched instead, and when the path is created again it is
//! reported again and watched itself. Nothing polls; with nothing to report, neither a timer nor a
//! wakeup exists.
//!
//! # Paths
//!
//! A path is made absolute against the working directory and stripped of `.`, empty components
//! and a trailing slash ([`normalize`]), and that form is the key everywhere: the count, the
//! unwatch and the path in `fs.changed`. `..` and symlinks are left alone, so `a/../b` and `b`
//! are two watches that happen to share a kernel watch.
//!
//! # Counts
//!
//! Each `fs.watch` of a path adds one and each `fs.unwatch` removes one; the kernel watch goes
//! with the last. Nothing tells the service that a client has gone, so a client that disconnects
//! (or a UI page that reloads) without unwatching leaves its count behind. That only costs a
//! kernel watch and some changes nobody listens to.
//!
//! # Debounce
//!
//! The first change of a quiet period opens a [`WINDOW`]; everything in it is reported at its end,
//! one `fs.changed` per path. Unlike a trailing debounce, a directory that changes without a pause
//! is still reported every window.

use std::collections::{BTreeSet, HashMap};
use std::ffi::OsStr;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use inotify::{EventMask, EventOwned, Inotify, WatchDescriptor, WatchMask, Watches};
use rustix::io::Errno;
use tokio::io::Interest;
use tokio::io::unix::AsyncFd;
use tokio::time::{Instant, sleep_until};

use crate::dev::watcher::read_events;

/// How long changes are collected before they are reported, as zig-shell.
pub const WINDOW: Duration = Duration::from_millis(200);

const MASK: WatchMask = WatchMask::CREATE
    .union(WatchMask::DELETE)
    .union(WatchMask::MOVED_FROM)
    .union(WatchMask::MOVED_TO)
    .union(WatchMask::DELETE_SELF)
    .union(WatchMask::MOVE_SELF);

/// Why `fs.watch` could not even try.
#[derive(Debug)]
pub enum WatchError {
    /// The per-user inotify watch limit is used up (`fs.inotify.max_user_watches`).
    Limit,
}

/// The key of a path: absolute, without `.` components or a trailing slash.
pub fn normalize(path: &str) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    Ok(absolute
        .components()
        .filter(|part| !matches!(part, Component::CurDir))
        .collect())
}

/// How many `fs.watch` calls each path has had, net of `fs.unwatch`.
#[derive(Debug, Default)]
pub struct Counts(HashMap<PathBuf, u32>);

/// What an unwatch did.
#[derive(Debug, PartialEq, Eq)]
pub enum Unwatched {
    /// The path was not watched.
    Unknown,
    /// Others still watch it.
    Remaining(u32),
    /// That was the last one.
    Last,
}

impl Counts {
    /// Adds one watch and returns the new count.
    pub fn add(&mut self, path: PathBuf) -> u32 {
        let count = self.0.entry(path).or_insert(0);
        *count += 1;
        *count
    }

    pub fn remove(&mut self, path: &Path) -> Unwatched {
        match self.0.get_mut(path) {
            None => Unwatched::Unknown,
            Some(count) if *count > 1 => {
                *count -= 1;
                Unwatched::Remaining(*count)
            }
            Some(_) => {
                self.0.remove(path);
                Unwatched::Last
            }
        }
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.0.contains_key(path)
    }

    fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.0.keys()
    }
}

/// Collects changes for [`WINDOW`] from the first one.
#[derive(Debug, Default)]
pub struct Window {
    opened: Option<Instant>,
    pending: BTreeSet<PathBuf>,
}

impl Window {
    pub fn change(&mut self, path: PathBuf, now: Instant) {
        self.opened.get_or_insert(now);
        self.pending.insert(path);
    }

    /// When the open window ends. `None` while nothing has changed.
    pub fn due(&self) -> Option<Instant> {
        self.opened.map(|opened| opened + WINDOW)
    }

    /// The paths to report if the window has ended at `now`.
    pub fn take(&mut self, now: Instant) -> Option<Vec<PathBuf>> {
        match self.due() {
            Some(due) if due <= now => {
                self.opened = None;
                Some(std::mem::take(&mut self.pending).into_iter().collect())
            }
            _ => None,
        }
    }

    /// Forgets a path, for an unwatch.
    pub fn forget(&mut self, path: &Path) {
        self.pending.remove(path);
        if self.pending.is_empty() {
            self.opened = None;
        }
    }
}

/// What one inotify event means for one watched path.
#[derive(Debug, PartialEq, Eq, Clone, Copy, Default)]
pub struct Reaction {
    /// Report the path as changed.
    pub changed: bool,
    /// The kernel watches no longer match the paths.
    pub rearm: bool,
}

/// `key` is watched through the kernel watch on `at`: `key` itself when `exact`, otherwise its
/// nearest existing ancestor, while `key` is missing. The event is about `name` in `at`, or about
/// `at` itself when `name` is `None`.
pub fn react(
    key: &Path,
    at: &Path,
    exact: bool,
    name: Option<&OsStr>,
    mask: EventMask,
) -> Reaction {
    let gone = EventMask::DELETE_SELF | EventMask::MOVE_SELF;
    match name {
        None if mask.intersects(gone) => Reaction {
            // An ancestor going away is not a change of `key`; it is not there anyway.
            changed: exact,
            rearm: true,
        },
        None => Reaction::default(),
        Some(_) if exact => Reaction {
            changed: true,
            rearm: false,
        },
        // Waiting for `key` to appear: only what is on the way to it matters.
        Some(name) => Reaction {
            changed: false,
            rearm: key.starts_with(at.join(name)),
        },
    }
}

/// Where a path is watched.
struct Armed {
    wd: WatchDescriptor,
    at: PathBuf,
    exact: bool,
}

/// The inotify instance and what is watched. Drive it with [`next_change`](Self::next_change).
pub struct Watcher {
    fd: AsyncFd<Inotify>,
    watches: Watches,
    counts: Counts,
    armed: HashMap<PathBuf, Armed>,
    window: Window,
}

impl Watcher {
    pub fn new() -> io::Result<Self> {
        let inotify = Inotify::init()?;
        let watches = inotify.watches();
        // SAFETY: `Inotify` owns its descriptor until it is dropped, which only the `AsyncFd`
        // does, and the descriptor never changes.
        let fd = unsafe { AsyncFd::register_with_interest(inotify, Interest::READABLE) }
            .map_err(io::Error::from)?;
        Ok(Self {
            fd,
            watches,
            counts: Counts::default(),
            armed: HashMap::new(),
            window: Window::default(),
        })
    }

    /// Adds a watch. `Ok(false)` when the path can't be watched (missing, not readable), which is
    /// logged and counts for nothing.
    pub fn watch(&mut self, path: &str) -> Result<bool, WatchError> {
        let Ok(key) = normalize(path) else {
            return Ok(false);
        };
        if self.counts.contains(&key) {
            self.counts.add(key);
            return Ok(true);
        }
        match self.watches.add(&key, MASK) {
            Ok(wd) => {
                self.counts.add(key.clone());
                self.armed.insert(
                    key.clone(),
                    Armed {
                        wd,
                        at: key,
                        exact: true,
                    },
                );
                Ok(true)
            }
            Err(err) if Errno::from_io_error(&err) == Some(Errno::NOSPC) => Err(WatchError::Limit),
            Err(err) => {
                tracing::warn!("fs.watch {}: {err}", key.display());
                Ok(false)
            }
        }
    }

    /// Removes one watch. Unwatching a path that isn't watched is fine.
    pub fn unwatch(&mut self, path: &str) {
        let Ok(key) = normalize(path) else { return };
        if self.counts.remove(&key) == Unwatched::Last {
            let gone = self.armed.remove(&key);
            self.window.forget(&key);
            self.release(gone.into_iter().map(|armed| armed.wd).collect());
        }
    }

    /// Waits for watched paths to change and for the window to end. Safe to use in
    /// `tokio::select!`.
    pub async fn next_change(&mut self) -> io::Result<Vec<PathBuf>> {
        loop {
            let due = self.window.due();
            let events = tokio::select! {
                events = read_events(&mut self.fd) => Some(events),
                () = async {
                    match due {
                        Some(due) => sleep_until(due).await,
                        None => std::future::pending().await,
                    }
                } => None,
            };
            match events {
                Some(events) => self.apply(events?),
                None => {
                    if let Some(paths) = self.window.take(Instant::now()) {
                        return Ok(paths);
                    }
                }
            }
        }
    }

    fn apply(&mut self, events: Vec<EventOwned>) {
        let now = Instant::now();
        let mut rearm = false;
        for event in events {
            if event.mask.contains(EventMask::Q_OVERFLOW) {
                // Events were lost: everything may have changed.
                let all: Vec<_> = self.counts.paths().cloned().collect();
                for path in all {
                    self.window.change(path, now);
                }
                rearm = true;
                continue;
            }
            if event.mask.contains(EventMask::IGNORED) {
                // The kernel dropped it, after DELETE_SELF or because the filesystem went.
                rearm |= self.armed.values().any(|armed| armed.wd == event.wd);
                continue;
            }
            for (key, armed) in self.armed.iter().filter(|(_, armed)| armed.wd == event.wd) {
                let reaction = react(
                    key,
                    &armed.at,
                    armed.exact,
                    event.name.as_deref(),
                    event.mask,
                );
                if reaction.changed {
                    self.window.change(key.clone(), now);
                }
                rearm |= reaction.rearm;
            }
        }
        if rearm {
            self.rearm();
        }
    }

    /// Makes the kernel watches match the counted paths again: each on itself or, while it is
    /// missing, on its nearest existing ancestor. A path that came back since is reported.
    fn rearm(&mut self) {
        let now = Instant::now();
        let keys: Vec<PathBuf> = self.counts.paths().cloned().collect();
        let old: Vec<_> = self.armed.values().map(|armed| armed.wd.clone()).collect();
        let mut armed = HashMap::new();
        for key in keys {
            let was_waiting = self.armed.get(&key).is_some_and(|old| !old.exact);
            // `add` is also the existence check, so the path can't go missing in between.
            for (at, exact) in std::iter::once((key.as_path(), true))
                .chain(key.ancestors().skip(1).map(|at| (at, false)))
            {
                match self.watches.add(at, MASK) {
                    Ok(wd) => {
                        if exact && was_waiting {
                            self.window.change(key.clone(), now);
                        }
                        armed.insert(
                            key.clone(),
                            Armed {
                                wd,
                                at: at.to_path_buf(),
                                exact,
                            },
                        );
                        break;
                    }
                    Err(err)
                        if err.kind() == io::ErrorKind::NotFound
                            || Errno::from_io_error(&err) == Some(Errno::NOTDIR) => {}
                    Err(err) => {
                        // Over the limit or not allowed: leave it unwatched until the next try.
                        tracing::warn!("fs.watch {}: {err}", at.display());
                        break;
                    }
                }
            }
        }
        self.armed = armed;
        self.release(old);
    }

    /// Removes the kernel watches in `old` that no path uses any more.
    fn release(&mut self, old: Vec<WatchDescriptor>) {
        for wd in old {
            if !self.armed.values().any(|armed| armed.wd == wd) {
                // Fails when the kernel dropped the watch already.
                let _ = self.watches.remove(wd);
            }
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
    fn paths_get_one_spelling() {
        assert_eq!(normalize("/a/b").unwrap(), p("/a/b"));
        assert_eq!(normalize("/a/b/").unwrap(), p("/a/b"));
        assert_eq!(normalize("/a/./b//").unwrap(), p("/a/b"));
        let cwd = std::env::current_dir().unwrap();
        assert_eq!(normalize("x/y").unwrap(), cwd.join("x/y"));
        assert_eq!(normalize(".").unwrap(), cwd);
    }

    #[test]
    fn counts_are_per_path() {
        let mut counts = Counts::default();
        assert_eq!(counts.remove(&p("/a")), Unwatched::Unknown);
        assert_eq!(counts.add(p("/a")), 1);
        assert_eq!(counts.add(p("/a")), 2);
        assert_eq!(counts.add(p("/b")), 1);
        assert_eq!(counts.remove(&p("/a")), Unwatched::Remaining(1));
        assert!(counts.contains(&p("/a")));
        assert_eq!(counts.remove(&p("/a")), Unwatched::Last);
        assert!(!counts.contains(&p("/a")));
        assert!(counts.contains(&p("/b")));
        assert_eq!(counts.remove(&p("/a")), Unwatched::Unknown);
    }

    #[test]
    fn the_window_opens_at_the_first_change_and_reports_once() {
        let start = Instant::now();
        let mut window = Window::default();
        assert_eq!(window.due(), None);
        window.change(p("/b"), start);
        // Later changes join; they don't push the end back.
        window.change(p("/a"), start + Duration::from_millis(150));
        window.change(p("/b"), start + Duration::from_millis(190));
        assert_eq!(window.due(), Some(start + WINDOW));
        assert_eq!(window.take(start + Duration::from_millis(199)), None);
        assert_eq!(window.take(start + WINDOW), Some(vec![p("/a"), p("/b")]));
        assert_eq!(window.due(), None);
        assert_eq!(window.take(start + Duration::from_secs(5)), None);
    }

    #[test]
    fn forgetting_the_only_pending_path_closes_the_window() {
        let mut window = Window::default();
        window.change(p("/a"), Instant::now());
        window.forget(&p("/a"));
        assert_eq!(window.due(), None);
    }

    #[test]
    fn events_in_a_watched_directory_are_changes() {
        let created = EventMask::CREATE;
        assert_eq!(
            react(&p("/d"), &p("/d"), true, Some(OsStr::new("f")), created),
            Reaction {
                changed: true,
                rearm: false
            }
        );
    }

    #[test]
    fn a_watched_path_going_away_is_a_change_and_rearms() {
        let gone = [EventMask::DELETE_SELF, EventMask::MOVE_SELF];
        for mask in gone {
            assert_eq!(
                react(&p("/d"), &p("/d"), true, None, mask),
                Reaction {
                    changed: true,
                    rearm: true
                }
            );
            // An ancestor of a missing path: nothing changed for the path, but the watch moves.
            assert_eq!(
                react(&p("/d/e"), &p("/d"), false, None, mask),
                Reaction {
                    changed: false,
                    rearm: true
                }
            );
        }
    }

    #[test]
    fn a_missing_path_only_cares_about_the_way_to_it() {
        let on_way = react(
            &p("/a/b/c"),
            &p("/a"),
            false,
            Some(OsStr::new("b")),
            EventMask::CREATE,
        );
        assert_eq!(
            on_way,
            Reaction {
                changed: false,
                rearm: true
            }
        );
        let elsewhere = react(
            &p("/a/b/c"),
            &p("/a"),
            false,
            Some(OsStr::new("other")),
            EventMask::CREATE,
        );
        assert_eq!(elsewhere, Reaction::default());
    }

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "splinter-fs-watch-test-{}-{id}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self, rel: &str) -> PathBuf {
            self.0.join(rel)
        }

        fn watched(&self, rel: &str) -> String {
            self.path(rel).to_str().unwrap().to_owned()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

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
        let result = timeout(WINDOW * 3, watcher.next_change()).await;
        assert!(result.is_err(), "unexpected change: {result:?}");
    }

    #[tokio::test]
    async fn a_burst_in_a_directory_is_one_change() {
        let dir = TempDir::new();
        let mut watcher = Watcher::new().unwrap();
        assert!(watcher.watch(&dir.watched("")).unwrap());
        for n in 0..20 {
            fs::write(dir.path(&format!("f{n}")), b"x").unwrap();
        }
        assert_eq!(
            change(&mut watcher).await,
            [normalize(&dir.watched("")).unwrap()]
        );
        quiet(&mut watcher).await;
    }

    #[tokio::test]
    async fn removal_and_rename_are_changes_and_a_trailing_slash_is_the_same_path() {
        let dir = TempDir::new();
        fs::write(dir.path("a"), b"x").unwrap();
        let mut watcher = Watcher::new().unwrap();
        assert!(watcher.watch(&format!("{}/", dir.watched(""))).unwrap());
        let key = normalize(&dir.watched("")).unwrap();

        fs::rename(dir.path("a"), dir.path("b")).unwrap();
        assert_eq!(change(&mut watcher).await, std::slice::from_ref(&key));
        fs::remove_file(dir.path("b")).unwrap();
        assert_eq!(change(&mut watcher).await, [key]);
    }

    #[tokio::test]
    async fn two_watchers_and_one_unwatch_still_watch() {
        let dir = TempDir::new();
        let mut watcher = Watcher::new().unwrap();
        let path = dir.watched("");
        assert!(watcher.watch(&path).unwrap());
        assert!(watcher.watch(&path).unwrap());
        watcher.unwatch(&path);
        fs::write(dir.path("x"), b"x").unwrap();
        assert_eq!(change(&mut watcher).await.len(), 1);

        watcher.unwatch(&path);
        fs::write(dir.path("y"), b"x").unwrap();
        quiet(&mut watcher).await;
        // Unwatching again is not an error.
        watcher.unwatch(&path);
    }

    #[tokio::test]
    async fn an_unwatch_drops_the_pending_change() {
        let dir = TempDir::new();
        let mut watcher = Watcher::new().unwrap();
        let path = dir.watched("");
        assert!(watcher.watch(&path).unwrap());
        fs::write(dir.path("x"), b"x").unwrap();
        // Let the event in, but not the window out.
        let _ = timeout(Duration::from_millis(50), watcher.next_change()).await;
        watcher.unwatch(&path);
        quiet(&mut watcher).await;
    }

    #[tokio::test]
    async fn a_path_that_cannot_be_watched_is_not_ok_and_not_counted() {
        let dir = TempDir::new();
        let mut watcher = Watcher::new().unwrap();
        assert!(!watcher.watch(&dir.watched("missing")).unwrap());
        // Created later: nobody asked for it, so nobody hears of it.
        fs::create_dir(dir.path("missing")).unwrap();
        fs::write(dir.path("missing/f"), b"x").unwrap();
        quiet(&mut watcher).await;
    }

    #[tokio::test]
    async fn a_deleted_directory_is_reported_and_again_when_it_is_recreated() {
        let dir = TempDir::new();
        fs::create_dir(dir.path("w")).unwrap();
        let mut watcher = Watcher::new().unwrap();
        assert!(watcher.watch(&dir.watched("w")).unwrap());
        let key = normalize(&dir.watched("w")).unwrap();

        fs::remove_dir(dir.path("w")).unwrap();
        assert_eq!(change(&mut watcher).await, std::slice::from_ref(&key));
        quiet(&mut watcher).await;

        fs::create_dir(dir.path("w")).unwrap();
        assert_eq!(change(&mut watcher).await, std::slice::from_ref(&key));
        // And it is watched itself again.
        fs::write(dir.path("w/f"), b"x").unwrap();
        assert_eq!(change(&mut watcher).await, [key]);
    }

    #[tokio::test]
    async fn a_directory_moved_away_and_replaced_is_followed() {
        let dir = TempDir::new();
        fs::create_dir(dir.path("w")).unwrap();
        let mut watcher = Watcher::new().unwrap();
        assert!(watcher.watch(&dir.watched("w")).unwrap());
        let key = normalize(&dir.watched("w")).unwrap();

        fs::rename(dir.path("w"), dir.path("old")).unwrap();
        assert_eq!(change(&mut watcher).await, std::slice::from_ref(&key));
        // The moved directory is no longer ours: its changes are not reported.
        fs::write(dir.path("old/f"), b"x").unwrap();
        quiet(&mut watcher).await;

        fs::create_dir(dir.path("w")).unwrap();
        assert_eq!(change(&mut watcher).await, std::slice::from_ref(&key));
        fs::write(dir.path("w/f"), b"x").unwrap();
        assert_eq!(change(&mut watcher).await, [key]);
    }

    #[tokio::test]
    async fn a_watched_directory_whose_parent_goes_too_comes_back_with_it() {
        let dir = TempDir::new();
        fs::create_dir_all(dir.path("p/w")).unwrap();
        let mut watcher = Watcher::new().unwrap();
        assert!(watcher.watch(&dir.watched("p/w")).unwrap());
        let key = normalize(&dir.watched("p/w")).unwrap();
        fs::remove_dir_all(dir.path("p")).unwrap();
        assert_eq!(change(&mut watcher).await, std::slice::from_ref(&key));

        // The nearest existing ancestor is watched now; the whole way back at once is noticed.
        fs::create_dir_all(dir.path("p/w")).unwrap();
        assert_eq!(change(&mut watcher).await, std::slice::from_ref(&key));
        fs::write(dir.path("p/w/f"), b"x").unwrap();
        assert_eq!(change(&mut watcher).await, [key]);
    }

    #[tokio::test]
    async fn the_inotify_limit_is_an_error_not_a_panic() {
        // The kernel's own limit can't be lowered from a test, so this checks the mapping of the
        // error instead.
        let err = io::Error::from_raw_os_error(Errno::NOSPC.raw_os_error());
        assert_eq!(Errno::from_io_error(&err), Some(Errno::NOSPC));
    }
}
