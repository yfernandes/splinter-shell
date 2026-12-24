//! Tray items, hosted through `system-tray`.
//!
//! Channels: `tray.items` and the command `tray.activate`, and the menu channels `tray.menu`,
//! `tray.menu.open` and `tray.menu.click`, which are [`menu`]'s.
//!
//! - [`client`]: the `system-tray` crate on its own thread, giving plain [`items::RawItem`]s.
//!   It also says what happens with an existing StatusNotifierWatcher, and when one goes away.
//! - [`items`]: the state, the choice of icon and the snapshot. Pure, and tested.
//! - [`menu`]: dbusmenu, for the one menu that is open. Its own proxy, not the crate's menu data.
//! - this file: the task that joins them. It looks up what the crate doesn't give (an item's
//!   object path), turns icons into files, publishes, and activates.
//!
//! **Icons are files.** Names go through [`crate::icons::IconResolver`] with the item's
//! `IconThemePath` searched first; pixmaps are written as PNG by [`crate::icons::pixmap`] into the
//! cache directory the service is given. Both block, so each runs in `spawn_blocking` with a
//! timeout, and an item waits for its first icon before it is published. Icons that arrive later
//! (`NewIcon`, `NewStatus` with an attention icon) are looked up the same way and replace the old
//! one when ready; a lookup for an icon that has been replaced since is dropped.
//!
//! **Watchers.** The crate serves the watcher when nobody does and is only a host when somebody
//! does, see [`client`]. This task adds one thing: whenever the owner of the watcher name changes,
//! including at start, it registers a host with the new owner, so that
//! `IsStatusNotifierHostRegistered` is true on a watcher that took over from another.
//!
//! Nothing polls. Everything waits for a signal: a message from the client, a lookup, a command.
//! A missing session bus, or a client that can't start, fails the run and the runtime restarts it
//! with backoff, publishing the empty list meanwhile.

pub mod client;
pub mod items;
pub mod menu;
pub mod proxy;

use std::cell::RefCell;
use std::convert::Infallible;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use futures_lite::StreamExt;
use splinter_ipc::schema::tray::{
    TrayActivateArgs, TrayCommandReply, TrayItemList, TrayMenu, TrayMenuClickArgs, TrayMenuOpenArgs,
};
use tokio::task::JoinSet;
use tokio::time::timeout;
use zbus::Connection;
use zbus::fdo::DBusProxy;
use zbus::names::{BusName, OwnedUniqueName};
use zbus::proxy::CacheProperties;

use crate::ctx::{Command, Commands, ServiceCtx, ServiceResult};
use crate::icons::IconResolver;
use crate::runtime::{Backoff, Service};
use client::Msg;
use items::{DEFAULT_PATH, IconSource, Job, RawItem, State, find_path, resolve_blocking};
use menu::Menus;
use proxy::{StatusNotifierItemProxy, StatusNotifierWatcherProxy};

const ITEMS: &str = "tray.items";
const ACTIVATE: &str = "tray.activate";
const MENU: &str = "tray.menu";
const MENU_OPEN: &str = "tray.menu.open";
const MENU_CLICK: &str = "tray.menu.click";

const WATCHER: &str = "org.kde.StatusNotifierWatcher";

/// How long the watcher gets to name an item's path, or to take a host.
const WATCHER_TIMEOUT: Duration = Duration::from_secs(3);

/// How long an item gets to answer an activation.
const CALL_TIMEOUT: Duration = Duration::from_secs(5);

/// How long one icon gets, the first theme scan included. The item is published without an icon
/// after that.
const ICON_TIMEOUT: Duration = Duration::from_secs(3);

/// Declares the service: two state channels and three commands.
///
/// `cache_dir` is where pixmaps are written, as `<cache_dir>/pixmaps/`. Without it, icons that
/// come as pixmaps only are left out; names still work.
///
/// Unavailable is no items.
pub fn service(cache_dir: Option<PathBuf>) -> Service {
    Service::new("tray", move |ctx, commands| {
        run(ctx, commands, cache_dir.clone())
    })
    .event(ITEMS, &TrayItemList { items: Vec::new() })
    .event(
        MENU,
        &TrayMenu {
            id: String::new(),
            items: Vec::new(),
        },
    )
    .command(ACTIVATE)
    .command(MENU_OPEN)
    .command(MENU_CLICK)
    .restart(Backoff::default())
}

/// A lookup that finished.
enum Done {
    Path {
        bus_name: String,
        epoch: u64,
        path: String,
    },
    Icon {
        bus_name: String,
        source: IconSource,
        icon: Option<splinter_ipc::schema::tray::TrayIcon>,
    },
}

async fn run(ctx: ServiceCtx, mut commands: Commands, cache_dir: Option<PathBuf>) -> ServiceResult {
    let conn = Connection::session().await?;
    // Reads the GTK settings files.
    let resolver = tokio::task::spawn_blocking(IconResolver::from_system).await?;
    let cache_dir = cache_dir.map(Arc::<PathBuf>::from);
    let mut client = client::start()?;
    let mut hosts = pin!(keep_host_registered(&conn));

    let mut state = State::new();
    let out = Out::new(&ctx);
    let mut menus = Menus::new(&ctx);
    // One task per lookup and per command, so a slow one holds up only itself.
    let mut lookups: JoinSet<Done> = JoinSet::new();
    let mut calls = JoinSet::new();
    loop {
        tokio::select! {
            // Returns only when the bus connection fails.
            Err(err) = &mut hosts => return Err(err.into()),
            message = client.messages.recv() => {
                let Some(message) = message else {
                    return Err("the tray client stopped".into());
                };
                let items = newest(message, &mut client.messages)?;
                for job in state.sync(items) {
                    start(&mut lookups, job, &conn, &resolver, &cache_dir);
                }
                out.publish(state.list());
                menus.items_changed(&state);
            }
            Some(done) = lookups.join_next(), if !lookups.is_empty() => match done {
                Ok(Done::Path { bus_name, epoch, path }) => {
                    state.path_found(&bus_name, epoch, path);
                    out.publish(state.list());
                }
                Ok(Done::Icon { bus_name, source, icon }) => {
                    state.icon_done(&bus_name, &source, icon);
                    out.publish(state.list());
                }
                Err(err) => tracing::error!("a tray lookup failed: {err}"),
            },
            command = commands.recv() => match command {
                Some(command) => match command.channel() {
                    ACTIVATE => {
                        let target = command.args::<TrayActivateArgs>().map(|args| {
                            let target = state.target(&args.id);
                            (args, target)
                        });
                        calls.spawn_local(activate(ctx.clone(), conn.clone(), command, target));
                    }
                    MENU_OPEN => match command.args::<TrayMenuOpenArgs>() {
                        Ok(args) => {
                            let target = state.target(&args.id);
                            menus.open(&mut calls, &conn, command, args.id, target);
                        }
                        Err(err) => ctx.fail(command, err),
                    },
                    MENU_CLICK => match command.args::<TrayMenuClickArgs>() {
                        Ok(args) => {
                            let target = state.target(&args.id);
                            menus.click(&mut calls, &conn, command, &args, &target);
                        }
                        Err(err) => ctx.fail(command, err),
                    },
                    other => {
                        tracing::error!("tray was given the command '{other}'");
                        // Dropping it answers with an error.
                    }
                },
                None => return Ok(()),
            },
            Some(done) = calls.join_next(), if !calls.is_empty() => {
                // A menu session that was replaced while it ran is cancelled, on purpose.
                if let Err(err) = done && !err.is_cancelled() {
                    tracing::error!("a tray command failed: {err}");
                }
            }
        }
    }
}

/// The latest list among what the client has sent, so a burst of changes is one publish.
fn newest(
    first: Msg,
    rest: &mut tokio::sync::mpsc::UnboundedReceiver<Msg>,
) -> Result<Vec<RawItem>, String> {
    let mut latest = Vec::new();
    let mut message = Some(first);
    while let Some(next) = message.take().or_else(|| rest.try_recv().ok()) {
        match next {
            Msg::Items(items) => latest = items,
            Msg::Failed(err) => return Err(format!("starting the tray client: {err}")),
        }
    }
    Ok(latest)
}

fn start(
    lookups: &mut JoinSet<Done>,
    job: Job,
    conn: &Connection,
    resolver: &IconResolver,
    cache_dir: &Option<Arc<PathBuf>>,
) {
    match job {
        Job::Path { bus_name, epoch } => {
            let conn = conn.clone();
            lookups.spawn_local(async move {
                let path = lookup_path(&conn, &bus_name).await;
                Done::Path {
                    bus_name,
                    epoch,
                    path,
                }
            });
        }
        Job::Icon { bus_name, source } => {
            let resolver = resolver.clone();
            let cache_dir = cache_dir.clone();
            lookups.spawn_local(async move {
                let work = {
                    let source = source.clone();
                    tokio::task::spawn_blocking(move || {
                        resolve_blocking(
                            &source,
                            &resolver,
                            cache_dir.as_deref().map(PathBuf::as_path),
                        )
                    })
                };
                let icon = match timeout(ICON_TIMEOUT, work).await {
                    Ok(Ok(icon)) => icon,
                    Ok(Err(err)) => {
                        tracing::error!("resolving a tray icon failed: {err}");
                        None
                    }
                    Err(_) => {
                        tracing::warn!("a tray icon took longer than {ICON_TIMEOUT:?}");
                        None
                    }
                };
                Done::Icon {
                    bus_name,
                    source,
                    icon,
                }
            });
        }
    }
}

/// What the last publish said, so that only a change is published.
struct Out {
    ctx: ServiceCtx,
    last: RefCell<Option<TrayItemList>>,
}

impl Out {
    fn new(ctx: &ServiceCtx) -> Self {
        Self {
            ctx: ctx.clone(),
            last: RefCell::new(None),
        }
    }

    fn publish(&self, list: TrayItemList) {
        let mut last = self.last.borrow_mut();
        if last.as_ref() != Some(&list) {
            self.ctx.publish(ITEMS, &list);
            *last = Some(list);
        }
    }
}

/// The unique name of whoever owns the watcher, or `None`. `GetNameOwner` starts nothing.
async fn watcher_owner(dbus: &DBusProxy<'_>) -> zbus::Result<Option<OwnedUniqueName>> {
    match dbus.get_name_owner(BusName::try_from(WATCHER)?).await {
        Ok(owner) => Ok(Some(owner)),
        Err(zbus::fdo::Error::NameHasNoOwner(_)) => Ok(None),
        Err(err) => Err(err.into()),
    }
}

async fn watcher_proxy(
    conn: &Connection,
    owner: OwnedUniqueName,
) -> zbus::Result<StatusNotifierWatcherProxy<'static>> {
    // On the owner's unique name, so a call can never start a watcher.
    StatusNotifierWatcherProxy::builder(conn)
        .destination(owner)
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

/// The object path an item registered under, or the default when the watcher can't say.
async fn lookup_path(conn: &Connection, bus_name: &str) -> String {
    let listed = async {
        let dbus = DBusProxy::new(conn).await?;
        let Some(owner) = watcher_owner(&dbus).await? else {
            return Ok(Vec::new());
        };
        watcher_proxy(conn, owner)
            .await?
            .registered_status_notifier_items()
            .await
    };
    match timeout(WATCHER_TIMEOUT, listed).await {
        Ok(Ok(list)) => find_path(&list, bus_name).unwrap_or_else(|| DEFAULT_PATH.to_owned()),
        Ok(Err(err)) => {
            tracing::debug!("the tray watcher's items: {err}");
            DEFAULT_PATH.to_owned()
        }
        Err(_) => {
            tracing::debug!("the tray watcher's items: timed out");
            DEFAULT_PATH.to_owned()
        }
    }
}

/// Registers a host with every watcher that appears, now and later.
///
/// Create the signal stream before the first read, so a change in between is queued. Returns only
/// when the bus connection fails.
async fn keep_host_registered(conn: &Connection) -> zbus::Result<Infallible> {
    let dbus = DBusProxy::new(conn).await?;
    let mut changes = dbus
        .receive_name_owner_changed_with_args(&[(0, WATCHER)])
        .await?;
    let host = format!("org.kde.StatusNotifierHost-{}-splinter", std::process::id());
    conn.request_name(host.as_str()).await?;
    loop {
        if let Some(owner) = watcher_owner(&dbus).await? {
            tracing::debug!("registering the tray host with {owner}");
            let register = async {
                watcher_proxy(conn, owner)
                    .await?
                    .register_status_notifier_host(&host)
                    .await
            };
            match timeout(WATCHER_TIMEOUT, register).await {
                Ok(Ok(())) => {}
                Ok(Err(err)) => tracing::warn!("registering the tray host: {err}"),
                Err(_) => tracing::warn!("registering the tray host: timed out"),
            }
        }
        if changes.next().await.is_none() {
            return Err(zbus::Error::Failure(
                "the bus stopped sending signals".into(),
            ));
        }
    }
}

/// Calls `Activate` or `SecondaryActivate` on the item and answers the command.
async fn activate(
    ctx: ServiceCtx,
    conn: Connection,
    command: Command,
    target: Result<(TrayActivateArgs, Option<(String, String)>), splinter_ipc::ErrorPayload>,
) {
    let (args, target) = match target {
        Ok(pair) => pair,
        Err(err) => return ctx.fail(command, err),
    };
    let reply = match target {
        None => failed("unknown tray item"),
        Some((bus_name, path)) => {
            let call = async {
                let item = StatusNotifierItemProxy::builder(&conn)
                    .destination(bus_name)
                    .path(path)
                    .build()
                    .await?;
                // The position is a hint; coordinates beyond i32 mean nothing to an item.
                let x = i32::try_from(args.x).unwrap_or(0);
                let y = i32::try_from(args.y).unwrap_or(0);
                if args.secondary {
                    item.secondary_activate(x, y).await
                } else {
                    item.activate(x, y).await
                }
            };
            match timeout(CALL_TIMEOUT, call).await {
                Ok(Ok(())) => TrayCommandReply {
                    ok: true,
                    error: None,
                },
                Ok(Err(err)) => failed(&format!("activation failed: {err}")),
                Err(_) => failed("activation timed out"),
            }
        }
    };
    ctx.reply(command, &reply);
}

fn failed(message: &str) -> TrayCommandReply {
    TrayCommandReply {
        ok: false,
        error: Some(message.to_owned()),
    }
}
