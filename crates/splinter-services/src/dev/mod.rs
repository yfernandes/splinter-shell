//! Dev mode: reports a change to the shell's bundle files.
//!
//! Channel: `dev.changed`, an ephemeral event with the changed files. Runs only when
//! `SPLINTER_DEV=1`; the caller checks [`enabled`] and registers [`service`]. See [`watcher`] for
//! what counts as a change and how editors' atomic replaces and a rebuilt `dist/` are handled.
//!
//! Idle cost is nil: the service waits on one inotify fd and arms a timer only while a change is
//! being debounced.

use std::ffi::OsStr;
use std::path::PathBuf;

use splinter_ipc::schema::dev::DevChangedEvent;

use crate::ctx::{ServiceCtx, ServiceResult, Stopped};
use crate::runtime::{Backoff, Service};

pub mod watcher;

use watcher::{DEBOUNCE, Watcher};

/// The event channel.
pub const CHANGED: &str = "dev.changed";

/// Whether dev mode is on, given the value of `SPLINTER_DEV`. Only `1` turns it on.
pub fn enabled(value: Option<&OsStr>) -> bool {
    value == Some(OsStr::new("1"))
}

/// Declares the service. `files` are the bundle's ui, stylesheet and font paths.
pub fn service(files: Vec<PathBuf>) -> Service {
    Service::new("dev", move |ctx, _commands| run(ctx, files.clone()))
        .ephemeral(CHANGED)
        .restart(Backoff::default())
}

async fn run(ctx: ServiceCtx, files: Vec<PathBuf>) -> ServiceResult {
    let mut watcher = Watcher::new(&files, DEBOUNCE)?;
    tracing::info!("dev mode: watching {} bundle file(s)", files.len());
    loop {
        tokio::select! {
            biased;
            () = ctx.stopped() => return Err(Stopped.into()),
            change = watcher.next_change() => {
                let paths = change?;
                tracing::debug!("bundle changed: {paths:?}");
                let paths = paths.iter().map(|path| path.to_string_lossy().into_owned()).collect();
                ctx.publish(CHANGED, &DevChangedEvent { paths });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_turns_dev_mode_on() {
        assert!(enabled(Some(OsStr::new("1"))));
        assert!(!enabled(None));
        assert!(!enabled(Some(OsStr::new(""))));
        assert!(!enabled(Some(OsStr::new("0"))));
        assert!(!enabled(Some(OsStr::new("true"))));
    }
}
