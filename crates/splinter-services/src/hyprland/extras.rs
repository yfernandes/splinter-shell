//! `hyprland.keyboards` and `hyprland.options`, and the two runtime binds that keep the lock
//! state current.
//!
//! # Keyboards
//!
//! Read from `j/devices` on connect, on `activelayout`, on `configreloaded` and when one of our
//! lock-key binds fires. Hyprland has no event for caps or num lock, so that last one is the
//! only way to learn about them without polling or listening to every key.
//!
//! Hyprland has no event for a keyboard being plugged in or removed either. The one observed
//! sign is that a new keyboard makes Hyprland send `activelayout`; an unplugged one is noticed at
//! the next read. Both can lag until something above happens.
//!
//! # The lock-key binds
//!
//! With Yago's consent (2026-12-24) the service adds two runtime binds to the running Hyprland,
//! `Caps_Lock` and `Num_Lock`, and takes them away again. Each is `release`, `non_consuming`,
//! `ignore_mods` and `locked` (so it works on the lock screen), and dispatches only
//! `hl.dsp.event(...)`: Hyprland then writes `custom>>splinter-lock-keys-<tag>` on the event
//! socket. No process is started and nothing is told about which key was typed.
//!
//! Safety rules, all enforced by how the binds are made:
//!
//! - **Only our own binds are ever removed.** `hl.bind` returns a handle; we keep it in a Lua
//!   table (`__splinter_lock_binds`) inside Hyprland and remove through that handle. We never
//!   call `hl.unbind(key)`, which removes every bind on the key, the user's included (checked
//!   on 0.57.2). A bind of the user on the same key is therefore left alone and keeps working
//!   next to ours, so it needs no special case.
//! - **Every instance has its own tag** (`<pid>-<start time>`), its own pair of binds and its own
//!   event name. A second shell adds its own pair; stopping one never removes the other's, and
//!   neither wakes the other.
//! - **Leftovers from a crash** (SIGKILL, power loss of the shell) stay in Hyprland, with their
//!   handles. The next start lists the table, finds tags whose process is gone and removes
//!   exactly those. Tags of live processes, and anything that doesn't look like ours, stay.
//! - **A config reload** drops runtime binds and the Lua table with them (checked on 0.57.2), so
//!   they are added again on `configreloaded`. Adding is idempotent: an old bind of our own tag
//!   is removed first.
//! - **An orderly stop** (the service is asked to stop: SIGTERM and SIGINT of the shell, the last
//!   surface closing) removes our binds, after waiting for a request that is still out, within
//!   [`super::Config::cleanup`].
//!
//! What can't be covered: a crash leaves the pair in place until the next start, or until a
//! reload. They do nothing but send an event nobody reads.

use std::collections::BTreeMap;
use std::future::pending;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use splinter_ipc::schema::hyprland::{
    HyprlandKeyboard, HyprlandKeyboardList, HyprlandOptionValue, HyprlandOptions,
};
use tokio::task::{JoinError, JoinSet};
use tokio::time::{Instant, timeout};

use super::socket;
use super::{Config, KEYBOARDS, OPTIONS, Published, Refresh, parse, publish_changed};
use crate::ctx::ServiceCtx;

/// Name of the Lua table inside Hyprland that holds the handles of our binds.
const REGISTRY: &str = "__splinter_lock_binds";

/// What the registry listing starts with, so that an error message isn't taken for an empty list.
const REGISTRY_REPLY: &str = "registry:";

/// What `repl` runs to list the registry: ids joined with commas.
pub(super) const LIST_LUA: &str = "local o = {} for id in pairs(__splinter_lock_binds or {}) do o[#o+1] = id end table.sort(o) return \"registry:\" .. table.concat(o, \",\")";

/// Prefix of the custom event name; the tag follows.
const EVENT_PREFIX: &str = "splinter-lock-keys-";

// --- keyboards ------------------------------------------------------------------------------

/// Why a reply could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError(pub String);

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A keyboard entry as `j/devices` writes it. Only what we publish is read; the rest (address,
/// rules, model) is left out. Every field but the name may be missing.
#[derive(Deserialize)]
struct RawKeyboard {
    name: String,
    #[serde(default)]
    main: bool,
    #[serde(default)]
    layout: String,
    #[serde(default)]
    variant: String,
    #[serde(default)]
    options: String,
    #[serde(default)]
    active_layout_index: u32,
    #[serde(default)]
    active_keymap: String,
    #[serde(default, rename = "capsLock")]
    caps_lock: bool,
    #[serde(default, rename = "numLock")]
    num_lock: bool,
}

/// Parses a `j/devices` reply into the keyboards. An entry of unknown shape is left out; a reply
/// that isn't an object with a `keyboards` array is an error.
pub fn parse_keyboards(reply: &str) -> Result<HyprlandKeyboardList, ParseError> {
    let value: Value = serde_json::from_str(reply)
        .map_err(|err| ParseError(format!("j/devices is not JSON: {err}")))?;
    let entries = value
        .get("keyboards")
        .and_then(Value::as_array)
        .ok_or_else(|| ParseError("j/devices has no 'keyboards' list".to_owned()))?;
    let keyboards = entries
        .iter()
        .filter_map(|entry| serde_json::from_value::<RawKeyboard>(entry.clone()).ok())
        .map(|raw| HyprlandKeyboard {
            name: raw.name,
            main: raw.main,
            layout: raw.layout,
            variant: raw.variant,
            options: raw.options,
            active_layout_index: raw.active_layout_index,
            active_keymap: raw.active_keymap,
            caps_lock: raw.caps_lock,
            num_lock: raw.num_lock,
        })
        .collect();
    Ok(HyprlandKeyboardList { keyboards })
}

// --- options --------------------------------------------------------------------------------

/// One option's value as the schema wants it, or `None` for a shape we don't know.
///
/// Numbers keep what Hyprland wrote: a whole number is an integer, so a float option that holds
/// `0` arrives as `0`. A vector arrives as an array of numbers and becomes `"0 0"`. Colours,
/// gradients and custom values are strings already.
fn option_value(value: &Value) -> Option<HyprlandOptionValue> {
    match value {
        Value::Bool(flag) => Some(HyprlandOptionValue::Bool(*flag)),
        Value::Number(number) => number
            .as_i64()
            .map(HyprlandOptionValue::Int)
            .or_else(|| number.as_f64().map(HyprlandOptionValue::Float)),
        Value::String(text) => Some(HyprlandOptionValue::Text(text.clone())),
        Value::Array(items) if !items.is_empty() => {
            let parts: Option<Vec<String>> = items
                .iter()
                .map(|item| match item {
                    Value::Number(number) => Some(number.to_string()),
                    Value::String(text) => Some(text.clone()),
                    _ => None,
                })
                .collect();
            parts.map(|parts| HyprlandOptionValue::Text(parts.join(" ")))
        }
        _ => None,
    }
}

/// Parses a `j/descriptions` reply: an array of entries with a `name` and a `current` value. On
/// 0.57.2 they are flat; an entry that doesn't have both, or whose value has a shape we don't
/// know, is left out. Anything but an array is an error.
pub fn parse_options(reply: &str) -> Result<HyprlandOptions, ParseError> {
    let value: Value = serde_json::from_str(reply)
        .map_err(|err| ParseError(format!("j/descriptions is not JSON: {err}")))?;
    let entries = value
        .as_array()
        .ok_or_else(|| ParseError("j/descriptions is not a list".to_owned()))?;
    let mut options = BTreeMap::new();
    for entry in entries {
        let Some(name) = entry.get("name").and_then(Value::as_str) else {
            continue;
        };
        if let Some(value) = entry.get("current").and_then(option_value) {
            options.insert(name.to_owned(), value);
        }
    }
    Ok(HyprlandOptions { options })
}

// --- what an event asks for -----------------------------------------------------------------

/// What a socket2 line makes us do.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Wants {
    /// Read `j/devices` again.
    pub keyboards: bool,
    /// Read `j/descriptions` again.
    pub options: bool,
    /// Add the binds again: the config was reloaded.
    pub binds: bool,
}

/// Decides what `line` asks for. Only our own event name counts: another instance's lock-key
/// event, or any other `custom` event, is ignored.
pub fn classify(line: &str, own_event: &str) -> Wants {
    let Ok((name, data)) = parse::split_line(line) else {
        return Wants::default();
    };
    match name {
        // A keyboard was added, or a layout changed.
        "activelayout" => Wants {
            keyboards: true,
            ..Wants::default()
        },
        "configreloaded" => Wants {
            keyboards: true,
            options: true,
            binds: true,
        },
        "custom" if data == own_event => Wants {
            keyboards: true,
            ..Wants::default()
        },
        _ => Wants::default(),
    }
}

// --- the binds: who owns what ---------------------------------------------------------------

/// Identity of one running service: its process and when that process started, so that a reused
/// process id isn't taken for a live owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub(super) pid: u32,
    /// Start time from `/proc/<pid>/stat`, or 0 when it couldn't be read.
    pub(super) start: u64,
}

/// Whether the owner of a tag is still running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Liveness {
    /// Running.
    Alive,
    /// Gone, or the id belongs to another process now.
    Dead,
    /// Can't tell. Treated as alive: we only remove what we know is abandoned.
    Unknown,
}

impl Tag {
    /// The tag of this process.
    pub fn current() -> Self {
        let pid = std::process::id();
        let start = std::fs::read_to_string("/proc/self/stat")
            .ok()
            .and_then(|stat| start_time(&stat))
            .unwrap_or(0);
        Self { pid, start }
    }

    #[cfg(test)]
    pub fn new(pid: u32, start: u64) -> Self {
        Self { pid, start }
    }

    fn text(&self) -> String {
        format!("{}-{}", self.pid, self.start)
    }

    /// Name of the custom event our binds send.
    pub fn event(&self) -> String {
        format!("{EVENT_PREFIX}{}", self.text())
    }

    fn parse(text: &str) -> Option<Self> {
        let (pid, start) = text.split_once('-')?;
        Some(Self {
            pid: pid.parse().ok()?,
            start: start.parse().ok()?,
        })
    }

    /// Looks the owner up in `/proc`.
    pub fn liveness(&self) -> Liveness {
        match std::fs::read_to_string(format!("/proc/{}/stat", self.pid)) {
            Ok(stat) => match start_time(&stat) {
                // Without a recorded start time all we can say is that the process exists.
                Some(_) if self.start == 0 => Liveness::Alive,
                Some(now) if now == self.start => Liveness::Alive,
                Some(_) => Liveness::Dead,
                None => Liveness::Unknown,
            },
            Err(err) if err.kind() == io::ErrorKind::NotFound => Liveness::Dead,
            Err(_) => Liveness::Unknown,
        }
    }
}

/// The start time (field 22) of a `/proc/<pid>/stat` line. The command name may hold spaces and
/// parentheses, so counting starts after the last `)`.
fn start_time(stat: &str) -> Option<u64> {
    let after = &stat[stat.rfind(')')? + 1..];
    // The first field after the name is the state, field 3.
    after.split_whitespace().nth(19)?.parse().ok()
}

/// A lock key we bind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LockKey {
    Caps,
    Num,
}

impl LockKey {
    const ALL: [Self; 2] = [Self::Caps, Self::Num];

    /// Hyprland's name for the key.
    fn name(self) -> &'static str {
        match self {
            Self::Caps => "Caps_Lock",
            Self::Num => "Num_Lock",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|key| key.name() == name)
    }
}

/// The registry id of a bind: `<tag>:<key>`.
fn bind_id(tag: &Tag, key: LockKey) -> String {
    format!("{}:{}", tag.text(), key.name())
}

/// Splits a registry id. Anything that doesn't have exactly our shape is `None`, which is also
/// what keeps foreign text out of the Lua we build.
fn parse_bind_id(id: &str) -> Option<(Tag, LockKey)> {
    let (tag, key) = id.split_once(':')?;
    Some((Tag::parse(tag)?, LockKey::from_name(key)?))
}

/// What to do about the binds registered in Hyprland, decided from its listing.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Ids of binds whose owner is gone, to remove.
    pub reap: Vec<String>,
}

/// Plans a sync. `registered` is what Hyprland's registry lists. Our own ids are not in the plan
/// because adding replaces them. Other instances' ids stay unless their owner is `Dead`, and ids
/// that don't parse stay always.
pub fn plan(own: &Tag, registered: &[String], liveness: impl Fn(&Tag) -> Liveness) -> Plan {
    let reap = registered
        .iter()
        .filter(|id| {
            parse_bind_id(id)
                .is_some_and(|(tag, _)| tag != *own && liveness(&tag) == Liveness::Dead)
        })
        .cloned()
        .collect();
    Plan { reap }
}

/// Lua that removes the binds `ids` through their handles. Ids must have been through
/// [`parse_bind_id`]; others are dropped here again.
fn remove_lua(ids: &[String]) -> String {
    let list: Vec<String> = ids
        .iter()
        .filter(|id| parse_bind_id(id).is_some())
        .map(|id| format!("\"{id}\""))
        .collect();
    format!(
        "do local t = {REGISTRY}; if t then for _, id in ipairs({{{}}}) do local h = t[id]; t[id] = nil; if h then pcall(function() h:remove() end) end end end end",
        list.join(",")
    )
}

/// Lua that adds our two binds, replacing ones of the same tag.
fn add_lua(tag: &Tag) -> String {
    let event = tag.event();
    let text = tag.text();
    format!(
        "do {REGISTRY} = {REGISTRY} or {{}}; local t = {REGISTRY}; for _, key in ipairs({{\"{caps}\",\"{num}\"}}) do local id = \"{text}:\" .. key; local old = t[id]; if old then t[id] = nil; pcall(function() old:remove() end) end; t[id] = hl.bind(key, hl.dsp.event(\"{event}\"), {{release = true, non_consuming = true, ignore_mods = true, locked = true, description = \"splinter: lock-key state ({text})\"}}) end end",
        caps = LockKey::Caps.name(),
        num = LockKey::Num.name(),
    )
}

/// The script of one sync: remove abandoned binds, then add ours.
fn sync_lua(tag: &Tag, plan: &Plan) -> String {
    format!("{} {}", remove_lua(&plan.reap), add_lua(tag))
}

/// The script of an orderly stop: remove our own pair.
fn stop_lua(tag: &Tag) -> String {
    let ids: Vec<String> = LockKey::ALL.map(|key| bind_id(tag, key)).to_vec();
    remove_lua(&ids)
}

/// Reads the registry out of the reply to [`LIST_LUA`]. `None` for an error message.
fn parse_registry(reply: &str) -> Option<Vec<String>> {
    let rest = reply.trim().strip_prefix(REGISTRY_REPLY)?;
    Some(
        rest.split(',')
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .collect(),
    )
}

/// What the service has done to the binds, as a state machine with no I/O.
///
/// One sync runs at a time. A reload that arrives while one is out earns exactly one more, since
/// the reload may have wiped what the first one added. Whatever happened, once a sync has been
/// started the binds may exist, so a stop removes them.
#[derive(Debug, Default)]
pub struct Book {
    syncing: bool,
    again: bool,
    touched: bool,
}

impl Book {
    /// Binds are wanted (connect, reload). `true`: start a sync now. `false`: one is out and will
    /// be followed by another.
    pub fn want_sync(&mut self) -> bool {
        if self.syncing {
            self.again = true;
            false
        } else {
            self.syncing = true;
            self.touched = true;
            true
        }
    }

    /// The running sync ended. `true`: start the one that was asked for meanwhile.
    pub fn sync_finished(&mut self) -> bool {
        if self.again {
            self.again = false;
            true
        } else {
            self.syncing = false;
            false
        }
    }

    /// The connection ended: its sync, if any, is gone. The binds may still be there.
    pub fn connection_lost(&mut self) {
        self.syncing = false;
        self.again = false;
    }

    /// Whether a stop has binds to remove.
    pub fn must_remove(&self) -> bool {
        self.touched
    }

    /// The binds were removed (or Hyprland is not there to ask).
    pub fn removed(&mut self) {
        self.touched = false;
    }
}

/// Lists the registry, plans, and runs the script. Returns how many abandoned pairs it removed.
async fn sync_binds(dir: &Path, tag: &Tag, limit: Duration) -> Result<usize, String> {
    let reply = socket::request(dir, &format!("repl {LIST_LUA}"), limit)
        .await
        .map_err(|err| format!("listing our binds: {err}"))?;
    let registered = parse_registry(&reply)
        .ok_or_else(|| format!("this Hyprland can't list binds: {}", reply.trim()))?;
    let plan = plan(tag, &registered, Tag::liveness);
    let reply = socket::request(dir, &format!("eval {}", sync_lua(tag, &plan)), limit)
        .await
        .map_err(|err| format!("adding the binds: {err}"))?;
    if reply.starts_with("ok") {
        Ok(plan.reap.len())
    } else {
        Err(format!("Hyprland refused the binds: {}", reply.trim()))
    }
}

/// Removes our binds. For the end of the service.
pub async fn remove_binds(dir: &Path, tag: &Tag, limit: Duration) -> Result<(), String> {
    let reply = timeout(
        limit,
        socket::request(dir, &format!("eval {}", stop_lua(tag)), limit),
    )
    .await
    .map_err(|_| "no answer in time".to_owned())?
    .map_err(|err| err.to_string())?;
    if reply.starts_with("ok") {
        Ok(())
    } else {
        Err(reply.trim().to_owned())
    }
}

// --- running it -----------------------------------------------------------------------------

/// Why a read failed: the transport (counts as losing Hyprland) or the content (doesn't).
pub(super) enum Failure {
    Transport(io::Error),
    Reply(ParseError),
}

/// A finished read.
pub(super) enum Read {
    Keyboards(Result<HyprlandKeyboardList, Failure>),
    Options(Result<HyprlandOptions, Failure>),
}

/// A finished task.
pub(super) enum Done {
    Read(Result<Read, JoinError>),
    Binds(Result<Result<usize, String>, JoinError>),
}

async fn read_keyboards(dir: PathBuf, limit: Duration) -> Read {
    Read::Keyboards(match socket::request(&dir, "j/devices", limit).await {
        Ok(reply) => parse_keyboards(&reply).map_err(Failure::Reply),
        Err(err) => Err(Failure::Transport(err)),
    })
}

async fn read_options(dir: PathBuf, limit: Duration) -> Read {
    Read::Options(match socket::request(&dir, "j/descriptions", limit).await {
        Ok(reply) => parse_options(&reply).map_err(Failure::Reply),
        Err(err) => Err(Failure::Transport(err)),
    })
}

/// The extras of one connection: two coalesced reads and the bind sync.
pub(super) struct Extras {
    dir: PathBuf,
    tag: Tag,
    event: String,
    request: Duration,
    quiet: Duration,
    keyboards: Refresh,
    options: Refresh,
    reads: JoinSet<Read>,
    binds: JoinSet<Result<usize, String>>,
    /// Each complaint once per connection, not once per read.
    complained: [bool; 3],
}

impl Extras {
    /// Starts the first reads and the first sync, on a connection whose event socket is open.
    pub(super) fn start(dir: &Path, tag: &Tag, config: &Config, book: &mut Book) -> Self {
        let mut extras = Self {
            dir: dir.to_owned(),
            tag: tag.clone(),
            event: tag.event(),
            request: config.request,
            quiet: config.quiet,
            keyboards: Refresh::default(),
            options: Refresh::default(),
            reads: JoinSet::new(),
            binds: JoinSet::new(),
            complained: [false; 3],
        };
        extras.start_keyboards();
        extras.start_options();
        extras.start_binds(book);
        extras
    }

    fn start_keyboards(&mut self) {
        self.keyboards.start();
        self.reads
            .spawn_local(read_keyboards(self.dir.clone(), self.request));
    }

    fn start_options(&mut self) {
        self.options.start();
        self.reads
            .spawn_local(read_options(self.dir.clone(), self.request));
    }

    fn start_binds(&mut self, book: &mut Book) {
        if book.want_sync() {
            self.spawn_sync();
        }
    }

    fn spawn_sync(&mut self) {
        let (dir, tag, limit) = (self.dir.clone(), self.tag.clone(), self.request);
        self.binds
            .spawn_local(async move { sync_binds(&dir, &tag, limit).await });
    }

    /// A line from the event socket.
    pub(super) fn on_line(&mut self, line: &str, now: Instant, book: &mut Book) {
        let wants = classify(line, &self.event);
        if wants.keyboards {
            self.keyboards.want(now, self.quiet);
        }
        if wants.options {
            self.options.want(now, self.quiet);
        }
        if wants.binds {
            self.start_binds(book);
        }
    }

    /// When the next read is due, if any.
    pub(super) fn due(&self) -> Option<Instant> {
        [self.keyboards.due(), self.options.due()]
            .into_iter()
            .flatten()
            .min()
    }

    /// Starts the reads that are due at `now`.
    pub(super) fn start_due(&mut self, now: Instant) {
        if self.keyboards.due().is_some_and(|due| due <= now) {
            self.start_keyboards();
        }
        if self.options.due().is_some_and(|due| due <= now) {
            self.start_options();
        }
    }

    /// Waits for the next task to finish. Safe in `select!`; waits for ever when there are none.
    pub(super) async fn next(&mut self) -> Done {
        tokio::select! {
            Some(read) = self.reads.join_next() => Done::Read(read),
            Some(binds) = self.binds.join_next() => Done::Binds(binds),
            else => pending().await,
        }
    }

    /// Takes a finished task in. `Err` is a reason to count Hyprland as lost.
    pub(super) fn finish(
        &mut self,
        done: Done,
        now: Instant,
        book: &mut Book,
        ctx: &ServiceCtx,
        published: &mut Published,
    ) -> Result<(), String> {
        match done {
            Done::Read(Err(err)) => return Err(format!("a read of the extras failed: {err}")),
            Done::Read(Ok(Read::Keyboards(result))) => {
                self.keyboards.finish(now, self.quiet);
                match result {
                    Ok(list) => {
                        publish_changed(ctx, KEYBOARDS, &mut published.keyboards, list);
                    }
                    Err(failure) => self.failed(0, "j/devices", failure)?,
                }
            }
            Done::Read(Ok(Read::Options(result))) => {
                self.options.finish(now, self.quiet);
                match result {
                    Ok(list) => {
                        publish_changed(ctx, OPTIONS, &mut published.options, list);
                    }
                    Err(failure) => self.failed(1, "j/descriptions", failure)?,
                }
            }
            Done::Binds(result) => {
                match result {
                    Ok(Ok(reaped)) => {
                        if reaped > 0 {
                            tracing::info!(
                                "removed {reaped} lock-key bind(s) left by a dead shell"
                            );
                        }
                        self.complained[2] = false;
                    }
                    Ok(Err(why)) => {
                        // Not a reason to leave Hyprland: lock keys then refresh on a layout
                        // change and on reload only.
                        if !self.complained[2] {
                            self.complained[2] = true;
                            tracing::warn!("lock-key binds not set: {why}");
                        }
                    }
                    Err(err) => tracing::error!("the bind task failed: {err}"),
                }
                if book.sync_finished() {
                    self.spawn_sync();
                }
            }
        }
        Ok(())
    }

    fn failed(&mut self, slot: usize, what: &str, failure: Failure) -> Result<(), String> {
        match failure {
            Failure::Transport(err) => Err(format!("asking for {what}: {err}")),
            Failure::Reply(err) => {
                if !self.complained[slot] {
                    self.complained[slot] = true;
                    tracing::warn!("{what} unusable, keeping the last value: {err}");
                }
                Ok(())
            }
        }
    }

    /// For a stop: lets a sync that is already out finish, so that the removal that follows is
    /// not overtaken by an add. Reads are dropped.
    pub(super) async fn settle(&mut self, limit: Duration) {
        self.reads.abort_all();
        let _ = timeout(limit, async {
            while self.binds.join_next().await.is_some() {}
        })
        .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `j/devices` reply of the shape a real laptop gives, with the device names replaced:
    /// several virtual keyboards next to the real one, one of them `main`, caps and num lock
    /// held by different devices.
    const DEVICES: &str = r#"{
"mice": [],
"keyboards": [
    {"address": "0x1", "name": "example-input-method-keyboard", "rules": "", "model": "", "layout": "br", "variant": "abnt2", "options": "", "active_layout_index": 0, "active_keymap": "Portuguese (Brazil)", "capsLock": false, "numLock": false, "main": true},
    {"address": "0x2", "name": "example-video-bus", "rules": "", "model": "", "layout": "br", "variant": "abnt2", "options": "", "active_layout_index": 0, "active_keymap": "Portuguese (Brazil)", "capsLock": false, "numLock": false, "main": false},
    {"address": "0x3", "name": "example-power-button", "rules": "", "model": "", "layout": "br", "variant": "abnt2", "options": "", "active_layout_index": 0, "active_keymap": "Portuguese (Brazil)", "capsLock": false, "numLock": false, "main": false},
    {"address": "0x4", "name": "example-internal-keyboard", "rules": "", "model": "", "layout": "br", "variant": "abnt2", "options": "", "active_layout_index": 0, "active_keymap": "Portuguese (Brazil)", "capsLock": true, "numLock": false, "main": false},
    {"address": "0x5", "name": "example-remapper-keyboard", "rules": "", "model": "", "layout": "us,de", "variant": "", "options": "grp:alt_shift_toggle", "active_layout_index": 1, "active_keymap": "German", "capsLock": false, "numLock": true, "main": false}
],
"tablets": [], "touch": [], "switches": []
}"#;

    /// The `j/descriptions` of a Hyprland 0.57.2 without any user config, recorded in the test
    /// sandbox: 407 options, about 89 KB.
    const DESCRIPTIONS: &str = include_str!("fixtures/descriptions.json");

    #[test]
    fn j_devices_gives_every_keyboard_with_its_lock_state() {
        let list = parse_keyboards(DEVICES).unwrap();
        assert_eq!(list.keyboards.len(), 5);
        let main: Vec<_> = list.keyboards.iter().filter(|k| k.main).collect();
        assert_eq!(main.len(), 1);
        assert_eq!(main[0].name, "example-input-method-keyboard");
        let internal = &list.keyboards[3];
        assert!(internal.caps_lock && !internal.num_lock);
        assert_eq!(internal.layout, "br");
        assert_eq!(internal.variant, "abnt2");
        let remapper = &list.keyboards[4];
        assert!(remapper.num_lock && !remapper.caps_lock);
        assert_eq!(remapper.options, "grp:alt_shift_toggle");
        assert_eq!(remapper.active_layout_index, 1);
        assert_eq!(remapper.active_keymap, "German");
        // It goes out as the frozen schema says.
        let json = serde_json::to_value(&list).unwrap();
        assert!(
            splinter_ipc::schema::validate_event("hyprland.keyboards", &json).is_ok(),
            "{json}"
        );
    }

    #[test]
    fn j_devices_without_keyboards_or_with_odd_entries() {
        assert!(
            parse_keyboards(r#"{"keyboards": []}"#)
                .unwrap()
                .keyboards
                .is_empty()
        );
        // No keyboard at all, or not JSON, or the wrong shape: an error, not an empty list.
        assert!(parse_keyboards("").is_err());
        assert!(parse_keyboards("unknown request").is_err());
        assert!(parse_keyboards("[]").is_err());
        assert!(parse_keyboards(r#"{"mice": []}"#).is_err());
        // An entry without a name or with a wrong type is dropped; the others stay. A missing
        // field takes its default.
        let list = parse_keyboards(
            r#"{"keyboards": [
                {"name": "a", "capsLock": true},
                {"layout": "us"},
                {"name": "b", "active_layout_index": -1},
                {"name": "c", "numLock": "yes"},
                5,
                {"name": "d", "main": true, "extra": [1, 2]}
            ]}"#,
        )
        .unwrap();
        let names: Vec<_> = list.keyboards.iter().map(|k| k.name.as_str()).collect();
        assert_eq!(names, ["a", "d"]);
        assert!(list.keyboards[0].caps_lock && !list.keyboards[0].main);
        assert_eq!(list.keyboards[0].layout, "");
        assert!(list.keyboards[1].main);
    }

    #[test]
    fn options_keep_each_options_own_type() {
        let options = parse_options(
            r#"[
            {"name": "animations:enabled", "current": false, "default": true},
            {"name": "general:border_size", "current": 2, "min": 0, "max": 20, "map": null},
            {"name": "decoration:dim_strength", "current": 0.5},
            {"name": "general:layout", "current": "dwindle"},
            {"name": "general:col.active_border", "current": "ffffffff 0deg"},
            {"name": "decoration:shadow:offset", "current": [0, 0]},
            {"name": "input:tablet:region_size", "current": [1.5, 2]},
            {"name": "input:kb_options", "current": "[[EMPTY]]"}
        ]"#,
        )
        .unwrap()
        .options;
        use HyprlandOptionValue::{Bool, Float, Int, Text};
        assert_eq!(options["animations:enabled"], Bool(false));
        assert_eq!(options["general:border_size"], Int(2));
        assert_eq!(options["decoration:dim_strength"], Float(0.5));
        assert_eq!(options["general:layout"], Text("dwindle".to_owned()));
        assert_eq!(
            options["general:col.active_border"],
            Text("ffffffff 0deg".to_owned())
        );
        assert_eq!(options["decoration:shadow:offset"], Text("0 0".to_owned()));
        assert_eq!(
            options["input:tablet:region_size"],
            Text("1.5 2".to_owned())
        );
        // Hyprland's own text for an unset string is passed on as it is.
        assert_eq!(options["input:kb_options"], Text("[[EMPTY]]".to_owned()));
        assert_eq!(options.len(), 8);
    }

    #[test]
    fn options_with_unknown_shapes_are_left_out() {
        let options = parse_options(
            r#"[
            {"name": "ok", "current": 1},
            {"name": "no-current"},
            {"current": 1},
            {"name": "null", "current": null},
            {"name": "map", "current": {"css": "5"}},
            {"name": "empty-vector", "current": []},
            {"name": "nested", "current": [[1], 2]},
            {"name": 5, "current": 1},
            "text",
            7
        ]"#,
        )
        .unwrap()
        .options;
        let names: Vec<_> = options.keys().map(String::as_str).collect();
        assert_eq!(names, ["ok"]);
        assert!(parse_options("{}").is_err());
        assert!(parse_options("unknown request").is_err());
        assert!(parse_options("").is_err());
    }

    #[test]
    fn the_recorded_descriptions_parse_to_a_valid_payload_quickly() {
        assert!(DESCRIPTIONS.len() > 80_000, "{}", DESCRIPTIONS.len());
        let started = std::time::Instant::now();
        let options = parse_options(DESCRIPTIONS).unwrap();
        let took = started.elapsed();
        eprintln!(
            "descriptions: {} bytes in, {} options, parsed in {took:?}",
            DESCRIPTIONS.len(),
            options.options.len()
        );
        assert_eq!(options.options.len(), 407);
        // Several times what a debug build needs; only here to notice a parser that went wrong.
        assert!(took < Duration::from_millis(250), "{took:?}");
        let json = serde_json::to_value(&options).unwrap();
        eprintln!("payload: {} bytes", json.to_string().len());
        assert!(
            splinter_ipc::schema::validate_event("hyprland.options", &json).is_ok(),
            "valid for the schema"
        );
        use HyprlandOptionValue::{Bool, Int, Text};
        assert_eq!(options.options["animations:enabled"], Bool(false));
        assert_eq!(options.options["general:border_size"], Int(1));
        assert_eq!(
            options.options["general:gaps_in"],
            Text("5 5 5 5".to_owned())
        );
        assert_eq!(
            options.options["decoration:shadow:offset"],
            Text("0 0".to_owned())
        );
    }

    #[test]
    fn only_our_own_event_and_the_listed_ones_ask_for_a_read() {
        let own = "splinter-lock-keys-10-20";
        let asks = |line: &str| classify(line, own);
        assert_eq!(
            asks("activelayout>>kbd,English (US)"),
            Wants {
                keyboards: true,
                options: false,
                binds: false
            }
        );
        assert_eq!(
            asks("configreloaded>>"),
            Wants {
                keyboards: true,
                options: true,
                binds: true
            }
        );
        assert_eq!(
            asks("custom>>splinter-lock-keys-10-20"),
            Wants {
                keyboards: true,
                options: false,
                binds: false
            }
        );
        // Another instance's event, a lookalike, other custom events and other events.
        for line in [
            "custom>>splinter-lock-keys-10-21",
            "custom>>splinter-lock-keys-10-20,x",
            "custom>>splinter-lock-keys-",
            "custom>>",
            "custom>>something",
            "customx>>splinter-lock-keys-10-20",
            "workspace>>2",
            "submap>>",
            "no delimiter",
            "",
        ] {
            assert_eq!(asks(line), Wants::default(), "{line:?}");
        }
    }

    #[test]
    fn stat_lines_give_the_start_time_even_with_odd_names() {
        let stat = "1234 (my (odd) name) S 1 1234 1234 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 987654 1000 100 18446744073709551615";
        assert_eq!(start_time(stat), Some(987_654));
        assert_eq!(start_time("garbage"), None);
        assert_eq!(start_time("1 (x) S 1"), None);
        // Ours is readable.
        let me = Tag::current();
        assert!(me.start > 0, "{me:?}");
        assert_eq!(me.liveness(), Liveness::Alive);
    }

    #[test]
    fn a_tag_is_dead_when_the_process_is_gone_or_the_pid_was_reused() {
        let me = Tag::current();
        assert_eq!(Tag::new(me.pid, me.start + 1).liveness(), Liveness::Dead);
        // A pid far above pid_max is not running.
        assert_eq!(Tag::new(u32::MAX - 1, 5).liveness(), Liveness::Dead);
        // No start time on record: the process existing is all there is to go on.
        assert_eq!(Tag::new(me.pid, 0).liveness(), Liveness::Alive);
        assert_eq!(Tag::parse("12-34"), Some(Tag::new(12, 34)));
        for bad in ["", "12", "a-b", "12-", "-3", "12-34-56"] {
            assert_eq!(Tag::parse(bad), None, "{bad:?}");
        }
        assert_eq!(Tag::new(12, 34).event(), "splinter-lock-keys-12-34");
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|id| (*id).to_owned()).collect()
    }

    fn dead_if(dead: &'static [u32]) -> impl Fn(&Tag) -> Liveness {
        move |tag| {
            if dead.contains(&tag.pid) {
                Liveness::Dead
            } else {
                Liveness::Alive
            }
        }
    }

    #[test]
    fn leftovers_of_a_dead_instance_are_reaped_and_nothing_else() {
        let own = Tag::new(10, 1);
        let registered = ids(&[
            // Ours, from before a restart in the same process: replaced by the add, not reaped.
            "10-1:Caps_Lock",
            "10-1:Num_Lock",
            // A dead shell's pair.
            "20-5:Caps_Lock",
            "20-5:Num_Lock",
            // A live second shell's pair.
            "30-7:Caps_Lock",
            "30-7:Num_Lock",
            // Not ours in shape: never touched, never put in a script.
            "user:Caps_Lock",
            "20-5:Escape",
            "20-5:Caps_Lock\"); os.exit() --",
            "",
        ]);
        let plan = plan(&own, &registered, dead_if(&[20]));
        assert_eq!(plan.reap, ids(&["20-5:Caps_Lock", "20-5:Num_Lock"]));

        // A pid that is reused by a live process has another start time: dead for us.
        let reused = Tag::new(own.pid, own.start + 9);
        let plan = super::plan(&own, &[bind_id(&reused, LockKey::Num)], |t| t.liveness());
        assert_eq!(plan.reap, [bind_id(&reused, LockKey::Num)]);

        // Nothing registered, or nothing dead: nothing to do.
        assert_eq!(super::plan(&own, &[], dead_if(&[])), Plan::default());
        assert_eq!(
            super::plan(&own, &registered, |_| Liveness::Unknown),
            Plan::default(),
            "when it can't tell, it leaves them"
        );
    }

    #[test]
    fn the_scripts_only_name_our_binds_and_never_unbind_a_key() {
        let own = Tag::new(10, 1);
        let plan = Plan {
            reap: ids(&["20-5:Caps_Lock", "20-5:Num_Lock"]),
        };
        let script = sync_lua(&own, &plan);
        for forbidden in ["unbind", "hl.exec", "os.", "io."] {
            assert!(!script.contains(forbidden), "{forbidden} in {script}");
        }
        assert!(script.contains("\"20-5:Caps_Lock\",\"20-5:Num_Lock\""));
        assert!(script.contains("\"Caps_Lock\",\"Num_Lock\""));
        assert!(script.contains("hl.dsp.event(\"splinter-lock-keys-10-1\")"));
        for flag in [
            "release = true",
            "non_consuming = true",
            "ignore_mods = true",
            "locked = true",
        ] {
            assert!(script.contains(flag), "{flag}");
        }
        // A removal built from an id that isn't ours keeps it out of the Lua.
        let hostile = remove_lua(&ids(&["1-1:Caps_Lock\"}) os.exit() --", "2-2:Num_Lock"]));
        assert!(!hostile.contains("os.exit"));
        assert!(hostile.contains("\"2-2:Num_Lock\""));
        // Stopping removes this tag's pair and only that.
        let stop = stop_lua(&own);
        assert!(stop.contains("\"10-1:Caps_Lock\",\"10-1:Num_Lock\""));
        assert!(!stop.contains("hl.bind"));
        assert!(!stop.contains("unbind"));
    }

    #[test]
    fn the_registry_reply_is_told_from_an_error() {
        assert_eq!(parse_registry("registry:"), Some(vec![]));
        assert_eq!(parse_registry("registry:\n"), Some(vec![]));
        assert_eq!(
            parse_registry("registry:1-2:Caps_Lock,1-2:Num_Lock"),
            Some(ids(&["1-2:Caps_Lock", "1-2:Num_Lock"]))
        );
        assert_eq!(parse_registry("error: attempt to index a nil value"), None);
        assert_eq!(parse_registry("unknown request"), None);
        assert_eq!(parse_registry(""), None);
    }

    #[test]
    fn connect_reload_and_stop_keep_the_books() {
        let mut book = Book::default();
        assert!(
            !book.must_remove(),
            "nothing to remove before anything was added"
        );

        // Connect: a sync starts.
        assert!(book.want_sync());
        assert!(book.must_remove(), "from the moment it starts it may exist");
        // A reload while it is out: one more sync after it, however many reloads there are.
        assert!(!book.want_sync());
        assert!(!book.want_sync());
        assert!(book.sync_finished(), "the one that was asked for meanwhile");
        assert!(!book.sync_finished(), "and then it's done");

        // A reload when idle starts at once.
        assert!(book.want_sync());
        assert!(!book.sync_finished());

        // The connection drops mid-sync; the next one starts clean but the binds may remain.
        assert!(book.want_sync());
        assert!(!book.want_sync());
        book.connection_lost();
        assert!(book.must_remove());
        assert!(book.want_sync());
        assert!(!book.sync_finished());

        // An orderly stop removes them, once.
        assert!(book.must_remove());
        book.removed();
        assert!(!book.must_remove());
        // A restart that finds nothing running: back to the start.
        assert!(book.want_sync());
    }

    #[test]
    fn a_burst_of_lock_key_events_is_one_read_in_flight_and_one_more() {
        let own = "splinter-lock-keys-1-1";
        let quiet = Duration::from_millis(50);
        let start = Instant::now();
        let mut keyboards = Refresh::default();
        let line = format!("custom>>{own}");

        // Thirty presses at once: one read, due once, not pushed back.
        for step in 0..30 {
            let now = start + Duration::from_millis(step);
            if classify(&line, own).keyboards {
                keyboards.want(now, quiet);
            }
        }
        assert_eq!(keyboards.due(), Some(start + quiet));
        keyboards.start();
        assert_eq!(keyboards.due(), None, "never two reads at once");

        // Another thirty while that read is out: they share one more read after it.
        for step in 0..30 {
            let now = start + Duration::from_millis(60 + step);
            keyboards.want(now, quiet);
        }
        assert_eq!(keyboards.due(), None);
        keyboards.finish(start + Duration::from_millis(100), quiet);
        assert_eq!(keyboards.due(), Some(start + Duration::from_millis(150)));
        keyboards.start();
        keyboards.finish(start + Duration::from_millis(160), quiet);
        assert_eq!(keyboards.due(), None, "and no more than that");
    }
}
