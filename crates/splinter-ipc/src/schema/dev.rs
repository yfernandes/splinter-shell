//! Built-in `dev.*` channel payload types, for `SPLINTER_DEV=1`.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{CommandSpec, EventSpec, ephemeral};

pub(super) const EVENTS: &[EventSpec] = &[ephemeral::<DevChangedEvent>("dev.changed")];

pub(super) const COMMANDS: &[CommandSpec] = &[];

/// Published on `dev.changed` once the shell's bundle files have stopped changing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct DevChangedEvent {
    /// The bundle files (ui, stylesheets, fonts) that changed, sorted, as the shell reads them.
    pub paths: Vec<String>,
}
