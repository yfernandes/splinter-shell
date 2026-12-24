//! What the tray knows about its items, and how it becomes the `tray.items` snapshot.
//!
//! Pure: no D-Bus, no tasks. [`super::client`] feeds in [`RawItem`]s, [`State::sync`] says which
//! slow lookups are needed ([`Job`]), and their results come back through
//! [`State::path_found`] and [`State::icon_done`].
//!
//! An item is published once its object path and its first icon are settled, so a shell never
//! draws an item twice, first blank. After that a new icon is a change in place: the old one stays
//! until the new one is ready.
//!
//! The icon is derived from the item every time it changes ([`icon_source`]), and a result is
//! used only if it is still for the source the item wants. That is what drops an icon that took
//! too long and was replaced meanwhile.

use std::collections::HashMap;
use std::path::Path;

use splinter_ipc::schema::tray::{TrayIcon, TrayItem, TrayItemList};

use crate::icons::pixmap::write_best_argb32;
use crate::icons::{DEFAULT_SIZE, IconResolver};

/// Where an item lives when the watcher only gave us its bus name.
pub const DEFAULT_PATH: &str = "/StatusNotifierItem";

/// One ARGB32 image of an item, big-endian, as the item sent it.
#[derive(Clone, PartialEq, Eq)]
pub struct Pixmap {
    pub width: i32,
    pub height: i32,
    pub data: Vec<u8>,
}

impl std::fmt::Debug for Pixmap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Pixmap({}x{}, {} bytes)",
            self.width,
            self.height,
            self.data.len()
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Unknown,
    Passive,
    Active,
    NeedsAttention,
}

impl Status {
    fn as_str(self) -> Option<&'static str> {
        match self {
            Self::Unknown => None,
            Self::Passive => Some("Passive"),
            Self::Active => Some("Active"),
            Self::NeedsAttention => Some("NeedsAttention"),
        }
    }
}

/// An item as the client library reports it, with the types of that library taken out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawItem {
    /// The bus name the item registered, which is what the client keys it by.
    pub bus_name: String,
    /// The item's own `Id` property: an application name, not unique.
    pub id: String,
    pub title: Option<String>,
    pub status: Status,
    pub icon_theme_path: Option<String>,
    pub icon_name: Option<String>,
    pub icon_pixmaps: Vec<Pixmap>,
    pub attention_icon_name: Option<String>,
    pub attention_icon_pixmaps: Vec<Pixmap>,
    pub tooltip_title: Option<String>,
    pub tooltip_text: Option<String>,
}

/// One way to get an icon: tried in order until one gives a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Candidate {
    Name(String),
    Pixmaps(Vec<Pixmap>),
}

/// Everything an icon lookup depends on. Two equal sources give the same icon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconSource {
    pub theme_path: Option<String>,
    pub candidates: Vec<Candidate>,
}

/// The icon an item wants now: its attention icon first while it needs attention, then the normal
/// one. A name comes before pixmaps, as the specification asks, but a name nothing resolves falls
/// through to them.
pub fn icon_source(raw: &RawItem) -> IconSource {
    let mut candidates = Vec::new();
    let mut add = |name: &Option<String>, pixmaps: &[Pixmap]| {
        if let Some(name) = name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
            candidates.push(Candidate::Name(name.to_owned()));
        }
        if !pixmaps.is_empty() {
            candidates.push(Candidate::Pixmaps(pixmaps.to_vec()));
        }
    };
    if raw.status == Status::NeedsAttention {
        add(&raw.attention_icon_name, &raw.attention_icon_pixmaps);
    }
    add(&raw.icon_name, &raw.icon_pixmaps);
    IconSource {
        theme_path: raw
            .icon_theme_path
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(str::to_owned),
        candidates,
    }
}

/// Turns a source into a file. Blocking: theme lookups, PNG encoding and file system calls.
///
/// `cache_dir` is where pixmaps are written. Without it only names can be resolved.
pub fn resolve_blocking(
    source: &IconSource,
    resolver: &IconResolver,
    cache_dir: Option<&Path>,
) -> Option<TrayIcon> {
    let extra = source.theme_path.as_deref().map(Path::new);
    source
        .candidates
        .iter()
        .find_map(|candidate| match candidate {
            Candidate::Name(name) => resolver
                .resolve(name, DEFAULT_SIZE, extra)
                .map(|path| icon("named_icon", &path)),
            Candidate::Pixmaps(pixmaps) => {
                let dir = cache_dir?;
                let entries: Vec<(i32, i32, &[u8])> = pixmaps
                    .iter()
                    .map(|p| (p.width, p.height, p.data.as_slice()))
                    .collect();
                match write_best_argb32(dir, &entries, u32::from(DEFAULT_SIZE)) {
                    Ok(path) => Some(icon("pixmap", &path)),
                    Err(err) => {
                        tracing::debug!("tray pixmap: {err:?}");
                        None
                    }
                }
            }
        })
}

fn icon(kind: &str, path: &Path) -> TrayIcon {
    TrayIcon {
        kind: kind.to_owned(),
        value: path.to_string_lossy().into_owned(),
        width: None,
        height: None,
    }
}

/// The stable identifier of an item: the string the watcher uses for it.
pub fn item_id(bus_name: &str, object_path: &str) -> String {
    format!("{bus_name}{object_path}")
}

/// The object path under which `bus_name` is in the watcher's list of registered items.
///
/// Entries are `<bus name><object path>`, or just the bus name for the default path.
pub fn find_path(registered: &[String], bus_name: &str) -> Option<String> {
    registered.iter().find_map(|entry| {
        let rest = entry.strip_prefix(bus_name)?;
        if rest.is_empty() {
            Some(DEFAULT_PATH.to_owned())
        } else {
            rest.starts_with('/').then(|| rest.to_owned())
        }
    })
}

fn non_empty(text: &Option<String>) -> Option<&str> {
    text.as_deref().map(str::trim).filter(|t| !t.is_empty())
}

/// Title and description on separate lines, or `None` when both are empty.
fn tooltip(raw: &RawItem) -> Option<String> {
    match (non_empty(&raw.tooltip_title), non_empty(&raw.tooltip_text)) {
        (Some(title), Some(text)) => Some(format!("{title}\n{text}")),
        (Some(one), None) | (None, Some(one)) => Some(one.to_owned()),
        (None, None) => None,
    }
}

fn payload(raw: &RawItem, path: &str, icon: Option<&TrayIcon>) -> TrayItem {
    TrayItem {
        id: item_id(&raw.bus_name, path),
        bus_name: raw.bus_name.clone(),
        object_path: path.to_owned(),
        // Many items have no title; their `Id` is the next best name.
        title: non_empty(&raw.title)
            .or(Some(raw.id.trim()).filter(|id| !id.is_empty()))
            .map(str::to_owned),
        status: raw.status.as_str().map(str::to_owned),
        icon: icon.cloned(),
        tooltip: tooltip(raw),
    }
}

/// A slow lookup [`State`] needs done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    /// Find the item's object path. `epoch` tells a result from an earlier registration.
    Path { bus_name: String, epoch: u64 },
    Icon {
        bus_name: String,
        source: IconSource,
    },
}

#[derive(Debug)]
struct Entry {
    raw: RawItem,
    epoch: u64,
    path: Option<String>,
    wanted: IconSource,
    /// The source `shown` is the result for; `None` until the first lookup is over.
    settled: Option<IconSource>,
    shown: Option<TrayIcon>,
    /// The source a lookup is running for.
    running: Option<IconSource>,
}

/// The tray's items, and what is still being looked up for them.
#[derive(Debug, Default)]
pub struct State {
    entries: HashMap<String, Entry>,
    epochs: u64,
}

impl State {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes the client's full list of items and returns the lookups that are now needed.
    pub fn sync(&mut self, items: Vec<RawItem>) -> Vec<Job> {
        let mut jobs = Vec::new();
        self.entries
            .retain(|bus, _| items.iter().any(|item| &item.bus_name == bus));
        for raw in items {
            let wanted = icon_source(&raw);
            let bus_name = raw.bus_name.clone();
            let entry = match self.entries.get_mut(&bus_name) {
                Some(entry) => {
                    entry.raw = raw;
                    entry
                }
                None => {
                    self.epochs += 1;
                    jobs.push(Job::Path {
                        bus_name: bus_name.clone(),
                        epoch: self.epochs,
                    });
                    self.entries.entry(bus_name.clone()).or_insert(Entry {
                        raw,
                        epoch: self.epochs,
                        path: None,
                        wanted: wanted.clone(),
                        settled: None,
                        shown: None,
                        running: None,
                    })
                }
            };
            entry.wanted = wanted;
            if entry.settled.as_ref() == Some(&entry.wanted)
                || entry.running.as_ref() == Some(&entry.wanted)
            {
                continue;
            }
            if entry.wanted.candidates.is_empty() {
                // Nothing to look up.
                entry.settled = Some(entry.wanted.clone());
                entry.shown = None;
            } else {
                entry.running = Some(entry.wanted.clone());
                jobs.push(Job::Icon {
                    bus_name,
                    source: entry.wanted.clone(),
                });
            }
        }
        jobs
    }

    /// The object path of an item. Ignored when it is for an item that has gone, or come back.
    pub fn path_found(&mut self, bus_name: &str, epoch: u64, path: String) {
        if let Some(entry) = self.entries.get_mut(bus_name)
            && entry.epoch == epoch
        {
            entry.path = Some(path);
        }
    }

    /// The result of an icon lookup. Dropped unless the item still wants that source.
    pub fn icon_done(&mut self, bus_name: &str, source: &IconSource, icon: Option<TrayIcon>) {
        let Some(entry) = self.entries.get_mut(bus_name) else {
            return;
        };
        if entry.running.as_ref() == Some(source) {
            entry.running = None;
        }
        if &entry.wanted == source {
            entry.settled = Some(source.clone());
            entry.shown = icon;
        }
    }

    /// The snapshot: the items that are ready, in the order they registered.
    pub fn list(&self) -> TrayItemList {
        let mut ready: Vec<&Entry> = self
            .entries
            .values()
            .filter(|e| e.path.is_some() && e.settled.is_some())
            .collect();
        // Unique names are `:1.<n>` and grow as connections open, so shorter is older.
        ready.sort_by(|a, b| {
            (a.raw.bus_name.len(), &a.raw.bus_name).cmp(&(b.raw.bus_name.len(), &b.raw.bus_name))
        });
        TrayItemList {
            items: ready
                .into_iter()
                .filter_map(|e| Some(payload(&e.raw, e.path.as_deref()?, e.shown.as_ref())))
                .collect(),
        }
    }

    /// The bus name and object path of a published item.
    pub fn target(&self, id: &str) -> Option<(String, String)> {
        self.entries.values().find_map(|e| {
            let path = e.path.as_deref()?;
            (e.settled.is_some() && item_id(&e.raw.bus_name, path) == id)
                .then(|| (e.raw.bus_name.clone(), path.to_owned()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons::testutil::TempDir;

    fn raw(bus: &str) -> RawItem {
        RawItem {
            bus_name: bus.to_owned(),
            id: "app".to_owned(),
            title: None,
            status: Status::Active,
            icon_theme_path: None,
            icon_name: Some("app-icon".to_owned()),
            icon_pixmaps: Vec::new(),
            attention_icon_name: None,
            attention_icon_pixmaps: Vec::new(),
            tooltip_title: None,
            tooltip_text: None,
        }
    }

    fn file_icon(path: &str) -> Option<TrayIcon> {
        Some(icon("named_icon", Path::new(path)))
    }

    fn pixmap(side: i32) -> Pixmap {
        Pixmap {
            width: side,
            height: side,
            data: vec![255; (side * side * 4) as usize],
        }
    }

    /// Runs every job as if it succeeded, with the icon `/icons/<name>.png`.
    fn settle(state: &mut State, jobs: Vec<Job>) {
        for job in jobs {
            match job {
                Job::Path { bus_name, epoch } => {
                    state.path_found(&bus_name, epoch, DEFAULT_PATH.to_owned());
                }
                Job::Icon { bus_name, source } => {
                    let icon = match source.candidates.first() {
                        Some(Candidate::Name(name)) => file_icon(&format!("/icons/{name}.png")),
                        _ => None,
                    };
                    state.icon_done(&bus_name, &source, icon);
                }
            }
        }
    }

    #[test]
    fn an_item_is_published_when_its_path_and_icon_are_known() {
        let mut state = State::new();
        let jobs = state.sync(vec![raw(":1.5")]);
        assert_eq!(jobs.len(), 2);
        assert!(state.list().items.is_empty(), "nothing is known yet");

        let (path, icon) = jobs.split_at(1);
        settle(&mut state, path.to_vec());
        assert!(state.list().items.is_empty(), "still no icon");
        settle(&mut state, icon.to_vec());

        let list = state.list();
        assert_eq!(list.items.len(), 1);
        let item = &list.items[0];
        assert_eq!(item.id, ":1.5/StatusNotifierItem");
        assert_eq!(item.bus_name, ":1.5");
        assert_eq!(item.object_path, "/StatusNotifierItem");
        assert_eq!(item.status.as_deref(), Some("Active"));
        assert_eq!(item.icon, file_icon("/icons/app-icon.png"));
    }

    #[test]
    fn an_item_without_any_icon_is_published_without_one() {
        let mut state = State::new();
        let mut item = raw(":1.5");
        item.icon_name = None;
        let jobs = state.sync(vec![item]);
        assert_eq!(jobs.len(), 1, "only the path is looked up");
        settle(&mut state, jobs);
        assert_eq!(state.list().items[0].icon, None);
    }

    #[test]
    fn a_repeated_list_asks_for_nothing_new() {
        let mut state = State::new();
        let jobs = state.sync(vec![raw(":1.5")]);
        settle(&mut state, jobs);
        assert!(state.sync(vec![raw(":1.5")]).is_empty());
        let mut changed = raw(":1.5");
        changed.title = Some("Title".into());
        assert!(
            state.sync(vec![changed]).is_empty(),
            "a title is not an icon"
        );
        assert_eq!(state.list().items[0].title.as_deref(), Some("Title"));
    }

    #[test]
    fn a_lookup_in_flight_is_not_started_twice() {
        let mut state = State::new();
        assert_eq!(state.sync(vec![raw(":1.5")]).len(), 2);
        assert!(state.sync(vec![raw(":1.5")]).is_empty());
    }

    #[test]
    fn a_late_icon_keeps_the_old_one_until_it_arrives() {
        let mut state = State::new();
        let jobs = state.sync(vec![raw(":1.5")]);
        settle(&mut state, jobs);

        let mut next = raw(":1.5");
        next.icon_name = Some("other".into());
        let jobs = state.sync(vec![next]);
        assert_eq!(jobs.len(), 1);
        assert_eq!(state.list().items[0].icon, file_icon("/icons/app-icon.png"));
        settle(&mut state, jobs);
        assert_eq!(state.list().items[0].icon, file_icon("/icons/other.png"));
    }

    #[test]
    fn a_result_for_a_replaced_icon_is_dropped() {
        let mut state = State::new();
        let first = state.sync(vec![raw(":1.5")]);
        let mut next = raw(":1.5");
        next.icon_name = Some("newer".into());
        let second = state.sync(vec![next]);
        // The answer for the old name arrives last, as when it was the slow one.
        settle(&mut state, second);
        settle(&mut state, first);
        assert_eq!(state.list().items[0].icon, file_icon("/icons/newer.png"));
    }

    #[test]
    fn going_back_to_an_icon_uses_the_new_lookup() {
        let mut state = State::new();
        let a = state.sync(vec![raw(":1.5")]);
        let mut other = raw(":1.5");
        other.icon_name = Some("b".into());
        let b = state.sync(vec![other]);
        let again = state.sync(vec![raw(":1.5")]);
        assert_eq!(
            again.len(),
            1,
            "the first lookup is for a source nobody wants now"
        );
        settle(&mut state, again);
        settle(&mut state, b);
        settle(&mut state, a);
        assert_eq!(state.list().items[0].icon, file_icon("/icons/app-icon.png"));
    }

    #[test]
    fn an_item_that_goes_is_removed_and_its_results_are_ignored() {
        let mut state = State::new();
        let jobs = state.sync(vec![raw(":1.5"), raw(":1.6")]);
        settle(&mut state, jobs.clone());
        assert_eq!(state.list().items.len(), 2);
        state.sync(vec![raw(":1.6")]);
        assert_eq!(state.list().items.len(), 1);
        settle(&mut state, jobs);
        assert_eq!(state.list().items[0].bus_name, ":1.6");
    }

    #[test]
    fn a_path_for_an_earlier_registration_is_ignored() {
        let mut state = State::new();
        let old = state.sync(vec![raw(":1.5")]);
        state.sync(Vec::new());
        let new = state.sync(vec![raw(":1.5")]);
        let (Job::Path { epoch: e1, .. }, Job::Path { epoch: e2, .. }) = (&old[0], &new[0]) else {
            panic!("a path job comes first");
        };
        assert_ne!(e1, e2);
        state.path_found(":1.5", *e1, "/old".into());
        state.path_found(":1.5", *e2, "/new".into());
        settle(&mut state, new.into_iter().skip(1).collect());
        assert_eq!(state.list().items[0].object_path, "/new");
    }

    #[test]
    fn items_are_listed_in_registration_order() {
        let mut state = State::new();
        let jobs = state.sync(vec![raw(":1.100"), raw(":1.9"), raw(":1.20")]);
        settle(&mut state, jobs);
        let buses: Vec<_> = state.list().items.into_iter().map(|i| i.bus_name).collect();
        assert_eq!(buses, [":1.9", ":1.20", ":1.100"]);
    }

    #[test]
    fn target_finds_an_item_by_the_id_it_was_published_with() {
        let mut state = State::new();
        let jobs = state.sync(vec![raw(":1.5")]);
        assert_eq!(state.target(":1.5/StatusNotifierItem"), None, "not ready");
        settle(&mut state, jobs);
        state.path_found(":1.5", 1, "/other".into());
        let id = state.list().items[0].id.clone();
        assert_eq!(state.target(&id), Some((":1.5".into(), "/other".into())));
        assert_eq!(state.target("nope"), None);
    }

    #[test]
    fn attention_icons_come_first_only_while_needed() {
        let mut item = raw(":1.5");
        item.attention_icon_name = Some("alert".into());
        item.attention_icon_pixmaps = vec![pixmap(2)];
        item.icon_pixmaps = vec![pixmap(4)];

        let calm = icon_source(&item);
        assert_eq!(
            calm.candidates,
            [
                Candidate::Name("app-icon".into()),
                Candidate::Pixmaps(vec![pixmap(4)])
            ]
        );

        item.status = Status::NeedsAttention;
        let loud = icon_source(&item);
        assert_eq!(
            loud.candidates,
            [
                Candidate::Name("alert".into()),
                Candidate::Pixmaps(vec![pixmap(2)]),
                Candidate::Name("app-icon".into()),
                Candidate::Pixmaps(vec![pixmap(4)]),
            ]
        );

        item.attention_icon_name = Some("  ".into());
        item.attention_icon_pixmaps.clear();
        assert_eq!(icon_source(&item).candidates, calm.candidates, "falls back");
    }

    #[test]
    fn theme_path_and_empty_names_are_cleaned() {
        let mut item = raw(":1.5");
        item.icon_name = Some(String::new());
        item.icon_theme_path = Some(" ".into());
        let source = icon_source(&item);
        assert!(source.candidates.is_empty());
        assert_eq!(source.theme_path, None);
        item.icon_theme_path = Some("/opt/app/icons".into());
        assert_eq!(
            icon_source(&item).theme_path.as_deref(),
            Some("/opt/app/icons")
        );
    }

    #[test]
    fn title_falls_back_to_the_id_and_the_tooltip_joins_its_lines() {
        let mut item = raw(":1.5");
        item.id = "nm-applet".into();
        assert_eq!(
            payload(&item, "/p", None).title.as_deref(),
            Some("nm-applet")
        );
        item.title = Some("Network".into());
        item.tooltip_title = Some("Wi-Fi".into());
        item.tooltip_text = Some("Connected".into());
        let p = payload(&item, "/p", None);
        assert_eq!(p.title.as_deref(), Some("Network"));
        assert_eq!(p.tooltip.as_deref(), Some("Wi-Fi\nConnected"));
        item.tooltip_text = None;
        assert_eq!(payload(&item, "/p", None).tooltip.as_deref(), Some("Wi-Fi"));
        item.tooltip_title = Some(" ".into());
        assert_eq!(payload(&item, "/p", None).tooltip, None);
        item.id = String::new();
        item.title = None;
        assert_eq!(payload(&item, "/p", None).title, None);
    }

    #[test]
    fn unknown_status_is_not_published() {
        let mut item = raw(":1.5");
        item.status = Status::Unknown;
        assert_eq!(payload(&item, "/p", None).status, None);
        item.status = Status::NeedsAttention;
        assert_eq!(
            payload(&item, "/p", None).status.as_deref(),
            Some("NeedsAttention")
        );
    }

    #[test]
    fn the_path_comes_from_the_watcher_list() {
        let list = [
            ":1.4/StatusNotifierItem".to_owned(),
            ":1.42/org/ayatana/NotificationItem/dropbox".to_owned(),
            ":1.7".to_owned(),
        ];
        assert_eq!(
            find_path(&list, ":1.42").as_deref(),
            Some("/org/ayatana/NotificationItem/dropbox")
        );
        assert_eq!(
            find_path(&list, ":1.4").as_deref(),
            Some("/StatusNotifierItem")
        );
        assert_eq!(find_path(&list, ":1.7").as_deref(), Some(DEFAULT_PATH));
        // `:1.4` must not match `:1.42`'s entry, nor the reverse.
        assert_eq!(find_path(&list, ":1.5"), None);
        assert_eq!(find_path(&[":1.42/x".to_owned()], ":1.4"), None);
    }

    #[test]
    fn names_resolve_in_the_theme_path_and_pixmaps_become_png_files() {
        let icons = TempDir::new("tray-icons");
        let png = icons.touch("app-icon.png");
        let cache = TempDir::new("tray-cache");
        let resolver = IconResolver::new(None);

        let mut item = raw(":1.5");
        item.icon_theme_path = Some(icons.path().to_string_lossy().into_owned());
        let found = resolve_blocking(&icon_source(&item), &resolver, Some(cache.path()));
        assert_eq!(found, Some(icon("named_icon", &png)));

        // A name nobody has falls through to the pixmap.
        item.icon_name = Some("splinter-test-no-such-icon".into());
        item.icon_theme_path = None;
        item.icon_pixmaps = vec![pixmap(8), pixmap(64)];
        let found = resolve_blocking(&icon_source(&item), &resolver, Some(cache.path()))
            .expect("the pixmap is written");
        assert_eq!(found.kind, "pixmap");
        assert!(found.value.starts_with(&*cache.path().to_string_lossy()));
        assert!(Path::new(&found.value).is_file());

        // Without a cache directory a pixmap can't be written.
        assert_eq!(resolve_blocking(&icon_source(&item), &resolver, None), None);
        // Nor does broken pixel data give a file or a panic.
        item.icon_pixmaps = vec![Pixmap {
            width: 4,
            height: 4,
            data: vec![0; 3],
        }];
        assert_eq!(
            resolve_blocking(&icon_source(&item), &resolver, Some(cache.path())),
            None
        );
    }
}
