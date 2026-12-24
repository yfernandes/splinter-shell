//! The `system-tray` client, on a thread of its own.
//!
//! The crate does the protocol work: it serves a `StatusNotifierWatcher` when nobody else does,
//! registers as a host, reads each item and follows its property signals. Two things about it
//! decide why it lives on its own thread with its own runtime, behind plain data:
//!
//! - It brings zbus 5, and its types stay in this file.
//! - It spawns tasks that nothing can stop, and they hold its connection, and so the watcher name.
//!   Dropping the runtime ends them all, so a restarted service never leaves a second watcher
//!   behind. The thread ends when the [`Client`] handle is dropped.
//!
//! What the crate does about the watcher (`system-tray` 0.8.9, `Client::new`):
//!
//! - It always puts a watcher object on its connection and asks for `org.kde.StatusNotifierWatcher`
//!   *queued*. With no other watcher it owns the name and serves. With one (noctalia has it on the
//!   author's session), it waits in the queue and acts only as a host of the other.
//! - When the other watcher exits, the queue makes the crate the owner, and it drops every item it
//!   knew (one [`Event::Remove`] each): its own watcher starts empty and the applications register
//!   again, which a conforming one does when it sees the name change owner. It does not register
//!   a host with its own watcher then, which is why [`super::run`] does, on every change of owner.
//! - If another watcher restarts, the crate keeps its items, which is right while the applications
//!   run, and adds an item again when it registers again.
//!
//! Known faults of the crate that show up in what this file reads:
//!
//! - It keys an item by bus name only, so two items of one connection are one.
//! - It forgets the object path, so [`super::run`] asks the watcher for it.
//! - It reads every pixmap's height as its width, so only square icons come out right.

use std::thread::JoinHandle;

use system_tray::client::Client as TrayClient;
use system_tray::item::{IconPixmap, Status as TrayStatus, StatusNotifierItem};
use tokio::sync::{broadcast, mpsc, oneshot};

use super::items::{Pixmap, RawItem, Status};

/// What the thread tells the service.
#[derive(Debug)]
pub enum Msg {
    /// All items, whenever they changed. The first one comes when the client is up.
    Items(Vec<RawItem>),
    /// The client could not start.
    Failed(String),
}

/// The running client. Dropping it stops the thread.
pub struct Client {
    pub messages: mpsc::UnboundedReceiver<Msg>,
    /// Dropped with the handle, which the thread takes as the call to stop.
    _stop: oneshot::Sender<()>,
    _thread: JoinHandle<()>,
}

/// Starts the thread. The client itself starts on it, so this does not wait for the bus.
pub fn start() -> std::io::Result<Client> {
    let (out, messages) = mpsc::unbounded_channel();
    let (stop, stopped) = oneshot::channel();
    let thread = std::thread::Builder::new()
        .name("splinter-tray".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(err) => {
                    let _ = out.send(Msg::Failed(format!("creating a runtime: {err}")));
                    return;
                }
            };
            runtime.block_on(follow(out, stopped));
            // The runtime is dropped here and takes the crate's tasks and connection with it.
        })?;
    Ok(Client {
        messages,
        _stop: stop,
        _thread: thread,
    })
}

async fn follow(out: mpsc::UnboundedSender<Msg>, mut stopped: oneshot::Receiver<()>) {
    let client = match TrayClient::new().await {
        Ok(client) => client,
        Err(err) => {
            let _ = out.send(Msg::Failed(err.to_string()));
            return;
        }
    };
    // Subscribe before the first read, so a change in between is not lost.
    let mut events = client.subscribe();
    let mut last: Option<Vec<RawItem>> = None;
    loop {
        // Every event, and a lag, is answered with the whole current list: the crate keeps it up
        // to date before it sends the event, and a list can't miss a change.
        let items = current(&client);
        if last.as_ref() != Some(&items) {
            last = Some(items.clone());
            if out.send(Msg::Items(items)).is_err() {
                return;
            }
        }
        tokio::select! {
            _ = &mut stopped => return,
            event = events.recv() => match event {
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return,
            },
        }
    }
}

fn current(client: &TrayClient) -> Vec<RawItem> {
    let items = client.items();
    let items = items.lock().unwrap_or_else(|e| e.into_inner());
    items
        .iter()
        .map(|(bus_name, (item, _menu))| raw(bus_name, item))
        .collect()
}

fn raw(bus_name: &str, item: &StatusNotifierItem) -> RawItem {
    let (tooltip_title, tooltip_text) = item.tool_tip.as_ref().map_or((None, None), |t| {
        (Some(t.title.clone()), Some(t.description.clone()))
    });
    RawItem {
        bus_name: bus_name.to_owned(),
        id: item.id.clone(),
        title: item.title.clone(),
        status: match item.status {
            TrayStatus::Unknown => Status::Unknown,
            TrayStatus::Passive => Status::Passive,
            TrayStatus::Active => Status::Active,
            TrayStatus::NeedsAttention => Status::NeedsAttention,
        },
        icon_theme_path: item.icon_theme_path.clone(),
        icon_name: item.icon_name.clone(),
        icon_pixmaps: pixmaps(item.icon_pixmap.as_deref()),
        attention_icon_name: item.attention_icon_name.clone(),
        attention_icon_pixmaps: pixmaps(item.attention_icon_pixmap.as_deref()),
        tooltip_title,
        tooltip_text,
    }
}

fn pixmaps(list: Option<&[IconPixmap]>) -> Vec<Pixmap> {
    list.unwrap_or_default()
        .iter()
        .map(|p| Pixmap {
            width: p.width,
            height: p.height,
            data: p.pixels.clone(),
        })
        .collect()
}
