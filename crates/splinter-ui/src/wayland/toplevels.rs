//! `toplevels.*`: the open windows through `zwlr_foreign_toplevel_management_v1`, and
//! activating, closing and maximizing them. Spec: `docs/services.md` → toplevels.
//!
//! The protocol sends a window's changes one event at a time and ends each batch with `done`.
//! [`Reducer`] keeps them pending until `done`, so the list never shows half an update, and gives
//! every window an id of its own: the compositor's handles carry none, and ours are never reused
//! while the process runs.

use std::sync::{Arc, OnceLock};

use serde_json::Value;
use smithay_client_toolkit::{
    dispatch2::Dispatch2,
    reexports::{
        client::{
            Connection, Proxy, QueueHandle, backend::ObjectData, globals::GlobalList,
            protocol::wl_seat::WlSeat,
        },
        protocols_wlr::foreign_toplevel::v1::client::{
            zwlr_foreign_toplevel_handle_v1::{self, ZwlrForeignToplevelHandleV1},
            zwlr_foreign_toplevel_manager_v1::{self, ZwlrForeignToplevelManagerV1},
        },
    },
};
use splinter_ipc::broker::Broker;
use splinter_ipc::schema::SchemaError;
use splinter_ipc::schema::toplevels::{
    Toplevel, ToplevelIdArgs, ToplevelList, ToplevelSetMaximizedArgs, ToplevelsReply,
};

use super::{Queue, register_queued};
use crate::app::App;

const CHANNEL: &str = "toplevels.list";

/// What a window says about itself. Every event replaces one field whole.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Fields {
    title: String,
    app_id: String,
    minimized: bool,
    maximized: bool,
    activated: bool,
    fullscreen: bool,
    /// Our id of the parent. It may name a window not announced yet, or one that is gone: it is
    /// looked up when the list is built.
    parent: Option<u32>,
}

#[derive(Debug)]
struct Window {
    id: u32,
    /// The latest value of every field, what the next `done` commits.
    pending: Fields,
    /// What the last `done` committed. `None` until the first one: the window is not listed yet.
    shown: Option<Fields>,
}

/// One event of a window's handle, already decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Event {
    Title(String),
    AppId(String),
    /// The `state` array, as the flags it holds.
    State(Flags),
    Parent(Option<u32>),
    Done,
    Closed,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Flags {
    pub minimized: bool,
    pub maximized: bool,
    pub activated: bool,
    pub fullscreen: bool,
}

/// The `state` array: native-endian `u32`s, one per flag that is set. Values this version
/// doesn't know are skipped, and so are trailing bytes that don't make a whole value.
pub(crate) fn flags(state: &[u8]) -> Flags {
    let mut flags = Flags::default();
    for chunk in state.as_chunks::<4>().0 {
        let value = u32::from_ne_bytes(*chunk);
        match value {
            0 => flags.maximized = true,
            1 => flags.minimized = true,
            2 => flags.activated = true,
            3 => flags.fullscreen = true,
            _ => {}
        }
    }
    flags
}

/// The windows the compositor reported and the ids we gave them.
#[derive(Debug)]
pub(crate) struct Reducer {
    /// In the order the compositor announced them.
    windows: Vec<Window>,
    /// The next id. `0` is "no parent" in the payload, so ids start at 1.
    next_id: Option<u32>,
}

impl Default for Reducer {
    fn default() -> Self {
        Self {
            windows: Vec::new(),
            next_id: Some(1),
        }
    }
}

impl Reducer {
    /// A new window was announced. `None` once every id has been used: the window is ignored
    /// rather than given an id someone may still hold.
    pub fn open(&mut self) -> Option<u32> {
        let id = self.next_id?;
        self.next_id = id.checked_add(1);
        self.windows.push(Window {
            id,
            pending: Fields::default(),
            shown: None,
        });
        Some(id)
    }

    /// Apply one event of window `id`. Events of a window that is closed, or never was one of
    /// ours, change nothing: a compositor may still have some in flight.
    pub fn apply(&mut self, id: u32, event: Event) {
        let Some(index) = self.windows.iter().position(|w| w.id == id) else {
            return;
        };
        let window = &mut self.windows[index];
        match event {
            Event::Title(title) => window.pending.title = title,
            Event::AppId(app_id) => window.pending.app_id = app_id,
            Event::State(state) => {
                window.pending.minimized = state.minimized;
                window.pending.maximized = state.maximized;
                window.pending.activated = state.activated;
                window.pending.fullscreen = state.fullscreen;
            }
            Event::Parent(parent) => window.pending.parent = parent,
            Event::Done => window.shown = Some(window.pending.clone()),
            Event::Closed => {
                self.windows.remove(index);
            }
        }
    }

    /// Forget every window, as when the compositor ends the protocol. Ids go on counting.
    pub fn clear(&mut self) {
        self.windows.clear();
    }

    /// The windows that have had their first `done`.
    pub fn list(&self) -> ToplevelList {
        let listed = |id: u32| self.windows.iter().any(|w| w.id == id && w.shown.is_some());
        let toplevels = self
            .windows
            .iter()
            .filter_map(|w| {
                let shown = w.shown.as_ref()?;
                // A parent that is gone, not announced yet or the window itself reads as none.
                let parent_id = shown
                    .parent
                    .filter(|parent| *parent != w.id && listed(*parent))
                    .unwrap_or(0);
                Some(Toplevel {
                    id: w.id,
                    title: shown.title.clone(),
                    app_id: shown.app_id.clone(),
                    minimized: shown.minimized,
                    maximized: shown.maximized,
                    activated: shown.activated,
                    fullscreen: shown.fullscreen,
                    parent_id,
                })
            })
            .collect();
        ToplevelList { toplevels }
    }
}

/// Why a command did not reach the compositor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The compositor lacks the protocol, or ended it.
    Unavailable,
    UnknownWindow(u32),
    NoSeat,
}

/// The reply to a `toplevels.*` command.
pub(crate) fn reply(result: Result<(), Failure>) -> Value {
    let reply = match result {
        Ok(()) => ToplevelsReply {
            ok: true,
            error: None,
        },
        Err(failure) => ToplevelsReply {
            ok: false,
            error: Some(match failure {
                Failure::Unavailable => "the compositor has no foreign toplevel management".into(),
                Failure::UnknownWindow(id) => format!("no window has id {id}"),
                Failure::NoSeat => "there is no seat to activate the window for".into(),
            }),
        },
    };
    serde_json::to_value(reply).expect("a reply is plain data")
}

#[derive(Debug, Clone, Copy)]
enum Command {
    Activate(u32),
    Close(u32),
    SetMaximized(u32, bool),
}

/// The protocol's state in the [`App`].
pub(crate) struct Toplevels {
    /// `None` if the compositor lacks the global, or sent `finished`.
    manager: Option<ZwlrForeignToplevelManagerV1>,
    reducer: Reducer,
    /// The compositor's handle of each open window.
    handles: Vec<(u32, ZwlrForeignToplevelHandleV1)>,
    queue: Queue<Command>,
    /// What `toplevels.list` last said.
    published: Option<ToplevelList>,
}

impl Toplevels {
    pub fn bind(globals: &GlobalList, qh: &QueueHandle<App>) -> Self {
        let manager = match globals.bind(qh, 1..=3, ManagerData) {
            Ok(manager) => Some(manager),
            Err(err) => {
                tracing::info!("no window list (zwlr_foreign_toplevel_manager_v1: {err})");
                None
            }
        };
        Self {
            manager,
            reducer: Reducer::default(),
            handles: Vec::new(),
            queue: Queue::default(),
            published: None,
        }
    }

    pub fn register(&self, broker: &mut Broker) -> Result<(), SchemaError> {
        let queue = &self.queue;
        register_queued(broker, queue, "toplevels.activate", |a: ToplevelIdArgs| {
            Command::Activate(a.id)
        })?;
        register_queued(broker, queue, "toplevels.close", |a: ToplevelIdArgs| {
            Command::Close(a.id)
        })?;
        register_queued(
            broker,
            queue,
            "toplevels.set_maximized",
            |a: ToplevelSetMaximizedArgs| Command::SetMaximized(a.id, a.maximized),
        )
    }

    /// Answer the queued commands, then say what changed on `toplevels.list`.
    pub fn pump(&mut self, broker: &mut Broker, seat: &impl Fn() -> Option<WlSeat>) -> bool {
        let mut did = false;
        loop {
            let next = self.queue.borrow_mut().pop_front();
            let Some((request, command)) = next else {
                break;
            };
            did = true;
            broker.complete(request, Ok(reply(self.run(command, seat))));
        }
        did | self.publish(broker)
    }

    fn run(&self, command: Command, seat: &impl Fn() -> Option<WlSeat>) -> Result<(), Failure> {
        if self.manager.is_none() {
            return Err(Failure::Unavailable);
        }
        let (Command::Activate(id) | Command::Close(id) | Command::SetMaximized(id, _)) = command;
        let handle = self
            .handles
            .iter()
            .find(|(owner, _)| *owner == id)
            .map(|(_, handle)| handle)
            .ok_or(Failure::UnknownWindow(id))?;
        match command {
            Command::Activate(_) => handle.activate(&seat().ok_or(Failure::NoSeat)?),
            Command::Close(_) => handle.close(),
            Command::SetMaximized(_, true) => handle.set_maximized(),
            Command::SetMaximized(_, false) => handle.unset_maximized(),
        }
        Ok(())
    }

    /// Say on `toplevels.list` what the windows are, if that changed. Returns whether it did.
    /// The first call always publishes, so a compositor without the protocol says "none".
    fn publish(&mut self, broker: &mut Broker) -> bool {
        let list = self.reducer.list();
        if self.published.as_ref() == Some(&list) {
            return false;
        }
        match serde_json::to_value(&list) {
            Ok(payload) => {
                if let Err(err) = broker.publish(CHANNEL, payload) {
                    tracing::warn!("publishing {CHANNEL}: {err}");
                }
            }
            Err(err) => tracing::warn!("encoding {CHANNEL}: {err}"),
        }
        self.published = Some(list);
        true
    }

    /// The compositor announced a window.
    fn opened(&mut self, handle: &ZwlrForeignToplevelHandleV1) {
        match self.reducer.open() {
            Some(id) => {
                if let Some(data) = handle.data::<HandleData>() {
                    let _ = data.id.set(id);
                }
                self.handles.push((id, handle.clone()));
            }
            None => {
                tracing::warn!("out of window ids, ignoring a window");
                handle.destroy();
            }
        }
    }

    fn event(&mut self, id: u32, event: Event) {
        let closed = event == Event::Closed;
        self.reducer.apply(id, event);
        if closed && let Some(index) = self.handles.iter().position(|(owner, _)| *owner == id) {
            // The handle is only ours to destroy after `closed`.
            self.handles.remove(index).1.destroy();
        }
    }

    /// The compositor ended the protocol: no handle will change again.
    fn finished(&mut self) {
        tracing::warn!(
            "the compositor ended foreign toplevel management, the window list is empty"
        );
        self.manager = None;
        self.reducer.clear();
        for (_, handle) in self.handles.drain(..) {
            handle.destroy();
        }
    }
}

/// User data of the manager.
pub(crate) struct ManagerData;

/// User data of a window's handle. The id is set when the manager announces it, which is
/// before any event of the handle.
#[derive(Default)]
pub(crate) struct HandleData {
    id: OnceLock<u32>,
}

impl Dispatch2<ZwlrForeignToplevelManagerV1, App> for ManagerData {
    fn event(
        &self,
        app: &mut App,
        _: &ZwlrForeignToplevelManagerV1,
        event: zwlr_foreign_toplevel_manager_v1::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        match event {
            zwlr_foreign_toplevel_manager_v1::Event::Toplevel { toplevel } => {
                app.wayland.toplevels.opened(&toplevel);
            }
            zwlr_foreign_toplevel_manager_v1::Event::Finished => {
                app.wayland.toplevels.finished();
            }
            _ => {}
        }
    }

    fn event_created_child(opcode: u16, qh: &QueueHandle<App>) -> Arc<dyn ObjectData> {
        match opcode {
            zwlr_foreign_toplevel_manager_v1::EVT_TOPLEVEL_OPCODE => {
                qh.make_data::<ZwlrForeignToplevelHandleV1, _>(HandleData::default())
            }
            _ => {
                unreachable!("zwlr_foreign_toplevel_manager_v1 creates objects only in `toplevel`")
            }
        }
    }
}

impl Dispatch2<ZwlrForeignToplevelHandleV1, App> for HandleData {
    fn event(
        &self,
        app: &mut App,
        _: &ZwlrForeignToplevelHandleV1,
        event: zwlr_foreign_toplevel_handle_v1::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        use zwlr_foreign_toplevel_handle_v1::Event as E;
        // No id: the window was refused one.
        let Some(&id) = self.id.get() else { return };
        let event = match event {
            E::Title { title } => Event::Title(title),
            E::AppId { app_id } => Event::AppId(app_id),
            E::State { state } => Event::State(flags(&state)),
            E::Parent { parent } => Event::Parent(
                parent.and_then(|parent| parent.data::<HandleData>()?.id.get().copied()),
            ),
            E::Done => Event::Done,
            E::Closed => Event::Closed,
            // Which outputs it is on is not part of the payload.
            _ => return,
        };
        app.wayland.toplevels.event(id, event);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn open(reducer: &mut Reducer, title: &str) -> u32 {
        let id = reducer.open().unwrap();
        reducer.apply(id, Event::Title(title.into()));
        reducer.apply(id, Event::Done);
        id
    }

    fn titles(reducer: &Reducer) -> Vec<String> {
        reducer
            .list()
            .toplevels
            .into_iter()
            .map(|t| t.title)
            .collect()
    }

    #[test]
    fn a_window_is_listed_after_its_first_done() {
        let mut reducer = Reducer::default();
        let id = reducer.open().unwrap();
        reducer.apply(id, Event::Title("a".into()));
        reducer.apply(id, Event::AppId("app".into()));
        assert!(reducer.list().toplevels.is_empty());
        reducer.apply(id, Event::Done);
        let list = reducer.list().toplevels;
        assert_eq!(
            (list[0].id, list[0].title.as_str(), list[0].app_id.as_str()),
            (id, "a", "app")
        );
    }

    #[test]
    fn changes_show_only_at_done() {
        let mut reducer = Reducer::default();
        let id = open(&mut reducer, "old");
        reducer.apply(id, Event::Title("new".into()));
        reducer.apply(
            id,
            Event::State(Flags {
                maximized: true,
                activated: true,
                ..Flags::default()
            }),
        );
        let before = reducer.list().toplevels.remove(0);
        assert_eq!(before.title, "old");
        assert!(!before.maximized && !before.activated);
        reducer.apply(id, Event::Done);
        let after = reducer.list().toplevels.remove(0);
        assert_eq!(after.title, "new");
        assert!(after.maximized && after.activated && !after.minimized && !after.fullscreen);
    }

    #[test]
    fn a_done_that_changes_nothing_leaves_the_list_equal() {
        let mut reducer = Reducer::default();
        let id = open(&mut reducer, "a");
        let before = reducer.list();
        reducer.apply(id, Event::Done);
        reducer.apply(id, Event::Title("a".into()));
        reducer.apply(id, Event::Done);
        assert_eq!(reducer.list(), before);
    }

    #[test]
    fn ids_are_stable_and_never_reused() {
        let mut reducer = Reducer::default();
        let a = open(&mut reducer, "a");
        let b = open(&mut reducer, "b");
        reducer.apply(a, Event::Title("a2".into()));
        reducer.apply(a, Event::Done);
        assert_eq!(
            reducer
                .list()
                .toplevels
                .iter()
                .map(|t| t.id)
                .collect::<Vec<_>>(),
            [a, b]
        );
        reducer.apply(a, Event::Closed);
        let c = open(&mut reducer, "c");
        assert!(c != a && c != b);
        assert_eq!(
            reducer
                .list()
                .toplevels
                .iter()
                .map(|t| t.id)
                .collect::<Vec<_>>(),
            [b, c]
        );
        assert_eq!(a, 1, "ids start at 1: 0 means no parent");
    }

    #[test]
    fn events_after_closed_change_nothing() {
        let mut reducer = Reducer::default();
        let a = open(&mut reducer, "a");
        open(&mut reducer, "b");
        reducer.apply(a, Event::Closed);
        let before = reducer.list();
        for event in [
            Event::Title("zombie".into()),
            Event::State(Flags {
                activated: true,
                ..Flags::default()
            }),
            Event::Parent(Some(2)),
            Event::Done,
            Event::Closed,
        ] {
            reducer.apply(a, event);
        }
        assert_eq!(reducer.list(), before);
        // Nor does an id that was never handed out.
        reducer.apply(99, Event::Done);
        assert_eq!(reducer.list(), before);
    }

    #[test]
    fn a_window_closed_before_its_first_done_is_never_listed() {
        let mut reducer = Reducer::default();
        let id = reducer.open().unwrap();
        reducer.apply(id, Event::Closed);
        assert!(reducer.list().toplevels.is_empty());
    }

    #[test]
    fn parents_resolve_when_the_list_is_built() {
        let mut reducer = Reducer::default();
        let child = reducer.open().unwrap();
        // The parent is announced after the child that names it.
        reducer.apply(child, Event::Parent(Some(2)));
        reducer.apply(child, Event::Done);
        assert_eq!(
            reducer.list().toplevels[0].parent_id,
            0,
            "not announced yet"
        );
        let parent = open(&mut reducer, "parent");
        assert_eq!(parent, 2);
        let list = reducer.list().toplevels;
        assert_eq!((list[0].parent_id, list[1].parent_id), (2, 0));
        // The parent goes away: the dialog is left without one.
        reducer.apply(parent, Event::Closed);
        assert_eq!(reducer.list().toplevels[0].parent_id, 0);
        // A parent can be cleared, and a window can't be its own.
        reducer.apply(child, Event::Parent(Some(child)));
        reducer.apply(child, Event::Done);
        assert_eq!(reducer.list().toplevels[0].parent_id, 0);
    }

    #[test]
    fn the_state_array_is_decoded() {
        let bytes =
            |values: &[u32]| -> Vec<u8> { values.iter().flat_map(|v| v.to_ne_bytes()).collect() };
        assert_eq!(flags(&[]), Flags::default());
        assert_eq!(
            flags(&bytes(&[0, 2])),
            Flags {
                maximized: true,
                activated: true,
                ..Flags::default()
            }
        );
        assert_eq!(
            flags(&bytes(&[1, 3, 77])),
            Flags {
                minimized: true,
                fullscreen: true,
                ..Flags::default()
            }
        );
        // A torn value is ignored.
        let mut torn = bytes(&[2]);
        torn.extend([1, 0]);
        assert_eq!(
            flags(&torn),
            Flags {
                activated: true,
                ..Flags::default()
            }
        );
    }

    #[test]
    fn running_out_of_ids_refuses_the_window() {
        let mut reducer = Reducer {
            next_id: Some(u32::MAX),
            ..Reducer::default()
        };
        assert_eq!(reducer.open(), Some(u32::MAX));
        assert_eq!(reducer.open(), None);
        assert_eq!(reducer.open(), None);
    }

    #[test]
    fn clear_empties_the_list_and_keeps_counting() {
        let mut reducer = Reducer::default();
        let a = open(&mut reducer, "a");
        reducer.clear();
        assert!(reducer.list().toplevels.is_empty());
        assert_eq!(reducer.open(), Some(a + 1));
    }

    #[test]
    fn the_list_passes_the_schema() {
        let mut reducer = Reducer::default();
        open(&mut reducer, "a");
        open(&mut reducer, "");
        let payload = serde_json::to_value(reducer.list()).unwrap();
        splinter_ipc::schema::validate_event(CHANNEL, &payload).unwrap();
        let empty = serde_json::to_value(Reducer::default().list()).unwrap();
        assert_eq!(empty, json!({ "toplevels": [] }));
        splinter_ipc::schema::validate_event(CHANNEL, &empty).unwrap();
    }

    #[test]
    fn titles_are_kept_as_sent() {
        let mut reducer = Reducer::default();
        open(&mut reducer, "quote \" and \u{1b}[0m and émoji 🙂");
        assert_eq!(titles(&reducer), ["quote \" and \u{1b}[0m and émoji 🙂"]);
    }

    #[test]
    fn replies_name_the_failure() {
        assert_eq!(reply(Ok(())), json!({ "ok": true, "error": null }));
        for failure in [
            Failure::Unavailable,
            Failure::UnknownWindow(5),
            Failure::NoSeat,
        ] {
            let value = reply(Err(failure));
            splinter_ipc::schema::validate_reply("toplevels.close", &value).unwrap();
            assert_eq!(value["ok"], json!(false));
            assert!(value["error"].as_str().is_some_and(|e| !e.is_empty()));
        }
        assert_eq!(
            reply(Err(Failure::UnknownWindow(5)))["error"],
            "no window has id 5"
        );
    }

    #[test]
    fn commands_are_queued_and_a_bad_payload_refused() {
        use splinter_ipc::Envelope;
        let mut broker = Broker::new();
        let queue = Queue::<Command>::default();
        let client = broker.connect();
        register_queued(
            &mut broker,
            &queue,
            "toplevels.close",
            |a: ToplevelIdArgs| Command::Close(a.id),
        )
        .unwrap();
        let send = |broker: &mut Broker, payload: Value| {
            let text = json!({"v": 1, "type": "command", "id": payload.to_string(), "channel": "toplevels.close", "payload": payload});
            broker
                .handle(client, serde_json::from_value::<Envelope>(text).unwrap())
                .unwrap();
        };
        send(&mut broker, json!({ "id": 4 }));
        assert!(matches!(
            queue.borrow_mut().pop_front(),
            Some((_, Command::Close(4)))
        ));
        send(&mut broker, json!({ "id": "4" }));
        assert!(queue.borrow().is_empty());
        assert!(broker.drain_one().is_some());
    }
}
