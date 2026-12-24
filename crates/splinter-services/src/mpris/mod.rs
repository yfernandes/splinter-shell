//! MPRIS media players on the session bus.
//!
//! Players are the names under `org.mpris.MediaPlayer2.`. The service subscribes to
//! `NameOwnerChanged` for that namespace first and lists the names after, so none slips between
//! the two. Each player gets its own task, which talks to the player's unique name: a call can
//! never make the bus start a player, and a player that hangs holds up only its own task. Every
//! call has a timeout, and commands run in tasks of their own.
//!
//! Position is the one thing a player doesn't signal. Between events it moves with the clock, so
//! the reducer extrapolates it using `Rate`. While a player is `Playing` **and** somebody watches
//! the service's channels, a one second tick asks each playing player for its real `Position`
//! and corrects the extrapolation. Polling beats trusting the clock alone: players seek,
//! buffer and stall without telling anyone. The extrapolation is the fallback for players whose
//! `Position` fails or times out (Firefox, for one, may not report it). Paused, stopped or
//! unwatched: no timer exists at all, not even a stopped one. The first subscriber triggers one
//! refresh, so what it gets is current.
//!
//! `playerctld` is skipped. It mirrors whichever player was used last, so keeping it would list
//! that player twice; the service picks the active player itself.

pub mod proxy;
pub mod reducer;

use std::collections::HashMap;
use std::future::{Future, pending};
use std::sync::Arc;
use std::time::Duration;

use futures_lite::StreamExt;
use splinter_ipc::schema::media::{
    MediaActivePlayer, MediaPlayerList, MediaSeekArgs, MediaSetActiveArgs, MediaTransportArgs,
};
use splinter_ipc::schema::shell::OkReply;
use tokio::sync::{Notify, mpsc};
use tokio::task::{AbortHandle, JoinSet};
use tokio::time::{Instant, Interval, MissedTickBehavior, interval_at, timeout};
use zbus::fdo::{DBusProxy, PropertiesChangedStream, PropertiesProxy};
use zbus::message::Type as MessageType;
use zbus::names::OwnedUniqueName;
use zbus::proxy::CacheProperties;
use zbus::{Connection, MatchRule, MessageStream, OwnedVariant};

use crate::ctx::{Command, Commands, ServiceCtx, ServiceResult};
use crate::runtime::{Backoff, Service};
use proxy::PlayerProxy;
use reducer::{MetadataInput, MprisState, PlayerPropertiesUpdate, parse_playback_status};
use splinter_ipc::schema::media::MediaPlaybackStatus;

const PLAYERS: &str = "media.players";
const ACTIVE: &str = "media.active";
const PLAY_PAUSE: &str = "media.play_pause";
const NEXT: &str = "media.next";
const PREVIOUS: &str = "media.previous";
const SEEK: &str = "media.seek";
const SET_ACTIVE: &str = "media.set_active";

const NAME_PREFIX: &str = "org.mpris.MediaPlayer2.";
const NAME_NAMESPACE: &str = "org.mpris.MediaPlayer2";
const PLAYER_PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER_INTERFACE: &str = "org.mpris.MediaPlayer2.Player";

/// How long one call to a player gets. A player that doesn't answer in time is treated as having
/// no answer.
const CALL_TIMEOUT: Duration = Duration::from_secs(2);
/// How often the position is read while something plays and someone watches.
const TICK: Duration = Duration::from_secs(1);

/// Declares the service: two state channels and five commands.
///
/// Unavailable is what the reducer starts with: no players and none active.
pub fn service() -> Service {
    let empty = MprisState::new();
    Service::new("mpris", run)
        .event(PLAYERS, &empty.players_payload(0))
        .event(ACTIVE, &empty.active_payload())
        .command(PLAY_PAUSE)
        .command(NEXT)
        .command(PREVIOUS)
        .command(SEEK)
        .command(SET_ACTIVE)
        // Only a lost session bus ends the run; a missing player is the normal case.
        .restart(Backoff::default())
}

/// Whether a bus name is a player the service lists.
fn is_player_name(name: &str) -> bool {
    name.strip_prefix(NAME_PREFIX)
        .is_some_and(|rest| !rest.is_empty() && rest != "playerctld")
}

/// One look at a player. A field that couldn't be read is `None` and keeps its last value.
#[derive(Debug, Default)]
struct Reading {
    status: Option<MediaPlaybackStatus>,
    metadata: Option<MetadataInput>,
    position_us: Option<i64>,
    rate: Option<f64>,
}

/// What a player task tells the run loop. `generation` names the owner it was started for.
struct Event {
    bus_name: String,
    generation: u64,
    reading: Reading,
}

/// A player the run loop knows.
struct Player {
    owner: OwnedUniqueName,
    generation: u64,
    /// Asks the player's task to read `Position` now.
    poll: Arc<Notify>,
    task: AbortHandle,
}

/// Everything the run loop owns. Nothing here is shared with another task.
struct Hub {
    conn: Connection,
    state: MprisState,
    players: HashMap<String, Player>,
    tasks: JoinSet<()>,
    events: mpsc::UnboundedSender<Event>,
    next_generation: u64,
    started: Instant,
    ctx: ServiceCtx,
    last_players: Option<MediaPlayerList>,
    last_active: Option<MediaActivePlayer>,
}

impl Hub {
    fn now_us(&self) -> i64 {
        i64::try_from(self.started.elapsed().as_micros()).unwrap_or(i64::MAX)
    }

    /// Publishes what changed since the last time. Both payloads are compared as whole values.
    fn publish(&mut self) {
        let now = self.now_us();
        let players = self.state.players_payload(now);
        if self.last_players.as_ref() != Some(&players) {
            self.ctx.publish(PLAYERS, &players);
            self.last_players = Some(players);
        }
        let active = self.state.active_payload();
        if self.last_active.as_ref() != Some(&active) {
            self.ctx.publish(ACTIVE, &active);
            self.last_active = Some(active);
        }
    }

    /// Starts following a player, replacing the task of a previous owner of the name.
    fn appear(&mut self, bus_name: &str, owner: OwnedUniqueName) {
        if self.players.get(bus_name).is_some_and(|p| p.owner == owner) {
            return;
        }
        self.vanish(bus_name);
        tracing::info!("player {bus_name} appeared");
        self.next_generation += 1;
        let generation = self.next_generation;
        let poll = Arc::new(Notify::new());
        let task = self.tasks.spawn_local(follow_player(
            self.conn.clone(),
            bus_name.to_owned(),
            owner.clone(),
            generation,
            self.events.clone(),
            poll.clone(),
        ));
        self.players.insert(
            bus_name.to_owned(),
            Player {
                owner,
                generation,
                poll,
                task,
            },
        );
        let now = self.now_us();
        self.state.add_player(bus_name, now);
        self.publish();
    }

    fn vanish(&mut self, bus_name: &str) {
        if let Some(player) = self.players.remove(bus_name) {
            tracing::info!("player {bus_name} went away");
            player.task.abort();
            self.state.remove_player(bus_name);
            self.publish();
        }
    }

    fn apply(&mut self, event: Event) {
        // A task of an owner that has since gone may still have a reading in the queue.
        let current = self
            .players
            .get(&event.bus_name)
            .is_some_and(|p| p.generation == event.generation);
        if !current {
            return;
        }
        let now = self.now_us();
        let Reading {
            status,
            metadata,
            position_us,
            rate,
        } = event.reading;
        if let Some(rate) = rate {
            self.state.set_rate(&event.bus_name, rate, now);
        }
        self.state.update_player(
            &event.bus_name,
            PlayerPropertiesUpdate {
                playback_status: status,
                metadata,
                position_us,
            },
            now,
        );
        self.publish();
    }

    /// Asks each playing player for its position. Their answers come back as events.
    fn poll_playing(&self) {
        for name in self.state.playing() {
            if let Some(player) = self.players.get(name) {
                player.poll.notify_one();
            }
        }
    }

    /// The player a command is for: the named one, or the active one.
    fn target(&self, bus_name: Option<&str>) -> Option<Target> {
        let name = bus_name.or_else(|| self.state.active_bus_name())?;
        let player = self.players.get(name)?;
        Some(Target {
            owner: player.owner.clone(),
            poll: player.poll.clone(),
        })
    }

    fn set_active(&mut self, bus_name: Option<&str>) -> bool {
        let ok = self.state.set_active(bus_name).is_ok();
        self.publish();
        ok
    }
}

/// Who a command goes to.
struct Target {
    owner: OwnedUniqueName,
    poll: Arc<Notify>,
}

async fn run(ctx: ServiceCtx, mut commands: Commands) -> ServiceResult {
    let conn = Connection::session().await?;
    let (events, mut readings) = mpsc::unbounded_channel();
    let mut hub = Hub {
        conn: conn.clone(),
        state: MprisState::new(),
        players: HashMap::new(),
        tasks: JoinSet::new(),
        events,
        next_generation: 0,
        started: Instant::now(),
        ctx: ctx.clone(),
        last_players: None,
        last_active: None,
    };

    // Subscribe before listing, so a player that starts in between is seen by one or the other.
    let rule = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender("org.freedesktop.DBus")
        .interface("org.freedesktop.DBus")
        .member("NameOwnerChanged")
        .arg0ns(NAME_NAMESPACE)
        .build()?;
    let mut changes = MessageStream::for_match_rule(rule, &conn, None).await?;
    let dbus = DBusProxy::new(&conn).await?;
    for name in dbus.list_names().await? {
        let name = name.to_string();
        if !is_player_name(&name) {
            continue;
        }
        if let Ok(Some(owner)) = owner_of(&dbus, &name).await {
            hub.appear(&name, owner);
        }
    }
    // Without a player nothing has been published yet, and "none" is a state too.
    hub.publish();

    let mut calls = JoinSet::new();
    let mut watched = false;
    let mut tick: Option<Interval> = None;
    loop {
        // The timer exists only while it has work: a stopped one would still wake the thread.
        let wanted = watched && hub.state.any_playing();
        if wanted && tick.is_none() {
            let mut every = interval_at(Instant::now() + TICK, TICK);
            every.set_missed_tick_behavior(MissedTickBehavior::Delay);
            tick = Some(every);
        } else if !wanted && tick.is_some() {
            tick = None;
        }

        tokio::select! {
            change = changes.next() => {
                let Some(change) = change else {
                    return Err("the session bus stopped sending signals".into());
                };
                match change {
                    Ok(message) => name_changed(&mut hub, &message),
                    Err(err) => tracing::warn!("reading NameOwnerChanged: {err}"),
                }
            }
            Some(event) = readings.recv() => hub.apply(event),
            command = commands.recv() => match command {
                Some(command) => dispatch(&mut hub, &mut calls, command),
                None => return Ok(()),
            },
            first = ctx.on_first_subscriber(), if !watched => {
                first?;
                watched = true;
                // What the first subscriber gets should be current.
                hub.poll_playing();
            }
            last = ctx.on_last_unsubscriber(), if watched => {
                last?;
                watched = false;
            }
            () = next_tick(&mut tick) => hub.poll_playing(),
            Some(done) = calls.join_next(), if !calls.is_empty() => {
                if let Err(err) = done {
                    tracing::error!("mpris command task failed: {err}");
                }
            }
            Some(done) = hub.tasks.join_next(), if !hub.tasks.is_empty() => {
                // Aborted tasks are expected, they are replaced players.
                if let Err(err) = done && !err.is_cancelled() {
                    tracing::error!("mpris player task failed: {err}");
                }
            }
        }
    }
}

async fn next_tick(tick: &mut Option<Interval>) {
    match tick {
        Some(tick) => {
            tick.tick().await;
        }
        None => pending().await,
    }
}

fn name_changed(hub: &mut Hub, message: &zbus::Message) {
    let Ok((name, _old, new)) = message.body().deserialize::<(String, String, String)>() else {
        return;
    };
    if !is_player_name(&name) {
        return;
    }
    match OwnedUniqueName::try_from(new) {
        Ok(owner) => hub.appear(&name, owner),
        // An empty new owner is the name being released.
        Err(_) => hub.vanish(&name),
    }
}

async fn owner_of(dbus: &DBusProxy<'_>, name: &str) -> zbus::Result<Option<OwnedUniqueName>> {
    let Ok(name) = name.try_into() else {
        return Ok(None);
    };
    match timeout(CALL_TIMEOUT, dbus.get_name_owner(name)).await {
        Ok(Ok(owner)) => Ok(Some(owner)),
        Ok(Err(zbus::fdo::Error::NameHasNoOwner(_))) | Err(_) => Ok(None),
        Ok(Err(err)) => Err(err.into()),
    }
}

/// One command, decoded.
enum Op {
    PlayPause,
    Next,
    Previous,
    Seek(i64),
}

/// Starts a command. Anything that talks to a player runs in its own task, so a slow player
/// holds up only its own caller.
fn dispatch(hub: &mut Hub, calls: &mut JoinSet<()>, command: Command) {
    let channel = command.channel().to_owned();
    let ctx = hub.ctx.clone();
    let (bus_name, op) = match channel.as_str() {
        SET_ACTIVE => {
            return match command.args::<MediaSetActiveArgs>() {
                Ok(args) => {
                    let ok = hub.set_active(args.bus_name.as_deref());
                    ctx.reply(command, &OkReply { ok });
                }
                Err(err) => ctx.fail(command, err),
            };
        }
        SEEK => match command.args::<MediaSeekArgs>() {
            Ok(args) => (args.bus_name, Op::Seek(args.offset_us)),
            Err(err) => return ctx.fail(command, err),
        },
        PLAY_PAUSE | NEXT | PREVIOUS => match command.args::<MediaTransportArgs>() {
            Ok(args) => {
                let op = match channel.as_str() {
                    PLAY_PAUSE => Op::PlayPause,
                    NEXT => Op::Next,
                    _ => Op::Previous,
                };
                (args.bus_name, op)
            }
            Err(err) => return ctx.fail(command, err),
        },
        other => {
            let message = format!("the mpris service has no command '{other}'");
            return ctx.fail(command, crate::ctx::internal(message));
        }
    };
    // No such player, or none active, is a refusal and not an error.
    let target = hub.target(bus_name.as_deref());
    let conn = hub.conn.clone();
    calls.spawn_local(async move {
        let ok = match target {
            Some(target) => transport(&conn, target, op, &channel).await,
            None => {
                tracing::debug!("{channel}: no player to send it to");
                false
            }
        };
        ctx.reply(command, &OkReply { ok });
    });
}

async fn transport(conn: &Connection, target: Target, op: Op, channel: &str) -> bool {
    let result = async {
        let player = player_proxy(conn, &target.owner).await?;
        match op {
            Op::PlayPause => player.play_pause().await,
            Op::Next => player.next().await,
            Op::Previous => player.previous().await,
            Op::Seek(offset) => player.seek(offset).await,
        }
    };
    match timeout(CALL_TIMEOUT, result).await {
        Ok(Ok(())) => {
            // A player may seek without saying so; look at where it is now.
            if matches!(op, Op::Seek(_)) {
                target.poll.notify_one();
            }
            true
        }
        Ok(Err(err)) => {
            tracing::warn!("{channel}: {err}");
            false
        }
        Err(_) => {
            tracing::warn!("{channel}: the player did not answer in time");
            false
        }
    }
}

async fn player_proxy(
    conn: &Connection,
    owner: &OwnedUniqueName,
) -> zbus::Result<PlayerProxy<'static>> {
    PlayerProxy::builder(conn)
        .destination(owner.clone())
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

/// Follows one player until it goes away (the run loop aborts the task) or keeps failing.
async fn follow_player(
    conn: Connection,
    bus_name: String,
    owner: OwnedUniqueName,
    generation: u64,
    events: mpsc::UnboundedSender<Event>,
    poll: Arc<Notify>,
) {
    let send = |reading| {
        let _ = events.send(Event {
            bus_name: bus_name.clone(),
            generation,
            reading,
        });
    };
    let mut backoff = Backoff::default();
    loop {
        match player_session(&conn, &owner, &send, &poll).await {
            Ok(()) => backoff.reset(),
            Err(err) => tracing::warn!("player {bus_name}: {err}"),
        }
        // The owner is the same for the whole task; a new owner gets a new task.
        if !backoff.wait().await {
            tracing::warn!("player {bus_name}: giving up");
            return;
        }
    }
}

/// Reads a player, then reacts to its signals. Returns when a signal stream ends.
async fn player_session(
    conn: &Connection,
    owner: &OwnedUniqueName,
    send: &impl Fn(Reading),
    poll: &Notify,
) -> zbus::Result<()> {
    let player = player_proxy(conn, owner).await?;
    // Subscribe before the first read, so a change in between isn't lost.
    let mut changes: PropertiesChangedStream = PropertiesProxy::builder(conn)
        .destination(owner.clone())
        .path(PLAYER_PATH)
        .build()
        .await?
        .receive_properties_changed()
        .await?;
    let mut seeked = player.receive_seeked().await?;

    send(read_player(&player).await);
    loop {
        tokio::select! {
            change = changes.next() => {
                let Some(change) = change else { return Ok(()) };
                let about_player = change
                    .args()
                    .is_ok_and(|args| args.interface_name.as_str() == PLAYER_INTERFACE);
                if about_player {
                    send(read_player(&player).await);
                }
            }
            seek = seeked.next() => {
                let Some(seek) = seek else { return Ok(()) };
                if let Ok(args) = seek.args() {
                    send(Reading { position_us: Some(args.position), ..Reading::default() });
                }
            }
            () = poll.notified() => {
                // A failed read still gets an event: the run loop then publishes the
                // extrapolated position.
                send(Reading { position_us: call(player.position()).await, ..Reading::default() });
            }
        }
    }
}

/// A call with a timeout. Failure and silence both mean no value.
async fn call<T>(fut: impl Future<Output = zbus::Result<T>>) -> Option<T> {
    timeout(CALL_TIMEOUT, fut).await.ok()?.ok()
}

async fn read_player(player: &PlayerProxy<'_>) -> Reading {
    let (status, metadata, position, rate) = tokio::join!(
        call(player.playback_status()),
        call(player.metadata()),
        call(player.position()),
        call(player.rate()),
    );
    Reading {
        status: status.as_deref().map(parse_playback_status),
        metadata: metadata.as_ref().map(decode_metadata),
        position_us: position,
        rate,
    }
}

/// Reads the `Metadata` dictionary. Players disagree on types (`mpris:length` is `x` by the spec
/// and `t`, `i` or `u` in practice), and a field of a type nobody expects is left out.
fn decode_metadata(map: &HashMap<String, OwnedVariant>) -> MetadataInput {
    let text = |key: &str| -> Option<String> {
        let value = map.get(key)?;
        value.downcast_ref::<&str>().ok().map(str::to_owned)
    };
    let artist = match map.get("xesam:artist") {
        Some(value) => match value
            .try_clone()
            .map_err(|_| ())
            .and_then(|owned| Vec::<String>::try_from(owned).map_err(|_| ()))
        {
            Ok(list) => list,
            // Some players send a single string where the spec says an array.
            Err(_) => value
                .downcast_ref::<&str>()
                .ok()
                .map(|artist| vec![artist.to_owned()])
                .unwrap_or_default(),
        },
        None => Vec::new(),
    };
    let length_us = map.get("mpris:length").and_then(|value| {
        value
            .downcast_ref::<i64>()
            .ok()
            .or_else(|| {
                value
                    .downcast_ref::<u64>()
                    .ok()
                    .and_then(|n| i64::try_from(n).ok())
            })
            .or_else(|| value.downcast_ref::<i32>().ok().map(i64::from))
            .or_else(|| value.downcast_ref::<u32>().ok().map(i64::from))
    });
    MetadataInput {
        title: text("xesam:title"),
        artist,
        album: text("xesam:album"),
        art_url: text("mpris:artUrl"),
        length_us,
    }
}

#[cfg(test)]
mod tests {
    use zbus::Variant;

    use super::*;

    fn map(entries: Vec<(&str, Variant<'_>)>) -> HashMap<String, OwnedVariant> {
        entries
            .into_iter()
            .map(|(key, value)| {
                (
                    key.to_owned(),
                    OwnedVariant::try_from(value).expect("owned"),
                )
            })
            .collect()
    }

    #[test]
    fn players_are_the_names_under_the_namespace() {
        assert!(is_player_name("org.mpris.MediaPlayer2.spotify"));
        assert!(is_player_name(
            "org.mpris.MediaPlayer2.firefox.instance_1_42"
        ));
        assert!(!is_player_name("org.mpris.MediaPlayer2."));
        assert!(!is_player_name("org.mpris.MediaPlayer2"));
        assert!(!is_player_name("org.mpris.MediaPlayer20.x"));
        assert!(!is_player_name(":1.42"));
        assert!(!is_player_name("dev.noctalia.Mpris"));
    }

    #[test]
    fn playerctld_is_not_listed() {
        assert!(!is_player_name("org.mpris.MediaPlayer2.playerctld"));
        assert!(is_player_name("org.mpris.MediaPlayer2.playerctld2"));
    }

    #[test]
    fn decodes_the_usual_metadata() {
        let metadata = decode_metadata(&map(vec![
            ("xesam:title", Variant::from("Song")),
            (
                "xesam:artist",
                Variant::from(vec!["A".to_owned(), "B".to_owned()]),
            ),
            ("xesam:album", Variant::from("Album")),
            ("mpris:artUrl", Variant::from("file:///cover.png")),
            ("mpris:length", Variant::from(180_000_000_i64)),
        ]));
        assert_eq!(metadata.title.as_deref(), Some("Song"));
        assert_eq!(metadata.artist, ["A", "B"]);
        assert_eq!(metadata.album.as_deref(), Some("Album"));
        assert_eq!(metadata.art_url.as_deref(), Some("file:///cover.png"));
        assert_eq!(metadata.length_us, Some(180_000_000));
    }

    #[test]
    fn accepts_the_length_types_players_send() {
        for value in [
            Variant::from(7_i64),
            Variant::from(7_u64),
            Variant::from(7_i32),
            Variant::from(7_u32),
        ] {
            let metadata = decode_metadata(&map(vec![("mpris:length", value)]));
            assert_eq!(metadata.length_us, Some(7));
        }
    }

    #[test]
    fn leaves_out_what_has_an_unexpected_type() {
        let metadata = decode_metadata(&map(vec![
            ("xesam:title", Variant::from(5_i32)),
            ("mpris:length", Variant::from("long")),
            ("mpris:artUrl", Variant::from(u64::MAX)),
            ("mpris:length", Variant::from(u64::MAX)),
        ]));
        assert_eq!(metadata, MetadataInput::default());
    }

    #[test]
    fn a_single_artist_string_is_an_artist() {
        let metadata = decode_metadata(&map(vec![("xesam:artist", Variant::from("Solo"))]));
        assert_eq!(metadata.artist, ["Solo"]);
    }

    #[test]
    fn empty_metadata_decodes_to_nothing() {
        assert_eq!(decode_metadata(&HashMap::new()), MetadataInput::default());
    }
}
