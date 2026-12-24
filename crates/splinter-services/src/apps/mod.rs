//! Installed applications: listing, launching and counting launches.
//!
//! - **`apps.list`** is the sorted list of entries from the XDG application directories
//!   ([`scan`]): favourites, then launch count, then name ([`sort`]). Published whole, and only
//!   when it differs from the last one. Icons are file paths ([`crate::icons`]).
//! - **Changes** come from inotify ([`watch`]), debounced into one rescan. Nothing polls. A
//!   directory that doesn't exist yet is watched through its parent. The first scan and every
//!   rescan run on a blocking thread, so the services thread never reads the directories.
//! - **`apps.launch`** starts the entry detached ([`launch`]) and counts it. It replies `ok:
//!   false` for an unknown id, an `Exec` that isn't valid, an entry that needs a terminal when
//!   none is configured, or a process that couldn't start. Nothing is counted for those.
//! - **Counts** live in sqlite under `$XDG_STATE_HOME/<app_id>/` ([`db`]), read and written on
//!   blocking threads. A database that can't be opened, read or written is logged once and the
//!   service goes on: listing and launching don't depend on it, and counts then live in memory
//!   until the next start.
//!
//! No backend is needed, so there is nothing to be unavailable: before the first scan finishes
//! `apps.list` is empty.

pub mod exec;
pub mod sort;

mod db;
mod launch;
mod scan;
mod watch;

use std::collections::HashMap;
use std::future::pending;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use splinter_ipc::schema::apps::{AppEntry, AppsLaunchArgs};
use splinter_ipc::schema::shell::OkReply;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep_until};

use crate::ctx::{Commands, ServiceCtx, ServiceResult};
use crate::icons::IconResolver;
use crate::runtime::{Backoff, Service};
use db::Db;
use launch::Launch;
use scan::{App, Scan};
use watch::Watcher;

pub use scan::application_dirs;

const LIST: &str = "apps.list";
const LAUNCH: &str = "apps.launch";

/// Quiet time after the last change before rescanning. A package install touches many files.
const DEBOUNCE: Duration = Duration::from_millis(300);

/// The longest a steady stream of changes can postpone a rescan.
const MAX_WAIT: Duration = Duration::from_secs(2);

/// What the service is given.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Where the counts are kept, `$XDG_STATE_HOME/<app_id>`. `None` counts in memory only.
    pub state_dir: Option<PathBuf>,
    /// The `applications` directories, highest priority first.
    pub app_dirs: Vec<PathBuf>,
    /// Glob patterns for names that sort first. Empty unless the shell supplies them.
    pub favourites: Vec<String>,
    /// The command that runs a `Terminal=true` entry, for example `["foot", "-e"]`: the entry's
    /// own command follows. `None` refuses to launch those entries, which is more honest than
    /// starting a terminal program with no terminal.
    pub terminal: Option<Vec<String>>,
}

impl Options {
    /// Options with the application directories from the process's XDG variables.
    pub fn from_env(state_dir: Option<PathBuf>) -> Self {
        Self {
            state_dir,
            app_dirs: application_dirs(
                std::env::var_os("XDG_DATA_HOME").as_deref(),
                std::env::var_os("HOME").as_deref(),
                std::env::var_os("XDG_DATA_DIRS").as_deref(),
            ),
            favourites: Vec::new(),
            terminal: None,
        }
    }
}

/// Declares the service: one state channel and one command.
pub fn service(options: Options) -> Service {
    Service::new("apps", move |ctx, commands| {
        run(ctx, commands, options.clone())
    })
    .event(LIST, &Vec::<AppEntry>::new())
    .command(LAUNCH)
    // Only a failed blocking task can end a run; everything else degrades.
    .restart(Backoff::default())
}

/// What the service knows: the entries, the counts and how to order them.
struct State {
    apps: Vec<App>,
    counts: HashMap<String, i64>,
    favourites: Vec<String>,
}

impl State {
    /// The list as published: counts merged in, sorted.
    fn list(&self) -> Vec<AppEntry> {
        let mut list: Vec<AppEntry> = self
            .apps
            .iter()
            .map(|app| AppEntry {
                frequency: self.counts.get(&app.entry.id).copied().unwrap_or(0),
                ..app.entry.clone()
            })
            .collect();
        sort::sort_apps(&mut list, &self.favourites);
        list
    }

    fn find(&self, id: &str) -> Option<&Launch> {
        self.apps
            .iter()
            .find(|app| app.entry.id == id)
            .map(|app| &app.launch)
    }

    /// Counts a launch in memory, so the list changes at once.
    fn count_launch(&mut self, id: &str) {
        *self.counts.entry(id.to_owned()).or_insert(0) += 1;
    }

    /// Takes the database's count for `id`. Counts only go up, so an older answer doesn't win.
    fn stored(&mut self, id: &str, stored: i64) {
        let count = self.counts.entry(id.to_owned()).or_insert(0);
        *count = (*count).max(stored);
    }
}

/// When the next rescan is due.
#[derive(Default)]
struct Debounce {
    due: Option<Instant>,
    /// When the pending rescan was first asked for.
    since: Option<Instant>,
}

impl Debounce {
    fn change(&mut self, now: Instant) {
        let since = *self.since.get_or_insert(now);
        self.due = Some((now + DEBOUNCE).min(since + MAX_WAIT));
    }

    fn fired(&mut self) {
        *self = Self::default();
    }

    async fn wait(&self) {
        match self.due {
            Some(due) => sleep_until(due).await,
            None => pending().await,
        }
    }
}

type SharedDb = Arc<Mutex<Db>>;

async fn run(ctx: ServiceCtx, mut commands: Commands, options: Options) -> ServiceResult {
    let (db, counts) = open_db(options.state_dir.clone()).await?;
    let resolver = tokio::task::spawn_blocking(IconResolver::from_system).await?;
    let locales = freedesktop_desktop_entry::get_languages_from_env();
    let mut watcher = match Watcher::new() {
        Ok(watcher) => Some(watcher),
        Err(err) => {
            tracing::warn!("apps: no inotify, the list will not follow installs: {err}");
            None
        }
    };

    let mut state = State {
        apps: Vec::new(),
        counts,
        favourites: options.favourites.clone(),
    };
    let mut last: Option<Vec<AppEntry>> = None;
    let mut scans: JoinSet<Scan> = JoinSet::new();
    let mut counting: JoinSet<(String, Option<i64>)> = JoinSet::new();
    let mut debounce = Debounce::default();
    // A change that arrived while a scan was running, which may not have seen it.
    let mut stale = false;
    let mut db_warned = false;

    let start_scan = |scans: &mut JoinSet<Scan>| {
        let dirs = options.app_dirs.clone();
        let resolver = resolver.clone();
        let locales = locales.clone();
        scans.spawn_blocking(move || {
            let path = std::env::var_os("PATH");
            scan::scan(&dirs, &resolver, &locales, path.as_deref())
        });
    };
    start_scan(&mut scans);

    loop {
        tokio::select! {
            Some(done) = scans.join_next(), if !scans.is_empty() => {
                match done {
                    Ok(found) => {
                        let targets = watch::plan(&options.app_dirs, &found.walked);
                        state.apps = found.apps;
                        // A directory that changed under the scan means another one is due.
                        if let Some(watcher) = &mut watcher
                            && watcher.apply(&targets)
                        {
                            stale = true;
                        }
                        publish(&ctx, &state, &mut last);
                    }
                    Err(err) => tracing::error!("apps: a scan failed: {err}"),
                }
                if std::mem::take(&mut stale) {
                    debounce.change(Instant::now());
                }
            }
            result = async {
                match &mut watcher {
                    Some(watcher) => watcher.changed().await,
                    None => pending().await,
                }
            } => {
                match result {
                    Ok(()) => debounce.change(Instant::now()),
                    Err(err) => {
                        tracing::warn!("apps: inotify failed, the list will not follow installs: {err}");
                        watcher = None;
                    }
                }
            }
            () = debounce.wait() => {
                debounce.fired();
                if scans.is_empty() {
                    start_scan(&mut scans);
                } else {
                    stale = true;
                }
            }
            command = commands.recv() => match command {
                Some(command) => match command.channel() {
                    LAUNCH => {
                        let args = command.args::<AppsLaunchArgs>();
                        match args {
                            Ok(args) => {
                                let launched = launch_app(&state, &options, &args.id);
                                if launched {
                                    state.count_launch(&args.id);
                                    publish(&ctx, &state, &mut last);
                                    let db = db.clone();
                                    let id = args.id;
                                    counting.spawn_blocking(move || {
                                        let stored = store_launch(db.as_ref(), &id);
                                        (id, stored)
                                    });
                                }
                                ctx.reply(command, &OkReply { ok: launched });
                            }
                            Err(err) => ctx.fail(command, err),
                        }
                    }
                    other => {
                        tracing::error!("apps was given the command '{other}'");
                        // Dropping it answers with an error.
                    }
                },
                None => return Ok(()),
            },
            Some(done) = counting.join_next(), if !counting.is_empty() => match done {
                Ok((id, Some(stored))) => {
                    state.stored(&id, stored);
                    publish(&ctx, &state, &mut last);
                }
                Ok((_, None)) => {
                    if !std::mem::replace(&mut db_warned, true) {
                        tracing::warn!("apps: launch counts are not being saved");
                    }
                }
                Err(err) => tracing::error!("apps: counting a launch failed: {err}"),
            },
        }
    }
}

/// Publishes the list if it differs from the last one published.
fn publish(ctx: &ServiceCtx, state: &State, last: &mut Option<Vec<AppEntry>>) {
    let list = state.list();
    if last.as_ref() != Some(&list) {
        ctx.publish(LIST, &list);
        *last = Some(list);
    }
}

/// Opens the database and reads the counts. Any failure is logged once and means no database.
async fn open_db(
    state_dir: Option<PathBuf>,
) -> Result<(Option<SharedDb>, HashMap<String, i64>), tokio::task::JoinError> {
    tokio::task::spawn_blocking(move || {
        let Some(dir) = state_dir else {
            tracing::warn!("apps: no state directory, launch counts are kept in memory");
            return (None, HashMap::new());
        };
        let db = match Db::open(&dir) {
            Ok(db) => db,
            Err(err) => {
                tracing::warn!(
                    "apps: launch counts are kept in memory, {}: {err}",
                    dir.display()
                );
                return (None, HashMap::new());
            }
        };
        let counts = db.counts().unwrap_or_else(|err| {
            tracing::warn!("apps: reading launch counts: {err}");
            HashMap::new()
        });
        (Some(Arc::new(Mutex::new(db))), counts)
    })
    .await
}

/// Adds a launch to the database and returns the stored count. Blocking.
fn store_launch(db: Option<&SharedDb>, id: &str) -> Option<i64> {
    let db = db?;
    let db = db.lock().ok()?;
    match db.increment(id) {
        Ok(count) => Some(count),
        Err(err) => {
            tracing::debug!("apps: storing a launch of {id}: {err}");
            None
        }
    }
}

/// Starts the entry `id`. Returns whether it started.
fn launch_app(state: &State, options: &Options, id: &str) -> bool {
    let Some(entry) = state.find(id) else {
        tracing::warn!("apps.launch: unknown id '{id}'");
        return false;
    };
    let argv = match entry.argv(options.terminal.as_deref()) {
        Ok(argv) => argv,
        Err(err) => {
            tracing::warn!("apps.launch {id}: {err}");
            return false;
        }
    };
    // Starting somewhere else is better than not starting, and `Path=` is often stale.
    let cwd = entry.path.as_deref().filter(|path| {
        let usable = Path::new(path).is_dir();
        if !usable {
            tracing::warn!(
                "apps.launch {id}: Path={} is not a directory, ignoring it",
                path.display()
            );
        }
        usable
    });
    match launch::spawn_detached(&argv, cwd) {
        Ok(()) => true,
        Err(err) => {
            tracing::warn!("apps.launch {id}: {err}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, name: &str) -> App {
        App {
            entry: AppEntry {
                id: id.to_owned(),
                name: name.to_owned(),
                exec: name.to_owned(),
                frequency: 0,
                comment: None,
                icon: None,
                generic_name: None,
                categories: Vec::new(),
                keywords: Vec::new(),
            },
            launch: Launch {
                exec: name.to_owned(),
                terminal: false,
                path: None,
                desktop_file: PathBuf::from(id),
                name: name.to_owned(),
                icon: None,
            },
        }
    }

    fn state() -> State {
        State {
            apps: vec![
                app("b.desktop", "Bravo"),
                app("a.desktop", "Alpha"),
                app("c.desktop", "Charlie"),
            ],
            counts: HashMap::new(),
            favourites: Vec::new(),
        }
    }

    fn names(state: &State) -> Vec<String> {
        state.list().into_iter().map(|e| e.name).collect()
    }

    #[test]
    fn list_is_sorted_by_count_then_name() {
        let mut state = state();
        assert_eq!(names(&state), ["Alpha", "Bravo", "Charlie"]);
        state.count_launch("c.desktop");
        state.count_launch("c.desktop");
        state.count_launch("b.desktop");
        assert_eq!(names(&state), ["Charlie", "Bravo", "Alpha"]);
        assert_eq!(state.list()[0].frequency, 2);
    }

    #[test]
    fn favourites_come_first() {
        let mut state = state();
        state.favourites = vec!["Char*".to_owned()];
        state.count_launch("a.desktop");
        assert_eq!(names(&state), ["Charlie", "Alpha", "Bravo"]);
    }

    #[test]
    fn a_stored_count_never_lowers_the_one_in_memory() {
        let mut state = state();
        state.count_launch("a.desktop");
        state.count_launch("a.desktop");
        state.stored("a.desktop", 1);
        assert_eq!(state.counts["a.desktop"], 2);
        state.stored("a.desktop", 5);
        assert_eq!(state.counts["a.desktop"], 5);
    }

    #[test]
    fn debounce_waits_for_quiet_but_not_forever() {
        let start = Instant::now();
        let mut debounce = Debounce::default();
        debounce.change(start);
        assert_eq!(debounce.due, Some(start + DEBOUNCE));
        // Each change pushes it back...
        debounce.change(start + Duration::from_millis(200));
        assert_eq!(debounce.due, Some(start + Duration::from_millis(500)));
        // ...until the cap.
        debounce.change(start + Duration::from_millis(1900));
        assert_eq!(debounce.due, Some(start + MAX_WAIT));
        debounce.fired();
        assert!(debounce.due.is_none() && debounce.since.is_none());
    }

    #[test]
    fn launching_an_unknown_id_fails() {
        assert!(!launch_app(&state(), &Options::default(), "nope.desktop"));
    }

    #[test]
    fn a_terminal_entry_is_refused_without_a_terminal() {
        let mut state = state();
        state.apps[0].launch.terminal = true;
        assert!(!launch_app(&state, &Options::default(), "b.desktop"));
    }

    #[test]
    fn a_broken_state_directory_means_no_database_not_an_error() {
        let dir = crate::icons::testutil::TempDir::new("apps-state");
        let file = dir.touch("not-a-dir");
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (db, counts) = rt.block_on(open_db(Some(file))).unwrap();
        assert!(db.is_none() && counts.is_empty());
        assert_eq!(store_launch(None, "a.desktop"), None);
    }

    /// The whole service, on the real file system under a temporary directory: the first scan,
    /// a directory that doesn't exist yet, an install, a launch and an uninstall.
    mod end_to_end {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;
        use std::time::{Duration as Wall, Instant as WallInstant};

        use serde_json::{Value, json};
        use splinter_ipc::MessageType;

        use super::*;
        use crate::icons::testutil::TempDir;
        use crate::runtime::testing::{self, Harness};

        const SECOND: Duration = Duration::from_secs(1);

        fn write_entry(dir: &Path, file: &str, name: &str, exec: &str) {
            fs::create_dir_all(dir).unwrap();
            fs::write(
                dir.join(file),
                format!("[Desktop Entry]\nType=Application\nName={name}\nExec={exec}\n"),
            )
            .unwrap();
        }

        fn list(h: &Harness) -> Vec<Value> {
            match h.broker.last_value(LIST) {
                Some(Value::Array(list)) => list.clone(),
                _ => Vec::new(),
            }
        }

        /// Settles until `done` holds. Real time passes for the blocking threads and the kernel;
        /// the paused clock is moved by hand so the debounce can fire.
        async fn until(h: &mut Harness, what: &str, done: impl Fn(&Harness) -> bool) {
            let deadline = WallInstant::now() + Wall::from_secs(15);
            while !done(h) {
                assert!(
                    WallInstant::now() < deadline,
                    "timed out waiting for {what}"
                );
                std::thread::sleep(Wall::from_millis(10));
                h.advance(SECOND).await;
            }
        }

        fn names(h: &Harness) -> Vec<String> {
            list(h)
                .iter()
                .map(|e| e["id"].as_str().unwrap().to_owned())
                .collect()
        }

        #[test]
        fn installs_launches_and_uninstalls() {
            let tmp = TempDir::new("apps-e2e");
            let system = tmp.path().join("system/applications");
            // Not created: the user directory appears later, as on a fresh account.
            let user = tmp.path().join("user/applications");
            let state = tmp.path().join("state/app");
            let marker = tmp.path().join("marker");
            write_entry(&system, "sys.desktop", "System App", "true");

            let options = Options {
                state_dir: Some(state.clone()),
                app_dirs: vec![user.clone(), system.clone()],
                ..Options::default()
            };
            testing::run(async |mut h| {
                h.register(service(options));
                h.subscribe("apps.*");
                until(&mut h, "the first scan", |h| names(h) == ["sys.desktop"]).await;

                // The directory is created, and an entry is installed in it.
                let script = tmp.path().join("app.sh");
                fs::write(
                    &script,
                    format!(
                        "#!/bin/sh\necho \"started $1\" > {m}.tmp && mv {m}.tmp {m}\n",
                        m = marker.display()
                    ),
                )
                .unwrap();
                fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
                write_entry(
                    &user,
                    "mine.desktop",
                    "My App",
                    &format!(
                        "{} \"a; touch {}/pwned\" %U",
                        script.display(),
                        tmp.path().display()
                    ),
                );
                until(&mut h, "the new entry", |h| names(h).len() == 2).await;
                assert_eq!(names(&h), ["mine.desktop", "sys.desktop"]);

                // Unknown ids and bad requests are answered, not fatal.
                h.received();
                h.command("1", "apps.launch", json!({ "id": "nope.desktop" }));
                h.settle().await;
                let replies = h.received();
                assert!(
                    replies.iter().any(|e| e.payload == json!({ "ok": false })),
                    "{replies:?}"
                );

                // Launch it: it runs, the list counts it, the database keeps it.
                h.command("2", "apps.launch", json!({ "id": "mine.desktop" }));
                until(&mut h, "the app to run", |_| marker.exists()).await;
                until(&mut h, "the count", |h| {
                    list(h)
                        .first()
                        .is_some_and(|e| e["id"] == "mine.desktop" && e["frequency"] == 1)
                })
                .await;
                let text = fs::read_to_string(&marker).unwrap();
                assert!(text.contains("started a; touch"), "{text}");
                assert!(!tmp.path().join("pwned").exists());
                let replies = h.received();
                assert!(
                    replies.iter().any(|e| e.kind == MessageType::Reply && e.payload == json!({ "ok": true })),
                    "{replies:?}"
                );
                until(&mut h, "the database", |_| {
                    Db::open(&state)
                        .and_then(|db| db.counts())
                        .is_ok_and(|c| c.get("mine.desktop") == Some(&1))
                })
                .await;

                // Uninstall.
                fs::remove_file(user.join("mine.desktop")).unwrap();
                until(&mut h, "the removal", |h| names(h) == ["sys.desktop"]).await;
            });
        }
    }
}
