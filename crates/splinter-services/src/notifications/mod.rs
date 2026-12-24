//! Desktop notifications: the `org.freedesktop.Notifications` server.
//!
//! Channels: `notifications.posted` and `.closed` (ephemeral: they say what happened and are not
//! replayed, and a crash publishes nothing on them), the state `notifications.dnd`, and the
//! commands `notifications.invoke`, `.close`, `.set_dnd` and `.clear`.
//!
//! - [`server`]: the zbus object. It decodes and caps what apps send, and forwards.
//! - [`reducer`]: the store, ids, replacement and deadlines. Pure, and tested.
//! - this file: the one task that owns the store. It answers `Notify` with the id at once, looks
//!   at pictures afterwards, and publishes in the order the notifications arrived.
//!
//! **Pictures are files.** An `image-data` hint is written as PNG into the cache directory by
//! [`crate::icons::pixmap`]; `image-path` and the application icon go through
//! [`crate::icons::IconResolver`]. All of it blocks, so it runs in `spawn_blocking` with a
//! timeout, off the task. An icon name that doesn't resolve stays a name (`kind: "named_icon"`).
//! Until it is done, a notification waits in the [`Outbox`], and so does
//! everything after it, so `posted` and `closed` never overtake each other. A picture that fails
//! or times out is left out; the notification is published anyway. At most [`MAX_PENDING`]
//! notifications wait for a picture at once; one more is published without.
//!
//! **Who expires.** This service does: `notifications.closed` with reason `expired` is published
//! and the sender is told, as the specification asks of a server. A negative timeout is the
//! store's default; a critical notification with the default never expires. A shell may hide a
//! toast sooner, but the notification stays until it is closed here. A timer exists only while a
//! notification with a deadline does.
//!
//! **The name.** Another daemon (noctalia, mako, dunst) normally owns the name, and this service
//! must not take it from them: it asks without `REPLACE_EXISTING`, and with `ALLOW_REPLACEMENT`
//! so that a later `--replace` works. If the name is taken, the request waits in the bus's queue:
//! when the owner exits, the bus hands the name over at once, with no gap for a third daemon to
//! slip in and no watching of `NameOwnerChanged` on our side. Meanwhile the service is up, logs
//! once who has the name, and answers `notifications.invoke` and `.close` with `ok: false`. If the
//! name is lost later, open notifications are closed as `undefined` and the service stays alive,
//! back in the queue.
//!
//! **Do not disturb** is a flag the shell sets with `notifications.set_dnd` and reads from the
//! cached `notifications.dnd`. It is published when it changes, and the service does nothing else
//! with it: `notifications.posted` is still published, and the notification is still stored, timed
//! out and answered as usual. What to show while it is set is the shell's choice (it may want to
//! keep a count, or let critical ones through). The flag is the shell's own, so it works whether
//! or not this shell owns the bus name. It lives in [`reducer::DndFlag`], handed to the service
//! when it is declared: a config reload does not touch services at all, and a run restarted after a
//! lost bus finds the value as it was. A restart of the process starts with it off. While the run
//! is down the channel carries the unavailable payload (`enabled: false`), and the real value is
//! published again when the run has its bus connection back.
//!
//! **Clear** (`notifications.clear`) closes every open notification as `dismissed`, in id order:
//! one `notifications.closed` each (behind any notification still waiting for its picture, so
//! `posted` comes first), and one `NotificationClosed` signal each, to its sender only. The
//! signals go out concurrently, one task per sender (a sender with several gets them in id
//! order), all within one [`SIGNAL_TIMEOUT`]: a stuck client loses its own signals and delays
//! nobody else, and the whole command takes at most that long. Like `.close`, it answers
//! `ok: false` when another daemon owns the name (nothing is open then); clearing nothing is `ok`.
//!
//! **Signals** (`NotificationClosed`, `ActionInvoked`) go to the unique name of the app that sent
//! the notification, never broadcast. A replacing `Notify` makes its sender the new recipient.
//!
//! Not done: `resident` and `transient` (the payload has no field; a notification stays after an
//! action until `notifications.close`, as the store does it).

pub mod reducer;
pub mod server;

use std::collections::{HashMap, VecDeque};
use std::future::pending;
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_lite::StreamExt;
use splinter_ipc::schema::notifications::{
    NotificationClearArgs, NotificationCloseArgs, NotificationClosed, NotificationCommandReply,
    NotificationDnd, NotificationImage, NotificationInvokeArgs, NotificationPosted,
    NotificationSetDndArgs,
};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep_until, timeout};
use zbus::fdo::{DBusProxy, RequestNameFlags, RequestNameReply};
use zbus::names::{BusName, OwnedUniqueName};
use zbus::{Connection, connection};

use crate::ctx::{Command, Commands, ServiceCtx, ServiceResult};
use crate::icons::IconResolver;
use crate::icons::pixmap::{self, ImageData};
use crate::runtime::{Backoff, Service};
use reducer::{CloseReason, DndFlag, NotificationStore};
use server::{Candidate, Parsed, Request, Server};

const POSTED: &str = "notifications.posted";
const CLOSED: &str = "notifications.closed";
const INVOKE: &str = "notifications.invoke";
const CLOSE: &str = "notifications.close";
const DND: &str = "notifications.dnd";
const SET_DND: &str = "notifications.set_dnd";
const CLEAR: &str = "notifications.clear";

/// Most notifications waiting for their picture at once.
pub const MAX_PENDING: usize = 16;

/// How long one notification's pictures get, the first theme scan included.
const IMAGE_TIMEOUT: Duration = Duration::from_secs(3);

/// How long sending one signal gets.
const SIGNAL_TIMEOUT: Duration = Duration::from_secs(2);

/// Size asked of the icon theme for an application icon or an `image-path` name.
const ICON_SIZE: u16 = 64;

/// Declares the service: two ephemeral channels, the `dnd` state and four commands.
///
/// `cache_dir` is where images are written, as `<cache_dir>/pixmaps/`. Without it, `image-data`
/// hints are left out; icons and paths still work.
pub fn service(cache_dir: Option<PathBuf>) -> Service {
    // Outside the run, so that a restarted run keeps the value.
    let dnd = DndFlag::default();
    Service::new("notifications", move |ctx, commands| {
        run(ctx, commands, cache_dir.clone(), dnd.clone())
    })
    .ephemeral(POSTED)
    .ephemeral(CLOSED)
    .event(DND, &NotificationDnd { enabled: false })
    .command(INVOKE)
    .command(CLOSE)
    .command(SET_DND)
    .command(CLEAR)
    // Only a lost session bus ends the run; another daemon owning the name is handled inside.
    .restart(Backoff::default())
}

/// What a published notification or its closing is, in arrival order.
// Short-lived, a few at a time: boxing the post would only add noise.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq)]
enum Item {
    Posted(NotificationPosted),
    Closed(NotificationClosed),
}

#[derive(Debug)]
struct Slot {
    ticket: u64,
    item: Item,
    ready: bool,
}

/// Things to publish, in the order they happened. A notification still waiting for its picture
/// holds back everything behind it.
#[derive(Debug, Default)]
struct Outbox {
    slots: VecDeque<Slot>,
    next_ticket: u64,
}

impl Outbox {
    fn push(&mut self, item: Item, ready: bool) -> u64 {
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        self.slots.push_back(Slot {
            ticket,
            item,
            ready,
        });
        ticket
    }

    /// A notification that waits for its picture. Returns the ticket to finish it with.
    fn push_posted(&mut self, posted: NotificationPosted, ready: bool) -> u64 {
        self.push(Item::Posted(posted), ready)
    }

    fn push_closed(&mut self, closed: NotificationClosed) {
        self.push(Item::Closed(closed), true);
    }

    /// Marks the slot ready after `patch` changed its notification. An unknown ticket is ignored.
    fn finish(&mut self, ticket: u64, patch: impl FnOnce(&mut NotificationPosted)) {
        if let Some(slot) = self.slots.iter_mut().find(|slot| slot.ticket == ticket) {
            if let Item::Posted(posted) = &mut slot.item {
                patch(posted);
            }
            slot.ready = true;
        }
    }

    fn waiting(&self) -> usize {
        self.slots.iter().filter(|slot| !slot.ready).count()
    }

    /// Takes what can go out now: ready slots from the front, up to the first one still waiting.
    fn take_ready(&mut self) -> Vec<Item> {
        let mut out = Vec::new();
        while self.slots.front().is_some_and(|slot| slot.ready) {
            if let Some(slot) = self.slots.pop_front() {
                out.push(slot.item);
            }
        }
        out
    }
}

/// The first candidate `resolve` can turn into a picture.
fn first_image(
    candidates: &[Candidate],
    mut resolve: impl FnMut(&Candidate) -> Option<NotificationImage>,
) -> Option<NotificationImage> {
    candidates.iter().find_map(&mut resolve)
}

/// What a picture lookup found. Blocking: reads and writes files.
fn look_up(
    app_icon: &str,
    candidates: &[Candidate],
    resolver: &IconResolver,
    cache_dir: Option<&Path>,
) -> Looked {
    let icon = if app_icon.is_empty() {
        None
    } else {
        resolver
            .resolve(app_icon, ICON_SIZE, None)
            .map(|path| path.to_string_lossy().into_owned())
    };
    let image = first_image(candidates, |candidate| match candidate {
        Candidate::Data(raw) => {
            let dir = cache_dir?;
            let data = ImageData {
                width: raw.width,
                height: raw.height,
                rowstride: raw.rowstride,
                has_alpha: raw.has_alpha,
                bits_per_sample: raw.bits_per_sample,
                channels: raw.channels,
                data: &raw.data,
            };
            match pixmap::write_image_data(dir, &data) {
                Ok(path) => Some(server::path_image(
                    &path,
                    Some((raw.width, raw.height)),
                    Some(raw.has_alpha),
                )),
                Err(err) => {
                    tracing::debug!("a notification image was refused: {err}");
                    None
                }
            }
        }
        Candidate::Path(text) => resolver
            .resolve(text, ICON_SIZE, None)
            .map(|path| server::path_image(&path, None, None))
            // A theme name the lookup can't find is still a name; the shell may know it.
            .or_else(|| server::named_icon_image(text)),
    });
    Looked { icon, image }
}

#[derive(Debug, Default)]
struct Looked {
    /// The application icon as a file, when it resolved.
    icon: Option<String>,
    image: Option<NotificationImage>,
}

struct Done {
    ticket: u64,
    looked: Looked,
}

async fn run(
    ctx: ServiceCtx,
    mut commands: Commands,
    cache_dir: Option<PathBuf>,
    dnd: DndFlag,
) -> ServiceResult {
    // Reads the GTK settings files.
    let resolver = tokio::task::spawn_blocking(IconResolver::from_system).await?;
    let (tx, mut requests) = mpsc::channel(server::QUEUE);
    // The object is served before the name is asked for, or calls could arrive too early.
    let conn = connection::Builder::session()
        .serve_at(server::PATH, Server::new(tx))
        .build()
        .await?;
    let dbus = DBusProxy::new(&conn).await?;
    // Only once the bus is there: a run that fails to connect would otherwise flash the flag on
    // and off at every retry. Dropped if the value is unchanged.
    ctx.publish(DND, &dnd.snapshot());
    // Before the request, so that neither signal can be missed.
    let mut acquired = dbus
        .receive_name_acquired_with_args(&[(0, server::NAME)])
        .await?;
    let mut lost = dbus
        .receive_name_lost_with_args(&[(0, server::NAME)])
        .await?;

    let mut core = Core {
        ctx: ctx.clone(),
        conn: conn.clone(),
        store: NotificationStore::new(),
        senders: HashMap::new(),
        outbox: Outbox::default(),
        started: Instant::now(),
        owned: false,
        resolver,
        cache_dir,
        looks: JoinSet::new(),
        dnd,
    };

    // Not REPLACE_EXISTING: whoever has the name keeps it. Queued, so that it comes to us when
    // they leave.
    match conn
        .request_name_with_flags(server::NAME, RequestNameFlags::ALLOW_REPLACEMENT)
        .await
    {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
            core.owned = true;
            tracing::info!("serving {}", server::NAME);
        }
        Ok(_) => {
            let owner = owner_text(&dbus).await;
            tracing::warn!(
                "{} is owned by {owner}; waiting in the queue to take over when it exits",
                server::NAME
            );
        }
        Err(err) => tracing::warn!("asking for {}: {err}", server::NAME),
    }

    loop {
        let expiry = core.store.next_deadline().map(|ms| core.at(ms));
        tokio::select! {
            Some(request) = requests.recv() => core.request(request).await,
            command = commands.recv() => match command {
                Some(command) => core.command(command).await,
                None => return Ok(()),
            },
            Some(done) = core.looks.join_next(), if !core.looks.is_empty() => match done {
                Ok(done) => core.looked(done).await,
                Err(err) => tracing::error!("a notification image lookup failed: {err}"),
            },
            () = async {
                match expiry {
                    Some(at) => sleep_until(at).await,
                    None => pending().await,
                }
            } => core.expire().await,
            signal = acquired.next() => {
                if signal.is_none() {
                    return Err("the bus stopped sending signals".into());
                }
                if !core.owned && owns_name(&dbus, &conn).await {
                    core.owned = true;
                    tracing::info!("now serving {}", server::NAME);
                }
            }
            signal = lost.next() => {
                if signal.is_none() {
                    return Err("the bus stopped sending signals".into());
                }
                tracing::warn!("lost {}; open notifications are closed", server::NAME);
                core.close_all().await;
                // The two signals come in separate queues, so when a daemon takes the name and
                // leaves at once, the name may be ours again by now. The bus knows.
                core.owned = owns_name(&dbus, &conn).await;
            }
        }
    }
}

/// Whether the bus says that this connection has the name now.
async fn owns_name(dbus: &DBusProxy<'_>, conn: &Connection) -> bool {
    let Ok(name) = BusName::try_from(server::NAME) else {
        return false;
    };
    match dbus.get_name_owner(name).await {
        Ok(owner) => conn.unique_name().is_some_and(|ours| *ours == owner),
        Err(_) => false,
    }
}

async fn owner_text(dbus: &DBusProxy<'_>) -> String {
    let Ok(name) = BusName::try_from(server::NAME) else {
        return "another daemon".to_owned();
    };
    match dbus.get_name_owner(name).await {
        Ok(owner) => owner.to_string(),
        Err(_) => "another daemon".to_owned(),
    }
}

/// Everything the task owns.
struct Core {
    ctx: ServiceCtx,
    conn: Connection,
    store: NotificationStore,
    /// Who to tell about each open notification.
    senders: HashMap<u32, Option<OwnedUniqueName>>,
    outbox: Outbox,
    started: Instant,
    owned: bool,
    resolver: IconResolver,
    cache_dir: Option<PathBuf>,
    looks: JoinSet<Done>,
    dnd: DndFlag,
}

impl Core {
    /// Milliseconds on the store's clock.
    fn now(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// The instant a store deadline falls on.
    fn at(&self, ms: u64) -> Instant {
        self.started + Duration::from_millis(ms)
    }

    async fn request(&mut self, request: Request) {
        match request {
            Request::Notify {
                sender,
                parsed,
                reply,
            } => {
                if !self.owned {
                    let _ = reply.send(Err(format!("not the owner of {}", server::NAME)));
                    return;
                }
                let id = self.notify(sender, *parsed, reply).await;
                tracing::debug!("notification {id} posted");
            }
            Request::Close { id, reply } => {
                let result = if self.store.get(id).is_some() {
                    self.close(id, CloseReason::Closed).await;
                    Ok(())
                } else {
                    Err("no such notification".to_owned())
                };
                let _ = reply.send(result);
            }
        }
    }

    /// Stores the notification, answers the caller with its id, then starts on the picture.
    async fn notify(
        &mut self,
        sender: Option<OwnedUniqueName>,
        parsed: Parsed,
        reply: tokio::sync::oneshot::Sender<Result<u32, String>>,
    ) -> u32 {
        let Parsed {
            mut incoming,
            candidates,
            critical,
        } = parsed;
        if critical && incoming.expire_timeout_ms < 0 {
            incoming.expire_timeout_ms = 0;
        }
        let app_icon = incoming.app_icon.clone();
        let now = self.now();
        let notified = self.store.notify(incoming, now);
        let id = notified.posted.id;
        let evicted_sender = notified
            .evicted
            .as_ref()
            .and_then(|closed| self.senders.remove(&closed.id));
        self.senders.insert(id, sender);
        // The caller is waiting for this, so it comes before any signal.
        let _ = reply.send(Ok(id));

        if let Some(closed) = notified.evicted {
            self.outbox.push_closed(closed.clone());
            if let Some(Some(to)) = evicted_sender {
                self.signal_closed(&to, closed.id, CloseReason::Undefined)
                    .await;
            }
        }

        let work = !candidates.is_empty() || !app_icon.is_empty();
        let wait = work && self.outbox.waiting() < MAX_PENDING;
        if work && !wait {
            tracing::debug!("too many notifications wait for pictures; {id} gets none");
        }
        let ticket = self.outbox.push_posted(notified.posted, !wait);
        if wait {
            let resolver = self.resolver.clone();
            let cache_dir = self.cache_dir.clone();
            self.looks.spawn_local(async move {
                let work = tokio::task::spawn_blocking(move || {
                    look_up(&app_icon, &candidates, &resolver, cache_dir.as_deref())
                });
                let looked = match timeout(IMAGE_TIMEOUT, work).await {
                    Ok(Ok(looked)) => looked,
                    Ok(Err(err)) => {
                        tracing::error!("looking up a notification image failed: {err}");
                        Looked::default()
                    }
                    Err(_) => {
                        tracing::warn!("a notification image took longer than {IMAGE_TIMEOUT:?}");
                        Looked::default()
                    }
                };
                Done { ticket, looked }
            });
        }
        self.flush();
        id
    }

    async fn looked(&mut self, done: Done) {
        let Looked { icon, image } = done.looked;
        self.outbox.finish(done.ticket, |posted| {
            if let Some(icon) = icon {
                posted.app_icon = icon;
            }
            posted.image = image;
        });
        self.flush();
    }

    /// Publishes what is ready.
    fn flush(&mut self) {
        for item in self.outbox.take_ready() {
            match item {
                Item::Posted(posted) => self.ctx.publish(POSTED, &posted),
                Item::Closed(closed) => self.ctx.publish(CLOSED, &closed),
            }
        }
    }

    /// Closes one open notification: publishes it and tells its sender.
    async fn close(&mut self, id: u32, reason: CloseReason) {
        let Some(closed) = self.store.close(id, reason) else {
            return;
        };
        let sender = self.senders.remove(&id).flatten();
        self.outbox.push_closed(closed);
        self.flush();
        if let Some(to) = sender {
            self.signal_closed(&to, id, reason).await;
        }
    }

    async fn expire(&mut self) {
        let now = self.now();
        for closed in self.store.expire(now) {
            let sender = self.senders.remove(&closed.id).flatten();
            let id = closed.id;
            self.outbox.push_closed(closed);
            self.flush();
            if let Some(to) = sender {
                self.signal_closed(&to, id, CloseReason::Expired).await;
            }
        }
    }

    async fn close_all(&mut self) {
        let mut ids: Vec<u32> = self.senders.keys().copied().collect();
        ids.sort_unstable();
        for id in ids {
            self.close(id, CloseReason::Undefined).await;
        }
    }

    async fn signal_closed(&self, to: &OwnedUniqueName, id: u32, reason: CloseReason) {
        let sent = timeout(
            SIGNAL_TIMEOUT,
            server::emit_closed(&self.conn, to, id, reason.code()),
        )
        .await;
        log_signal("NotificationClosed", sent);
    }

    async fn command(&mut self, command: Command) {
        match command.channel() {
            INVOKE => {
                let reply = match command.args::<NotificationInvokeArgs>() {
                    Ok(args) => self.invoke(args).await,
                    Err(err) => return self.ctx.fail(command, err),
                };
                self.ctx.reply(command, &reply);
            }
            CLOSE => {
                let reply = match command.args::<NotificationCloseArgs>() {
                    Ok(args) => self.dismiss(args).await,
                    Err(err) => return self.ctx.fail(command, err),
                };
                self.ctx.reply(command, &reply);
            }
            SET_DND => {
                let reply = match command.args::<NotificationSetDndArgs>() {
                    Ok(args) => self.set_dnd(args),
                    Err(err) => return self.ctx.fail(command, err),
                };
                self.ctx.reply(command, &reply);
            }
            CLEAR => {
                let reply = match command.args::<NotificationClearArgs>() {
                    Ok(NotificationClearArgs {}) => self.clear().await,
                    Err(err) => return self.ctx.fail(command, err),
                };
                self.ctx.reply(command, &reply);
            }
            other => {
                tracing::error!("notifications was given the command '{other}'");
                // Dropping it answers with an error.
            }
        }
    }

    /// `notifications.invoke`: tells the sender which action was chosen. The notification stays.
    async fn invoke(&mut self, args: NotificationInvokeArgs) -> NotificationCommandReply {
        if !self.owned {
            return not_serving();
        }
        if let Err(err) = self.store.invoke(args.id, &args.action) {
            return err.to_reply();
        }
        let Some(Some(to)) = self.senders.get(&args.id).cloned() else {
            return failed("the sender of the notification is unknown");
        };
        let sent = timeout(
            SIGNAL_TIMEOUT,
            server::emit_action(&self.conn, &to, args.id, &args.action),
        )
        .await;
        match sent {
            Ok(Ok(())) => ok(),
            Ok(Err(err)) => failed(&format!("sending ActionInvoked failed: {err}")),
            Err(_) => failed("sending ActionInvoked timed out"),
        }
    }

    /// `notifications.set_dnd`: works without the bus name, as the flag is the shell's own.
    fn set_dnd(&mut self, args: NotificationSetDndArgs) -> NotificationCommandReply {
        if let Some(changed) = self.dnd.set(args.enabled) {
            self.ctx.publish(DND, &changed);
        }
        ok()
    }

    /// `notifications.clear`: the user dismissed everything.
    async fn clear(&mut self) -> NotificationCommandReply {
        if !self.owned {
            return not_serving();
        }
        let mut told = Vec::new();
        for closed in self.store.clear(CloseReason::Dismissed) {
            told.push((closed.id, self.senders.remove(&closed.id).flatten()));
            self.outbox.push_closed(closed);
        }
        self.flush();
        self.signal_all(by_sender(told), CloseReason::Dismissed)
            .await;
        ok()
    }

    /// Sends `NotificationClosed` to every sender at once, each in its own task and the whole
    /// batch under one [`SIGNAL_TIMEOUT`], so that one stuck client doesn't delay the rest.
    async fn signal_all(&self, batches: Vec<(OwnedUniqueName, Vec<u32>)>, reason: CloseReason) {
        let mut sending = JoinSet::new();
        for (to, ids) in batches {
            let conn = self.conn.clone();
            sending.spawn_local(async move {
                for id in ids {
                    if let Err(err) = server::emit_closed(&conn, &to, id, reason.code()).await {
                        tracing::warn!("sending NotificationClosed to {to}: {err}");
                        break;
                    }
                }
            });
        }
        let all = async { while sending.join_next().await.is_some() {} };
        if timeout(SIGNAL_TIMEOUT, all).await.is_err() {
            tracing::warn!("sending NotificationClosed timed out for some clients");
            // Dropping the set cancels what is left.
        }
    }

    /// `notifications.close`: the user dismissed it.
    async fn dismiss(&mut self, args: NotificationCloseArgs) -> NotificationCommandReply {
        if !self.owned {
            return not_serving();
        }
        if self.store.get(args.id).is_none() {
            return failed("unknown notification");
        }
        self.close(args.id, CloseReason::Dismissed).await;
        ok()
    }
}

/// Groups ids by who is to be told, senders in order of first appearance and ids in the order
/// given. Ids without a known sender are left out.
fn by_sender<K: Eq + Hash + Clone>(ids: Vec<(u32, Option<K>)>) -> Vec<(K, Vec<u32>)> {
    let mut groups: Vec<(K, Vec<u32>)> = Vec::new();
    for (id, sender) in ids {
        let Some(sender) = sender else { continue };
        match groups.iter_mut().find(|(key, _)| *key == sender) {
            Some((_, list)) => list.push(id),
            None => groups.push((sender, vec![id])),
        }
    }
    groups
}

fn log_signal(name: &str, sent: Result<zbus::Result<()>, tokio::time::error::Elapsed>) {
    match sent {
        Ok(Ok(())) => {}
        Ok(Err(err)) => tracing::warn!("sending {name}: {err}"),
        Err(_) => tracing::warn!("sending {name} timed out"),
    }
}

fn ok() -> NotificationCommandReply {
    NotificationCommandReply {
        ok: true,
        error: None,
    }
}

fn failed(message: &str) -> NotificationCommandReply {
    NotificationCommandReply {
        ok: false,
        error: Some(message.to_owned()),
    }
}

fn not_serving() -> NotificationCommandReply {
    failed("this shell does not own org.freedesktop.Notifications")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn posted(id: u32) -> NotificationPosted {
        NotificationPosted {
            id,
            app_name: String::new(),
            app_icon: String::new(),
            summary: String::new(),
            body: String::new(),
            actions: Vec::new(),
            image: None,
            expire_timeout_ms: -1,
        }
    }

    fn closed(id: u32) -> NotificationClosed {
        NotificationClosed {
            id,
            reason: "closed".into(),
        }
    }

    fn ids(items: &[Item]) -> Vec<(char, u32)> {
        items
            .iter()
            .map(|item| match item {
                Item::Posted(p) => ('p', p.id),
                Item::Closed(c) => ('c', c.id),
            })
            .collect()
    }

    #[test]
    fn a_waiting_notification_holds_back_the_ones_behind_it() {
        let mut outbox = Outbox::default();
        let first = outbox.push_posted(posted(1), false);
        let second = outbox.push_posted(posted(2), false);
        outbox.push_posted(posted(3), true);
        outbox.push_closed(closed(3));
        assert_eq!(outbox.waiting(), 2);
        assert!(outbox.take_ready().is_empty());

        // The later picture is done first; nothing moves yet.
        outbox.finish(second, |_| {});
        assert!(outbox.take_ready().is_empty());

        outbox.finish(first, |posted| posted.app_icon = "/icon.png".into());
        let items = outbox.take_ready();
        assert_eq!(ids(&items), [('p', 1), ('p', 2), ('p', 3), ('c', 3)]);
        assert!(matches!(&items[0], Item::Posted(p) if p.app_icon == "/icon.png"));
        assert_eq!(outbox.waiting(), 0);
        assert!(outbox.take_ready().is_empty());
    }

    #[test]
    fn closing_never_overtakes_its_own_post() {
        let mut outbox = Outbox::default();
        let ticket = outbox.push_posted(posted(7), false);
        outbox.push_closed(closed(7));
        assert!(outbox.take_ready().is_empty());
        outbox.finish(ticket, |_| {});
        assert_eq!(ids(&outbox.take_ready()), [('p', 7), ('c', 7)]);
    }

    #[test]
    fn a_batch_of_closings_waits_behind_a_notification_that_waits() {
        let mut outbox = Outbox::default();
        let ticket = outbox.push_posted(posted(1), false);
        outbox.push_posted(posted(2), true);
        for id in [1, 2] {
            outbox.push_closed(closed(id));
        }
        assert!(outbox.take_ready().is_empty());
        outbox.finish(ticket, |_| {});
        assert_eq!(
            ids(&outbox.take_ready()),
            [('p', 1), ('p', 2), ('c', 1), ('c', 2)]
        );
    }

    #[test]
    fn signals_are_grouped_by_sender_in_id_order() {
        let groups = by_sender(vec![
            (1, Some(":1.5")),
            (2, Some(":1.9")),
            (3, None),
            (4, Some(":1.5")),
        ]);
        assert_eq!(groups, [(":1.5", vec![1, 4]), (":1.9", vec![2])]);
        assert!(by_sender::<&str>(Vec::new()).is_empty());
    }

    #[test]
    fn finishing_an_unknown_ticket_changes_nothing() {
        let mut outbox = Outbox::default();
        outbox.push_posted(posted(1), false);
        outbox.finish(99, |_| {});
        assert_eq!(outbox.waiting(), 1);
    }

    #[test]
    fn the_first_candidate_that_resolves_wins() {
        let candidates = vec![
            Candidate::Path("/missing.png".into()),
            Candidate::Path("/b.png".into()),
            Candidate::Path("/c.png".into()),
        ];
        let mut asked = Vec::new();
        let image = first_image(&candidates, |candidate| {
            let Candidate::Path(path) = candidate else {
                return None;
            };
            asked.push(path.clone());
            (path != "/missing.png").then(|| server::path_image(Path::new(path), None, None))
        });
        assert_eq!(image.map(|i| i.value), Some("/b.png".to_owned()));
        assert_eq!(asked, ["/missing.png", "/b.png"]);
        assert_eq!(first_image(&[], |_| None), None);
    }
}
