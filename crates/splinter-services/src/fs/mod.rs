//! Directory listing and change watching: `fs.list`, `fs.watch`, `fs.unwatch` and the
//! ephemeral `fs.changed`.
//!
//! - **`fs.list`** runs on the blocking pool, so a large or slow tree never holds up the services
//!   thread, and each listing is its own task, so one does not queue behind another. A listing
//!   that takes longer than [`LIST_TIMEOUT`] (a hung network mount) is told to stop and answered
//!   with an error. What is listed, and what is skipped on the way, is in [`list`].
//! - **`fs.watch`** and **`fs.unwatch`** are counted per path and debounced; see [`watch`]. The
//!   reply is `ok: false` for a path that can't be watched, and an error when the user's inotify
//!   watch limit is used up.
//! - **`fs.changed`** is ephemeral: it says that something changed, so a late subscriber is told
//!   nothing and a crashed service publishes nothing.
//!
//! Without inotify (the instance couldn't be created) listing still works and every watch is
//! answered with `ok: false`.
//!
//! `~` is not expanded, as in zig-shell: the shell gives absolute paths. A relative path is taken
//! against the working directory of the process.

pub mod list;
pub mod watch;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use splinter_ipc::schema::fs::{FsChangedEvent, FsListArgs, FsListReply, FsWatchArgs};
use splinter_ipc::schema::shell::OkReply;
use splinter_ipc::{ErrorCode, ErrorPayload};
use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::ctx::{Command, Commands, ServiceCtx, ServiceResult};
use crate::runtime::{Backoff, Service};
use list::{Filter, Limits};
use watch::{WatchError, Watcher};

const CHANGED: &str = "fs.changed";
const LIST: &str = "fs.list";
const WATCH: &str = "fs.watch";
const UNWATCH: &str = "fs.unwatch";

/// How long one listing gets.
const LIST_TIMEOUT: Duration = Duration::from_secs(20);

/// Declares the service: one ephemeral event and three commands.
pub fn service() -> Service {
    Service::new("fs", run)
        .ephemeral(CHANGED)
        .command(LIST)
        .command(WATCH)
        .command(UNWATCH)
        // Only a failing inotify read ends a run; a path that can't be listed or watched is a reply.
        .restart(Backoff::default())
}

async fn run(ctx: ServiceCtx, mut commands: Commands) -> ServiceResult {
    let mut watcher = match Watcher::new() {
        Ok(watcher) => Some(watcher),
        Err(err) => {
            tracing::warn!("fs: no inotify, fs.watch is disabled: {err}");
            None
        }
    };
    let mut lists: JoinSet<()> = JoinSet::new();
    loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(command) => accept(&ctx, command, watcher.as_mut(), &mut lists),
                None => return Ok(()),
            },
            paths = changed(watcher.as_mut()) => {
                for path in paths? {
                    // A path that isn't UTF-8 can't be named in the event; the key came from a
                    // JSON string, so this does not happen.
                    if let Some(path) = path.to_str() {
                        ctx.publish(CHANGED, &FsChangedEvent { path: path.to_owned() });
                    }
                }
            }
            Some(done) = lists.join_next(), if !lists.is_empty() => {
                if let Err(err) = done {
                    // The command inside was dropped, and so answered with an error.
                    tracing::error!("fs.list task failed: {err}");
                }
            }
        }
    }
}

async fn changed(watcher: Option<&mut Watcher>) -> std::io::Result<Vec<std::path::PathBuf>> {
    match watcher {
        Some(watcher) => watcher.next_change().await,
        None => std::future::pending().await,
    }
}

fn accept(
    ctx: &ServiceCtx,
    command: Command,
    watcher: Option<&mut Watcher>,
    lists: &mut JoinSet<()>,
) {
    match command.channel() {
        LIST => match command.args::<FsListArgs>() {
            Ok(args) => {
                let ctx = ctx.clone();
                lists.spawn_local(async move {
                    let reply = list_reply(args).await;
                    match reply {
                        Ok(reply) => ctx.reply(command, &reply),
                        Err(error) => ctx.fail(command, error),
                    }
                });
            }
            Err(err) => ctx.fail(command, err),
        },
        WATCH => match command.args::<FsWatchArgs>() {
            Ok(args) => match watcher.map(|watcher| watcher.watch(&args.path)) {
                Some(Ok(ok)) => ctx.reply(command, &OkReply { ok }),
                Some(Err(WatchError::Limit)) => ctx.fail(command, limit_reached(&args.path)),
                None => ctx.reply(command, &OkReply { ok: false }),
            },
            Err(err) => ctx.fail(command, err),
        },
        UNWATCH => match command.args::<FsWatchArgs>() {
            Ok(args) => {
                if let Some(watcher) = watcher {
                    watcher.unwatch(&args.path);
                }
                // As zig-shell: a path that wasn't watched is not a failure.
                ctx.reply(command, &OkReply { ok: true });
            }
            Err(err) => ctx.fail(command, err),
        },
        other => {
            let message = format!("'{other}' is not an fs command");
            ctx.fail(
                command,
                ErrorPayload {
                    code: ErrorCode::UnknownCommand,
                    message,
                },
            );
        }
    }
}

fn limit_reached(path: &str) -> ErrorPayload {
    ErrorPayload {
        code: ErrorCode::Internal,
        message: format!(
            "cannot watch '{path}': the inotify watch limit is reached (fs.inotify.max_user_watches)"
        ),
    }
}

/// Lists on the blocking pool, giving up after [`LIST_TIMEOUT`].
async fn list_reply(args: FsListArgs) -> Result<FsListReply, ErrorPayload> {
    let cancel = Arc::new(AtomicBool::new(false));
    let job = {
        let cancel = Arc::clone(&cancel);
        tokio::task::spawn_blocking(move || {
            let filter = Filter::parse(args.filter.as_deref());
            let listing = list::list(
                Path::new(&args.path),
                args.recursive.unwrap_or(false),
                filter,
                Limits::default(),
                &cancel,
            );
            if listing.incomplete && !cancel.load(Ordering::Relaxed) {
                tracing::warn!(
                    "fs.list {}: stopped at {} entries",
                    args.path,
                    listing.entries.len()
                );
            }
            FsListReply {
                entries: listing.entries,
            }
        })
    };
    match timeout(LIST_TIMEOUT, job).await {
        Ok(Ok(reply)) => Ok(reply),
        Ok(Err(err)) => Err(internal(format!("listing failed: {err}"))),
        Err(_) => {
            cancel.store(true, Ordering::Relaxed);
            Err(internal("listing timed out".to_owned()))
        }
    }
}

fn internal(message: String) -> ErrorPayload {
    ErrorPayload {
        code: ErrorCode::Internal,
        message,
    }
}
