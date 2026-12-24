//! inotify on the application directories.
//!
//! What is watched comes from [`plan`]:
//!
//! - every application directory that exists, and each directory below it, for `.desktop` files
//!   and for new subdirectories;
//! - for one that doesn't exist yet (a fresh `~/.local/share/applications`), the closest
//!   directory above that does, waiting for the next missing component to be created. Events
//!   there for any other name are ignored, so a busy `/usr/share` doesn't wake the service.
//!
//! The plan is applied again after every scan, so a directory that appears is picked up and one
//! that goes away drops out. The kernel wakes the service only when something happens: there is
//! no timer here. Debouncing is the caller's.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io;
use std::path::PathBuf;

use futures_lite::StreamExt;
use inotify::{EventMask, EventStream, Inotify, WatchDescriptor, WatchMask, Watches};

/// Everything that can change which entries exist, or what is in one.
///
/// `CREATE` and `MOVED_TO` are what a package manager or a symlink farm produces; `CLOSE_WRITE`
/// is a file whose content is complete (a bare `CREATE` is an empty file still being written).
const MASK: WatchMask = WatchMask::CREATE
    .union(WatchMask::DELETE)
    .union(WatchMask::MOVED_FROM)
    .union(WatchMask::MOVED_TO)
    .union(WatchMask::CLOSE_WRITE)
    .union(WatchMask::DELETE_SELF)
    .union(WatchMask::MOVE_SELF);

/// Which events on a directory matter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Filter {
    /// A `.desktop` file or a subdirectory.
    Apps,
    /// Only these names appearing: each is the next component on the way to a missing directory.
    Children(Vec<OsString>),
}

/// One directory to watch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub dir: PathBuf,
    pub filter: Filter,
}

/// Decides what to watch, given the application directories and the directories a scan read.
pub fn plan(app_dirs: &[PathBuf], walked: &[PathBuf]) -> Vec<Target> {
    let mut targets: Vec<Target> = Vec::new();
    // Two application directories can need the same one: both missing below it, or one of them.
    let mut add = |dir: PathBuf, filter: Filter| {
        let Some(known) = targets.iter_mut().find(|target| target.dir == dir) else {
            targets.push(Target { dir, filter });
            return;
        };
        match (&mut known.filter, filter) {
            // Already reports every subdirectory.
            (Filter::Apps, _) => {}
            (known, Filter::Apps) => *known = Filter::Apps,
            (Filter::Children(known), Filter::Children(more)) => known.extend(more),
        }
    };
    for root in app_dirs {
        if walked.contains(root) {
            for dir in walked.iter().filter(|dir| dir.starts_with(root)) {
                add(dir.clone(), Filter::Apps);
            }
        } else if !root.exists() {
            // `ancestors` starts with the path itself.
            let mut child = root.as_path();
            for above in root.ancestors().skip(1) {
                if above.is_dir() {
                    if let Some(name) = child.file_name() {
                        add(above.to_owned(), Filter::Children(vec![name.to_owned()]));
                    }
                    break;
                }
                child = above;
            }
        }
    }
    targets
}

/// Whether an event on a directory watched with `filter` should trigger a rescan.
pub fn relevant(filter: &Filter, mask: EventMask, name: Option<&std::ffi::OsStr>) -> bool {
    // The watch is gone or events were lost: the picture can't be trusted.
    if mask.intersects(
        EventMask::IGNORED | EventMask::Q_OVERFLOW | EventMask::DELETE_SELF | EventMask::MOVE_SELF,
    ) {
        return true;
    }
    match (filter, name) {
        (Filter::Apps, Some(name)) => {
            mask.contains(EventMask::ISDIR) || name.as_encoded_bytes().ends_with(b".desktop")
        }
        (Filter::Children(children), Some(name)) => children.iter().any(|child| child == name),
        _ => false,
    }
}

/// The inotify instance and what it currently watches.
pub struct Watcher {
    watches: Watches,
    events: EventStream<Vec<u8>>,
    active: HashMap<WatchDescriptor, Filter>,
}

impl Watcher {
    pub fn new() -> io::Result<Self> {
        let inotify = Inotify::init()?;
        let watches = inotify.watches();
        let events = inotify.into_event_stream(vec![0; 4096])?;
        Ok(Self {
            watches,
            events,
            active: HashMap::new(),
        })
    }

    /// Makes the watched set equal to `targets`. Returns whether another scan is due: a missing
    /// directory appeared or a scanned one is already gone, or a directory is watched for the
    /// first time, so nothing would have told us of a change between its scan and now. That
    /// settles: the next scan finds the same directories, already watched.
    pub fn apply(&mut self, targets: &[Target]) -> bool {
        let mut again = false;
        let mut active = HashMap::new();
        for target in targets {
            match self.watches.add(&target.dir, MASK) {
                Ok(wd) => {
                    again |= match &target.filter {
                        Filter::Apps => self.active.get(&wd) != Some(&Filter::Apps),
                        Filter::Children(names) => {
                            names.iter().any(|name| target.dir.join(name).exists())
                        }
                    };
                    active.insert(wd, target.filter.clone());
                }
                Err(err) if err.kind() == io::ErrorKind::NotFound => again = true,
                Err(err) => tracing::warn!("apps: not watching {}: {err}", target.dir.display()),
            }
        }
        for stale in self.active.keys().filter(|wd| !active.contains_key(*wd)) {
            // Already gone if the directory was deleted.
            let _ = self.watches.remove(stale.clone());
        }
        self.active = active;
        again
    }

    /// Waits for an event that calls for a rescan. Cancel safe.
    pub async fn changed(&mut self) -> io::Result<()> {
        loop {
            let Some(event) = self.events.next().await else {
                return Err(io::Error::other("the inotify stream ended"));
            };
            let event = event?;
            let Some(filter) = self.active.get(&event.wd) else {
                // A watch we already removed.
                continue;
            };
            if relevant(filter, event.mask, event.name.as_deref()) {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::time::Duration;

    use super::*;
    use crate::icons::testutil::TempDir;

    fn target(dir: PathBuf, filter: Filter) -> Target {
        Target { dir, filter }
    }

    #[test]
    fn plan_watches_existing_directories_and_their_children() {
        let dir = TempDir::new("watch-plan");
        let root = dir.path().join("applications");
        let sub = root.join("kde");
        std::fs::create_dir_all(&sub).unwrap();
        let plan = plan(std::slice::from_ref(&root), &[root.clone(), sub.clone()]);
        assert_eq!(
            plan,
            [target(root, Filter::Apps), target(sub, Filter::Apps)]
        );
    }

    #[test]
    fn plan_waits_for_a_missing_directory_at_its_closest_parent() {
        let dir = TempDir::new("watch-missing");
        let share = dir.path().join("share");
        std::fs::create_dir(&share).unwrap();
        let root = share.join("applications");
        let deeper = dir.path().join("a/b/applications");
        let plan = plan(&[root, deeper], &[]);
        assert_eq!(
            plan,
            [
                target(share, Filter::Children(vec!["applications".into()])),
                target(dir.path().to_owned(), Filter::Children(vec!["a".into()])),
            ]
        );
    }

    #[test]
    fn missing_directories_with_the_same_parent_are_all_waited_for() {
        let dir = TempDir::new("watch-siblings");
        let base = dir.path().to_owned();
        let roots = ["one", "two"].map(|name| base.join(name).join("applications"));
        assert_eq!(
            plan(&roots, &[]),
            [target(
                base.clone(),
                Filter::Children(vec!["one".into(), "two".into()])
            )]
        );
        // A directory that is itself read keeps the wider filter, whichever comes first.
        let roots = [base.join("missing/applications"), base.clone()];
        assert_eq!(
            plan(&roots, std::slice::from_ref(&base)),
            [target(base, Filter::Apps)]
        );
    }

    #[test]
    fn plan_ignores_a_directory_that_exists_but_could_not_be_read() {
        let dir = TempDir::new("watch-unreadable");
        let root = dir.path().join("applications");
        std::fs::create_dir(&root).unwrap();
        assert_eq!(plan(&[root], &[]), []);
    }

    #[test]
    fn filters_pick_the_events_that_matter() {
        let desktop = Some(OsStr::new("a.desktop"));
        let other = Some(OsStr::new("a.txt"));
        assert!(relevant(&Filter::Apps, EventMask::CLOSE_WRITE, desktop));
        assert!(!relevant(&Filter::Apps, EventMask::CLOSE_WRITE, other));
        assert!(relevant(
            &Filter::Apps,
            EventMask::CREATE | EventMask::ISDIR,
            other
        ));
        let child = Filter::Children(vec!["applications".into()]);
        assert!(relevant(
            &child,
            EventMask::CREATE | EventMask::ISDIR,
            Some(OsStr::new("applications"))
        ));
        assert!(!relevant(
            &child,
            EventMask::CREATE,
            Some(OsStr::new("other"))
        ));
        // Lost events and removed watches always count.
        assert!(relevant(&child, EventMask::Q_OVERFLOW, None));
        assert!(relevant(&Filter::Apps, EventMask::IGNORED, None));
    }

    async fn changed(watcher: &mut Watcher) -> bool {
        tokio::time::timeout(Duration::from_secs(5), watcher.changed())
            .await
            .is_ok_and(|r| r.is_ok())
    }

    #[tokio::test(flavor = "current_thread")]
    async fn sees_a_file_a_subdirectory_and_a_directory_that_did_not_exist() {
        let dir = TempDir::new("watch-live");
        let share = dir.path().join("share");
        std::fs::create_dir(&share).unwrap();
        let root = share.join("applications");

        let mut watcher = Watcher::new().unwrap();
        let again = watcher.apply(&plan(std::slice::from_ref(&root), &[]));
        assert!(!again);

        // The directory appears.
        std::fs::create_dir(&root).unwrap();
        assert!(changed(&mut watcher).await, "directory creation");
        let walked = vec![root.clone()];
        watcher.apply(&plan(std::slice::from_ref(&root), &walked));

        // A file.
        std::fs::write(root.join("a.desktop"), "x").unwrap();
        assert!(changed(&mut watcher).await, "file");

        // Noise is skipped, so the next thing that wakes it is the subdirectory.
        std::fs::write(root.join("notes.txt"), "x").unwrap();
        std::fs::create_dir(root.join("sub")).unwrap();
        assert!(changed(&mut watcher).await, "subdirectory");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_directory_created_before_the_watch_is_noticed_by_apply() {
        let dir = TempDir::new("watch-race");
        let root = dir.path().join("applications");
        let missing = [target(
            dir.path().to_owned(),
            Filter::Children(vec!["applications".into()]),
        )];
        std::fs::create_dir(&root).unwrap();
        let mut watcher = Watcher::new().unwrap();
        assert!(watcher.apply(&missing));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_newly_watched_directory_asks_for_one_more_scan() {
        // Whatever was installed between its scan and the watch raised no event.
        let dir = TempDir::new("watch-first");
        let root = dir.path().to_owned();
        let targets = plan(std::slice::from_ref(&root), std::slice::from_ref(&root));
        let mut watcher = Watcher::new().unwrap();
        assert!(watcher.apply(&targets), "first time");
        assert!(!watcher.apply(&targets), "settled");
    }
}
