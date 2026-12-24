//! Tray menus: `tray.menu`, `tray.menu.open` and `tray.menu.click`, over `com.canonical.dbusmenu`.
//!
//! The `system-tray` crate tracks menus too, but it does so on its own zbus 5 connection, it
//! fetches them for every item whether or not anybody wants them, and it has no way to answer
//! `AboutToShow` for a submenu or to see a lazily filled one. So menus are done here with a small
//! proxy of our own, beside the item proxy, and only for the one menu that is open.
//!
//! **One menu is open at a time.** `tray.menu.open` for an item starts a session task; a second
//! open (of any item, including the same one) stops the first one. The v1 schema has no close
//! command, so a menu stays open until it is replaced or its item goes away. When an item goes
//! away its menu is published empty (`items: []`) and the session is dropped. A replaced session
//! sends `closed` to its menu, and a new one sends `opened`, as applications expect. A session
//! that is replaced while it waits for its application publishes nothing more.
//!
//! A session does this, each call with a timeout because applications differ:
//!
//! 1. Subscribes to `LayoutUpdated` and `ItemsPropertiesUpdated` before anything is read.
//! 2. `AboutToShow(0)`. Some applications fill their menu then; some answer with an error or
//!    never answer, which is waited for only so long.
//! 3. `GetLayout` for the whole tree. Publishes it, replies to the command, sends `opened`.
//! 4. `AboutToShow` for every submenu that came back empty (a lazily filled one), then
//!    `GetLayout` and a publish again if any of them asked for it. This happens once, not on
//!    every update, so an application that always asks cannot make a loop.
//! 5. Waits for a signal, lets a burst of them settle, reads the layout again and publishes if
//!    it changed. No polling.
//!
//! **What the v1 payload can say.** An entry has an id, a parent, a label, `enabled` and
//! `visible`. A separator is published with an empty label and `enabled: false`. Toggle state,
//! shortcuts and icons have no field, so they are not published; mnemonic markers are removed from
//! labels.
//!
//! A click is only sent for an entry of the open menu that is enabled, so an unknown item or entry
//! is an `ok: false` reply and never reaches the application.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_lite::StreamExt;
use splinter_ipc::schema::tray::{TrayCommandReply, TrayMenu, TrayMenuClickArgs, TrayMenuItem};
use tokio::sync::oneshot;
use tokio::task::{AbortHandle, JoinSet};
use tokio::time::{sleep, timeout};
use zbus::Connection;
use zbus::Variant;
use zbus::proxy::CacheProperties;

use super::MENU;
use super::items::State;
use super::proxy::{DBusMenuProxy, Layout, StatusNotifierItemMenuProxy};
use crate::ctx::{Command, ServiceCtx};

/// How deep a menu is read. Real menus are three or four levels; a hostile one is cut here.
pub const MAX_DEPTH: usize = 8;

/// How many entries a menu is read to, and published with.
pub const MAX_ITEMS: usize = 500;

/// Labels longer than this are cut. Counted in characters.
const MAX_LABEL: usize = 200;

/// How many lazily filled submenus are asked for their entries at the start.
const MAX_LAZY: usize = 16;

const ABOUT_TO_SHOW_TIMEOUT: Duration = Duration::from_millis(1500);
const LAYOUT_TIMEOUT: Duration = Duration::from_secs(3);
const CALL_TIMEOUT: Duration = Duration::from_secs(5);
/// How long after a signal the layout is read, so a burst of them is one read.
const SETTLE: Duration = Duration::from_millis(80);

/// The properties `GetLayout` is asked for. Leaves out icon data, which can be large.
const PROPERTIES: &[&str] = &["label", "enabled", "visible", "type", "children-display"];

// ---- Layout: pure ----

/// What the service needs from a node's properties.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Props {
    pub label: String,
    pub enabled: bool,
    pub visible: bool,
    pub separator: bool,
    /// `children-display` is `submenu`: it has children, or will have them once asked.
    pub submenu: bool,
}

impl Default for Props {
    /// What dbusmenu says a missing property means.
    fn default() -> Self {
        Self {
            label: String::new(),
            enabled: true,
            visible: true,
            separator: false,
            submenu: false,
        }
    }
}

/// One node of a layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub id: i32,
    pub props: Props,
    pub children: Vec<Node>,
}

/// Removes mnemonic markers: `_File` is `File`, `__` is a literal `_`, a lone `_` at the end goes.
pub fn mnemonic(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars();
    while let Some(c) = chars.next() {
        if c == '_' {
            match chars.next() {
                Some('_') => out.push('_'),
                Some(next) => out.push(next),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Cuts a label to [`MAX_LABEL`] characters.
fn clip(label: String) -> String {
    match label.char_indices().nth(MAX_LABEL) {
        Some((end, _)) => label[..end].to_owned(),
        None => label,
    }
}

/// The value inside any number of variant wrappers.
fn inner<'a, 'v>(mut value: &'a Variant<'v>) -> &'a Variant<'v> {
    while let Variant::Variant(next) = value {
        value = next;
    }
    value
}

fn props_from<'a>(pairs: impl Iterator<Item = (&'a str, &'a Variant<'a>)>) -> Props {
    let mut props = Props::default();
    for (key, value) in pairs {
        match (key, inner(value)) {
            ("label", Variant::Str(text)) => props.label = clip(mnemonic(text.as_str())),
            ("enabled", Variant::Bool(on)) => props.enabled = *on,
            ("visible", Variant::Bool(on)) => props.visible = *on,
            ("type", Variant::Str(kind)) => props.separator = kind.as_str() == "separator",
            ("children-display", Variant::Str(kind)) => props.submenu = kind.as_str() == "submenu",
            _ => {}
        }
    }
    props
}

/// Reads the root of a `GetLayout` reply. Anything malformed below it is left out; the work and
/// the depth are bounded.
pub fn node_from_layout(layout: &Layout) -> Node {
    let (id, props, children) = layout;
    let props = props_from(props.iter().map(|(k, v)| (k.as_str(), &**v)));
    let mut budget = MAX_ITEMS;
    let children = children
        .iter()
        .filter_map(|child| child_from_value(child, 1, &mut budget))
        .collect();
    Node {
        id: *id,
        props,
        children,
    }
}

/// Reads one child, a `(ia{sv}av)` structure. `None` when it isn't one.
fn child_from_value(value: &Variant<'_>, depth: usize, budget: &mut usize) -> Option<Node> {
    let Variant::Structure(structure) = inner(value) else {
        return None;
    };
    let [id, props, children] = structure.fields() else {
        return None;
    };
    let (Variant::I32(id), Variant::Dict(props), Variant::Array(children)) =
        (inner(id), inner(props), inner(children))
    else {
        return None;
    };
    if *budget == 0 {
        return None;
    }
    *budget -= 1;
    let props = props_from(props.iter().filter_map(|(k, v)| match inner(k) {
        Variant::Str(key) => Some((key.as_str(), v)),
        _ => None,
    }));
    let children = if depth >= MAX_DEPTH {
        Vec::new()
    } else {
        children
            .inner()
            .iter()
            .filter_map(|child| child_from_value(child, depth + 1, budget))
            .collect()
    };
    Some(Node {
        id: *id,
        props,
        children,
    })
}

/// The entries of a menu in the order they are drawn, parents before their children. The root
/// itself is not an entry: its children are the top level.
///
/// An id that was seen before is dropped with everything below it, so a menu that names an
/// ancestor as its own child ends there. Past [`MAX_ITEMS`] entries nothing more is added.
pub fn flatten(root: &Node) -> Vec<TrayMenuItem> {
    let mut out = Vec::new();
    let mut seen = HashSet::from([root.id]);
    for child in &root.children {
        push(child, None, &mut seen, &mut out);
    }
    out
}

fn push(node: &Node, parent: Option<i64>, seen: &mut HashSet<i32>, out: &mut Vec<TrayMenuItem>) {
    if out.len() >= MAX_ITEMS || !seen.insert(node.id) {
        return;
    }
    let id = i64::from(node.id);
    out.push(TrayMenuItem {
        id,
        parent_id: parent,
        label: if node.props.separator {
            String::new()
        } else {
            node.props.label.clone()
        },
        // A separator can't be clicked, and an empty label that can't be clicked is how a shell
        // tells it from an entry without a label.
        enabled: node.props.enabled && !node.props.separator,
        visible: node.props.visible,
    });
    for child in &node.children {
        push(child, Some(id), seen, out);
    }
}

/// Submenus that came back without entries, at most [`MAX_LAZY`]: the ones an application fills
/// when it is asked `AboutToShow`.
pub fn lazy_submenus(root: &Node) -> Vec<i32> {
    fn walk(node: &Node, out: &mut Vec<i32>) {
        for child in &node.children {
            if out.len() >= MAX_LAZY {
                return;
            }
            if child.props.submenu && child.children.is_empty() && child.props.visible {
                out.push(child.id);
            }
            walk(child, out);
        }
    }
    let mut out = Vec::new();
    walk(root, &mut out);
    out
}

/// Whether a click on `entry_id` may be sent, judged by the entries last published.
pub fn check_click(items: &[TrayMenuItem], entry_id: i64) -> Result<(), &'static str> {
    match items.iter().find(|item| item.id == entry_id) {
        None => Err("unknown menu entry"),
        Some(item) if !item.enabled => Err("menu entry is disabled"),
        Some(_) => Ok(()),
    }
}

// ---- Service side ----

/// Item objects whose `Menu` is one of these have no menu.
fn no_menu(path: &str) -> bool {
    path.is_empty() || path == "/" || path == "/NoMenu"
}

fn done(ok: bool, error: Option<&str>) -> TrayCommandReply {
    TrayCommandReply {
        ok,
        error: error.map(str::to_owned),
    }
}

fn failed(message: &str) -> TrayCommandReply {
    done(false, Some(message))
}

/// The open menu as the session keeps it and the click check reads it.
#[derive(Default)]
struct Shared {
    /// The entries last published.
    items: Vec<TrayMenuItem>,
    /// The dbusmenu object, once the item has said where it is.
    menu_path: Option<String>,
}

/// What the last publish said, so that only a change is published.
struct MenuOut {
    ctx: ServiceCtx,
    last: RefCell<Option<TrayMenu>>,
    /// The session that owns the channel: the last one opened.
    current: Cell<u64>,
}

impl MenuOut {
    fn publish(&self, menu: TrayMenu) {
        let mut last = self.last.borrow_mut();
        if last.as_ref() != Some(&menu) {
            self.ctx.publish(MENU, &menu);
            *last = Some(menu);
        }
    }

    /// Publishes for a session, unless a newer one took over while it waited for its application.
    fn publish_from(&self, session: u64, menu: TrayMenu) {
        if self.current.get() == session {
            self.publish(menu);
        }
    }
}

struct Open {
    /// The tray item the menu belongs to.
    id: String,
    bus_name: String,
    shared: Rc<RefCell<Shared>>,
    /// Asks the session to end, with `closed` for the menu.
    stop: oneshot::Sender<()>,
    /// Ends it at once, for an item that is gone.
    abort: AbortHandle,
}

/// The menu service's state: which menu is open.
pub struct Menus {
    out: Rc<MenuOut>,
    open: Option<Open>,
}

/// The item a command named: its bus name and object path.
pub type Target = Option<(String, String)>;

impl Menus {
    pub fn new(ctx: &ServiceCtx) -> Self {
        Self {
            out: Rc::new(MenuOut {
                ctx: ctx.clone(),
                last: RefCell::new(None),
                current: Cell::new(0),
            }),
            open: None,
        }
    }

    /// `tray.menu.open`: replaces the open menu, if any, and opens the one of `id`.
    pub fn open(
        &mut self,
        calls: &mut JoinSet<()>,
        conn: &Connection,
        command: Command,
        id: String,
        target: Target,
    ) {
        // An open for an item that doesn't exist leaves the open menu alone.
        let Some((bus_name, item_path)) = target else {
            return self.out.ctx.reply(command, &failed("unknown tray item"));
        };
        if let Some(old) = self.open.take() {
            // The session sends `closed` and ends. If it has ended already, there is nobody to ask.
            let _ = old.stop.send(());
        }
        let shared = Rc::new(RefCell::new(Shared::default()));
        let (stop, stopped) = oneshot::channel();
        let number = self.out.current.get() + 1;
        self.out.current.set(number);
        let abort = calls.spawn_local(session(Session {
            number,
            conn: conn.clone(),
            out: self.out.clone(),
            shared: shared.clone(),
            id: id.clone(),
            bus_name: bus_name.clone(),
            item_path,
            command: Some(command),
            stopped,
        }));
        self.open = Some(Open {
            id,
            bus_name,
            shared,
            stop,
            abort,
        });
    }

    /// `tray.menu.click`: sends `clicked` for an enabled entry of the open menu.
    pub fn click(
        &self,
        calls: &mut JoinSet<()>,
        conn: &Connection,
        command: Command,
        args: &TrayMenuClickArgs,
        target: &Target,
    ) {
        let ctx = &self.out.ctx;
        if target.is_none() {
            return ctx.reply(command, &failed("unknown tray item"));
        }
        let open = match &self.open {
            Some(open) if open.id == args.id => open,
            _ => return ctx.reply(command, &failed("the menu of this item is not open")),
        };
        let (checked, path) = {
            let shared = open.shared.borrow();
            (
                check_click(&shared.items, args.item_id),
                shared.menu_path.clone(),
            )
        };
        let Ok(entry) = i32::try_from(args.item_id) else {
            return ctx.reply(command, &failed("unknown menu entry"));
        };
        if let Err(message) = checked {
            return ctx.reply(command, &failed(message));
        }
        let Some(path) = path else {
            return ctx.reply(command, &failed("tray item has no menu"));
        };
        let (ctx, conn, bus_name) = (ctx.clone(), conn.clone(), open.bus_name.clone());
        calls.spawn_local(async move {
            let sent = async {
                let menu = menu_proxy(&conn, bus_name, path).await?;
                menu.event(entry, "clicked", &Variant::from(0i32), timestamp())
                    .await
            };
            let reply = match timeout(CALL_TIMEOUT, sent).await {
                Ok(Ok(())) => done(true, None),
                Ok(Err(err)) => failed(&format!("menu event failed: {err}")),
                Err(_) => failed("menu event timed out"),
            };
            ctx.reply(command, &reply);
        });
    }

    /// Call after the items changed: an open menu whose item is gone is published empty and
    /// dropped.
    pub fn items_changed(&mut self, state: &State) {
        let gone = self
            .open
            .as_ref()
            .is_some_and(|open| state.target(&open.id).is_none());
        if gone && let Some(open) = self.open.take() {
            open.abort.abort();
            self.out.publish(TrayMenu {
                id: open.id,
                items: Vec::new(),
            });
        }
    }
}

/// Milliseconds on the wall clock, wrapping, as the event timestamp.
fn timestamp() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u32)
        .unwrap_or(0)
}

async fn menu_proxy(
    conn: &Connection,
    bus_name: String,
    path: String,
) -> zbus::Result<DBusMenuProxy<'static>> {
    DBusMenuProxy::builder(conn)
        .destination(bus_name)
        .path(path)
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

struct Session {
    /// Which session this is, see [`MenuOut::current`].
    number: u64,
    conn: Connection,
    out: Rc<MenuOut>,
    shared: Rc<RefCell<Shared>>,
    id: String,
    bus_name: String,
    item_path: String,
    command: Option<Command>,
    stopped: oneshot::Receiver<()>,
}

impl Session {
    /// Answers the command that opened the menu, once.
    fn answer(&mut self, reply: &TrayCommandReply) {
        if let Some(command) = self.command.take() {
            self.out.ctx.reply(command, reply);
        }
    }
}

async fn session(mut s: Session) {
    let empty = TrayMenu {
        id: s.id.clone(),
        items: Vec::new(),
    };
    let menu = match start(&s).await {
        Ok(menu) => menu,
        Err(message) => {
            s.out.publish_from(s.number, empty);
            return s.answer(&failed(&message));
        }
    };
    // Before any read, so a change in between is queued.
    let (layouts, properties) = match (
        menu.receive_layout_updated().await,
        menu.receive_items_properties_updated().await,
    ) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(err), _) | (_, Err(err)) => {
            s.out.publish_from(s.number, empty);
            return s.answer(&failed(&format!("following the menu: {err}")));
        }
    };
    let mut changes = layouts.map(|_| ()).or(properties.map(|_| ()));

    // Some applications build the menu now. An error or a timeout is not a reason to stop.
    ask(&menu, 0).await;
    let Some(root) = layout(&menu).await else {
        s.out.publish_from(s.number, empty);
        return s.answer(&failed("the menu did not send its layout"));
    };
    // The menu shows now; submenus that are filled on request follow, as they can be slow.
    publish(&s, &root);
    s.answer(&done(true, None));
    event(&menu, "opened").await;
    let mut refresh = false;
    for id in lazy_submenus(&root) {
        refresh |= ask(&menu, id).await;
    }
    if refresh && let Some(newer) = layout(&menu).await {
        publish(&s, &newer);
    }

    loop {
        tokio::select! {
            _ = &mut s.stopped => break,
            next = changes.next() => {
                if next.is_none() {
                    // The bus connection is gone; the service restarts and the menu is closed.
                    return;
                }
            }
        }
        // Let a burst settle, then drop what queued meanwhile: the read below is newer than all.
        tokio::select! {
            _ = &mut s.stopped => break,
            () = sleep(SETTLE) => {}
        }
        while futures_lite::future::poll_once(changes.next())
            .await
            .flatten()
            .is_some()
        {}
        if let Some(newer) = layout(&menu).await {
            publish(&s, &newer);
        }
    }
    event(&menu, "closed").await;
}

/// Publishes the flattened layout and remembers it for clicks.
fn publish(s: &Session, root: &Node) {
    let items = flatten(root);
    s.shared.borrow_mut().items.clone_from(&items);
    s.out.publish_from(
        s.number,
        TrayMenu {
            id: s.id.clone(),
            items,
        },
    );
}

/// The proxy to the item's menu, or what to tell the caller.
async fn start(s: &Session) -> Result<DBusMenuProxy<'static>, String> {
    let read = async {
        let item = StatusNotifierItemMenuProxy::builder(&s.conn)
            .destination(s.bus_name.clone())
            .path(s.item_path.clone())
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        item.menu().await
    };
    let path = match timeout(CALL_TIMEOUT, read).await {
        Ok(Ok(path)) => path.to_string(),
        Ok(Err(err)) => return Err(format!("reading the item's menu: {err}")),
        Err(_) => return Err("reading the item's menu timed out".to_owned()),
    };
    if no_menu(&path) {
        return Err("tray item has no menu".to_owned());
    }
    s.shared.borrow_mut().menu_path = Some(path.clone());
    menu_proxy(&s.conn, s.bus_name.clone(), path)
        .await
        .map_err(|err| format!("opening the menu: {err}"))
}

/// `AboutToShow`. Whether the application wants the layout read again; false on error or timeout.
async fn ask(menu: &DBusMenuProxy<'_>, id: i32) -> bool {
    match timeout(ABOUT_TO_SHOW_TIMEOUT, menu.about_to_show(id)).await {
        Ok(Ok(update)) => update,
        Ok(Err(err)) => {
            tracing::debug!("AboutToShow({id}): {err}");
            false
        }
        Err(_) => {
            tracing::debug!("AboutToShow({id}) timed out");
            false
        }
    }
}

async fn layout(menu: &DBusMenuProxy<'_>) -> Option<Node> {
    match timeout(LAYOUT_TIMEOUT, menu.get_layout(0, -1, PROPERTIES)).await {
        Ok(Ok((_revision, root))) => Some(node_from_layout(&root)),
        Ok(Err(err)) => {
            tracing::debug!("GetLayout: {err}");
            None
        }
        Err(_) => {
            tracing::debug!("GetLayout timed out");
            None
        }
    }
}

/// Sends `opened` or `closed` for the root. Best effort.
async fn event(menu: &DBusMenuProxy<'_>, name: &str) {
    let data = Variant::from(0i32);
    let sent = menu.event(0, name, &data, timestamp());
    match timeout(ABOUT_TO_SHOW_TIMEOUT, sent).await {
        Ok(Ok(())) => {}
        Ok(Err(err)) => tracing::debug!("menu event '{name}': {err}"),
        Err(_) => tracing::debug!("menu event '{name}' timed out"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(label: &str) -> Props {
        Props {
            label: label.to_owned(),
            ..Props::default()
        }
    }

    fn node(id: i32, label: &str, children: Vec<Node>) -> Node {
        Node {
            id,
            props: props(label),
            children,
        }
    }

    fn ids(items: &[TrayMenuItem]) -> Vec<(i64, Option<i64>)> {
        items.iter().map(|i| (i.id, i.parent_id)).collect()
    }

    #[test]
    fn flattening_keeps_nesting_as_parent_ids_in_drawing_order() {
        let root = node(
            0,
            "",
            vec![
                node(
                    1,
                    "File",
                    vec![
                        node(2, "Open", vec![]),
                        node(3, "Recent", vec![node(4, "a.txt", vec![])]),
                    ],
                ),
                node(5, "Quit", vec![]),
            ],
        );
        let items = flatten(&root);
        assert_eq!(
            ids(&items),
            [
                (1, None),
                (2, Some(1)),
                (3, Some(1)),
                (4, Some(3)),
                (5, None)
            ]
        );
        assert_eq!(items[3].label, "a.txt");
    }

    #[test]
    fn an_empty_menu_is_no_entries() {
        assert!(flatten(&node(0, "", vec![])).is_empty());
    }

    #[test]
    fn separators_are_disabled_entries_without_a_label() {
        let mut sep = node(2, "ignored", vec![]);
        sep.props.separator = true;
        let items = flatten(&node(0, "", vec![node(1, "A", vec![]), sep]));
        assert_eq!(items[1].label, "");
        assert!(!items[1].enabled);
        assert!(items[1].visible);
        assert!(items[0].enabled);
    }

    #[test]
    fn invisible_and_disabled_entries_are_kept_with_their_flags() {
        let mut hidden = node(1, "Hidden", vec![node(3, "Child", vec![])]);
        hidden.props.visible = false;
        let mut off = node(2, "Off", vec![]);
        off.props.enabled = false;
        let items = flatten(&node(0, "", vec![hidden, off]));
        assert!(!items[0].visible && items[0].enabled);
        assert!(items[2].visible && !items[2].enabled);
        // A child of a hidden entry is still listed, under its parent.
        assert_eq!(items[1].parent_id, Some(1));
    }

    #[test]
    fn mnemonics_are_removed() {
        assert_eq!(mnemonic("_File"), "File");
        assert_eq!(mnemonic("Save _As"), "Save As");
        assert_eq!(mnemonic("a__b"), "a_b");
        assert_eq!(mnemonic("trailing_"), "trailing");
        assert_eq!(mnemonic("__"), "_");
        assert_eq!(mnemonic("___x"), "_x");
        assert_eq!(mnemonic("plain"), "plain");
        assert_eq!(mnemonic("_é_ü"), "éü");
    }

    #[test]
    fn labels_are_cut() {
        let long = "x".repeat(MAX_LABEL * 3);
        assert_eq!(clip(long).chars().count(), MAX_LABEL);
        assert_eq!(clip("é".repeat(MAX_LABEL + 5)).chars().count(), MAX_LABEL);
        assert_eq!(clip("short".to_owned()), "short");
    }

    #[test]
    fn a_repeated_id_ends_its_branch() {
        // 2 names its own ancestor 1 as a child, and 4 repeats 3.
        let root = node(
            0,
            "",
            vec![
                node(
                    1,
                    "a",
                    vec![node(
                        2,
                        "b",
                        vec![node(1, "loop", vec![node(9, "never", vec![])])],
                    )],
                ),
                node(3, "c", vec![]),
                node(3, "again", vec![node(4, "never", vec![])]),
                node(0, "root again", vec![]),
            ],
        );
        assert_eq!(ids(&flatten(&root)), [(1, None), (2, Some(1)), (3, None)]);
    }

    #[test]
    fn a_huge_menu_is_cut_at_the_item_cap() {
        let wide = node(0, "", (1..=2000).map(|i| node(i, "x", vec![])).collect());
        assert_eq!(flatten(&wide).len(), MAX_ITEMS);
        let mut deep = node(2000, "end", vec![]);
        for id in (1..1500).rev() {
            deep = node(id, "x", vec![deep]);
        }
        assert_eq!(flatten(&node(0, "", vec![deep])).len(), MAX_ITEMS);
    }

    #[test]
    fn lazy_submenus_are_empty_visible_submenus_and_capped() {
        let mut lazy = node(1, "Lazy", vec![]);
        lazy.props.submenu = true;
        let mut filled = node(2, "Filled", vec![node(3, "x", vec![])]);
        filled.props.submenu = true;
        let mut hidden = node(4, "Hidden", vec![]);
        hidden.props.submenu = true;
        hidden.props.visible = false;
        let mut nested = node(5, "Inner", vec![]);
        nested.props.submenu = true;
        let mut outer = node(6, "Outer", vec![nested]);
        outer.props.submenu = true;
        let plain = node(7, "Plain", vec![]);
        let root = node(0, "", vec![lazy, filled, hidden, outer, plain]);
        assert_eq!(lazy_submenus(&root), [1, 5]);

        let many = node(
            0,
            "",
            (1..100)
                .map(|i| {
                    let mut n = node(i, "s", vec![]);
                    n.props.submenu = true;
                    n
                })
                .collect(),
        );
        assert_eq!(lazy_submenus(&many).len(), MAX_LAZY);
    }

    #[test]
    fn clicks_are_checked_against_the_published_entries() {
        let mut off = node(2, "Off", vec![]);
        off.props.enabled = false;
        let items = flatten(&node(0, "", vec![node(1, "On", vec![]), off]));
        assert_eq!(check_click(&items, 1), Ok(()));
        assert_eq!(check_click(&items, 2), Err("menu entry is disabled"));
        assert_eq!(check_click(&items, 3), Err("unknown menu entry"));
        assert_eq!(check_click(&items, 0), Err("unknown menu entry"));
    }

    // ---- reading D-Bus values ----

    use std::collections::HashMap;
    use zbus::OwnedVariant;
    use zbus::{Dict, Signature, Structure};

    fn dict(pairs: Vec<(&str, Variant<'static>)>) -> Variant<'static> {
        let mut dict = Dict::new(&Signature::Str, &Signature::Variant);
        for (key, value) in pairs {
            dict.append(
                Variant::from(key.to_owned()),
                Variant::Variant(Box::new(value)),
            )
            .unwrap();
        }
        Variant::Dict(dict)
    }

    fn array(children: Vec<Variant<'static>>) -> Variant<'static> {
        let mut array = zbus::Array::new(&Signature::Variant);
        for child in children {
            array.append(Variant::Variant(Box::new(child))).unwrap();
        }
        Variant::Array(array)
    }

    fn wire(
        id: i32,
        props: Vec<(&str, Variant<'static>)>,
        children: Vec<Variant<'static>>,
    ) -> Variant<'static> {
        Variant::Structure(
            Structure::builder()
                .append_field(Variant::I32(id))
                .append_field(dict(props))
                .append_field(array(children))
                .build()
                .unwrap(),
        )
    }

    fn root_of(children: Vec<Variant<'static>>) -> Layout {
        (
            0,
            HashMap::new(),
            children
                .into_iter()
                .map(|v| OwnedVariant::try_from(Variant::Variant(Box::new(v))).unwrap())
                .collect(),
        )
    }

    #[test]
    fn a_layout_is_read_with_properties_and_defaults() {
        let layout = root_of(vec![
            wire(
                1,
                vec![
                    ("label", Variant::from("_File".to_owned())),
                    ("children-display", Variant::from("submenu".to_owned())),
                ],
                vec![wire(
                    2,
                    vec![("type", Variant::from("separator".to_owned()))],
                    vec![],
                )],
            ),
            wire(
                3,
                vec![
                    ("enabled", Variant::Bool(false)),
                    ("visible", Variant::Bool(false)),
                ],
                vec![],
            ),
        ]);
        let root = node_from_layout(&layout);
        assert_eq!(root.children.len(), 2);
        let file = &root.children[0];
        assert_eq!(
            (file.id, file.props.label.as_str(), file.props.submenu),
            (1, "File", true)
        );
        assert!(file.children[0].props.separator);
        let off = &root.children[1];
        assert!(!off.props.enabled && !off.props.visible);
        assert!(root.children[0].props.enabled, "missing means enabled");
    }

    #[test]
    fn malformed_values_are_left_out() {
        let layout = root_of(vec![
            Variant::I32(7),
            Variant::Structure(
                Structure::builder()
                    .append_field(Variant::I32(1))
                    .build()
                    .unwrap(),
            ),
            wire(
                4,
                vec![
                    ("label", Variant::U32(5)),
                    ("enabled", Variant::from("yes".to_owned())),
                ],
                vec![Variant::Bool(true)],
            ),
        ]);
        let root = node_from_layout(&layout);
        assert_eq!(root.children.len(), 1);
        assert_eq!(root.children[0].props, Props::default());
        assert!(root.children[0].children.is_empty());
    }

    #[test]
    fn reading_stops_at_the_depth_and_the_item_cap() {
        let mut deep = wire(1000, vec![], vec![]);
        for id in (1..40).rev() {
            deep = wire(id, vec![], vec![deep]);
        }
        let root = node_from_layout(&root_of(vec![deep]));
        let mut depth = 0;
        let mut at = &root;
        while let Some(next) = at.children.first() {
            depth += 1;
            at = next;
        }
        assert_eq!(depth, MAX_DEPTH);

        let wide = root_of(
            (1..=(MAX_ITEMS as i32 + 100))
                .map(|i| wire(i, vec![], vec![]))
                .collect(),
        );
        assert_eq!(node_from_layout(&wide).children.len(), MAX_ITEMS);
    }
}
