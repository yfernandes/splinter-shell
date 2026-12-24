//! Icon names to files, and raw pixmaps to PNG files in the cache.
//!
//! Shared by notifications (`image-data` hints), the tray (`IconPixmap`, `IconThemePath`) and
//! apps. The UI only ever sees paths, so everything here returns a file the UI can draw.
//!
//! **Everything here blocks** (file system reads, PNG encoding). Neither caller is on the main
//! thread, but both run on the services thread: call these through `spawn_blocking`, never inline
//! in a handler. The first [`IconResolver::resolve`] is the slowest: `freedesktop-icons` scans
//! every icon directory once, on first use.
//!
//! - [`IconResolver`]: name (or absolute path) to a file, optionally searching an extra directory
//!   first (the tray's `IconThemePath`).
//! - [`pixmap`]: ARGB32 (tray) and RGB(A) (notifications) pixels to a PNG named by content hash.
//!
//! Only PNG and SVG come back from a theme lookup, because those are what the UI can load; the
//! crate would also return `.xpm`, which is dropped. An absolute path is passed through if the file
//! exists and isn't XPM, with no further checks: the UI decides whether it can open it.
//!
//! # Theme lookup
//!
//! The theme comes from the GTK settings (`gtk-icon-theme-name` in `gtk-4.0/settings.ini`, then
//! `gtk-3.0`), read as a file. `freedesktop_icons::default_theme_gtk` is not used: it runs
//! `gsettings` and returns the theme's display `Name=`, while lookups need the directory name. A
//! missing setting means `hicolor`, the spec's fallback. The theme is read once, when the resolver
//! is built.
//!
//! `freedesktop-icons` builds its theme and base directory lists once per process, on first use.
//! A theme installed later is not seen until restart. An icon added to a theme it already knows is
//! seen, because every lookup reads the file system. Its own cache is process-wide and never revalidates a hit,
//! so it is not used. The resolver keeps its own: a hit is checked with `exists()` before reuse, a miss
//! lasts [`MISS_TTL`], and the table is cleared at [`CACHE_CAP`] entries so names from arbitrary
//! apps can't grow it without bound.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub mod pixmap;

/// How long a failed theme lookup is remembered. Short enough that an app installed while the
/// shell runs gets its icon within seconds, long enough that a tray polling an unknown name
/// doesn't rescan the theme on every update.
pub const MISS_TTL: Duration = Duration::from_secs(30);

/// Most cached lookups. The table is cleared when it fills; it refills from real use.
pub const CACHE_CAP: usize = 1024;

/// Formats the UI can draw, in preference order. Position is the rank used to break ties.
const FORMATS: [&str; 2] = ["png", "svg"];

/// Most directories visited under an extra icon directory.
const WALK_BUDGET: usize = 256;

/// Deepest nesting searched under an extra icon directory (`48x48/apps/` is two).
const WALK_DEPTH: u8 = 3;

/// Icon size asked of the theme when the caller has no preference.
pub const DEFAULT_SIZE: u16 = 48;

/// Resolves icon names to files. Cheap to clone; clones share one cache.
#[derive(Clone)]
pub struct IconResolver {
    inner: Arc<Inner>,
}

struct Inner {
    theme: String,
    cache: Mutex<Cache>,
}

impl IconResolver {
    /// A resolver for `theme` (a theme directory name), or `hicolor` when `None`.
    pub fn new(theme: Option<String>) -> Self {
        let theme = theme
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "hicolor".to_owned());
        Self {
            inner: Arc::new(Inner {
                theme,
                cache: Mutex::new(Cache::default()),
            }),
        }
    }

    /// A resolver using the user's GTK icon theme. Blocking: reads settings files.
    pub fn from_system() -> Self {
        let config_home = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
        Self::new(config_home.and_then(|dir| detect_theme(&dir)))
    }

    /// The theme name lookups use.
    pub fn theme(&self) -> &str {
        &self.inner.theme
    }

    /// Resolves `name` to a PNG or SVG file, or `None`. Blocking.
    ///
    /// `name` is an icon name (`firefox`), an absolute path, or a `file://` URI. `extra_dir` is
    /// searched before the theme: the tray passes `IconThemePath` here. It may be a flat folder of
    /// `<name>.png` files or a theme-like tree (`48x48/apps/<name>.png`); the size closest to
    /// `size` wins. `size` is in logical pixels, scale is always 1.
    ///
    /// Anything that isn't a plain name or an absolute path (a relative path, `..`) is `None`, so
    /// a name from an app can't point outside the icon directories.
    pub fn resolve(&self, name: &str, size: u16, extra_dir: Option<&Path>) -> Option<PathBuf> {
        let name = name.trim();
        if let Some(uri) = name.strip_prefix("file://") {
            return absolute(Path::new(&file_uri_path(uri)?));
        }
        if name.is_empty() {
            return None;
        }
        if name.starts_with('/') {
            return absolute(Path::new(name));
        }
        if name.contains('/') || name.contains("..") || name.contains('\0') {
            return None;
        }
        let name = strip_format_ext(name);
        let size = size.max(1);

        if let Some(dir) = extra_dir.filter(|d| d.is_absolute())
            && let Some(found) = find_in_dir(dir, name, size)
        {
            return Some(found);
        }
        self.lookup_theme(name, size)
    }

    fn lookup_theme(&self, name: &str, size: u16) -> Option<PathBuf> {
        let key = (name.to_owned(), size);
        let now = Instant::now();
        match self.cache().get(&key, now) {
            Cached::Found(path) => return Some(path),
            Cached::Missing => return None,
            Cached::Unknown => {}
        }
        // Not under the lock: the first call scans every icon directory.
        let found = freedesktop_icons::lookup(name)
            .with_theme(&self.inner.theme)
            .with_size(size)
            .find()
            .filter(|p| is_drawable(p));
        self.cache().put(key, found.clone(), now);
        found
    }

    fn cache(&self) -> std::sync::MutexGuard<'_, Cache> {
        self.inner.cache.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The path of a `file://` URI, without the scheme: `/a%20b.png` becomes `/a b.png`.
///
/// Strict: the host must be empty or `localhost`, every `%` must be followed by two hex digits,
/// and the result must be an absolute path without NUL. Anything else is `None`, not a guess.
/// Senders write `%20` in `image-path`, so this is needed; a plain path is never decoded, because
/// `%` is a legal file name character there.
fn file_uri_path(rest: &str) -> Option<PathBuf> {
    let path = match rest.strip_prefix("localhost") {
        Some(path) => path,
        None => rest,
    };
    if !path.starts_with('/') {
        return None;
    }
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3)?;
            let hex = std::str::from_utf8(hex).ok()?;
            if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    if out.contains(&0) {
        return None;
    }
    String::from_utf8(out).ok().map(PathBuf::from)
}

/// An absolute path passes through when the file exists and isn't XPM.
fn absolute(path: &Path) -> Option<PathBuf> {
    let ext = path
        .extension()
        .and_then(OsStr::to_str)
        .map(str::to_ascii_lowercase);
    if matches!(ext.as_deref(), Some("xpm" | "xmp")) {
        return None;
    }
    path.is_file().then(|| path.to_path_buf())
}

/// True for a format the UI can load.
fn is_drawable(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|e| FORMATS.iter().any(|f| e.eq_ignore_ascii_case(f)))
}

/// `firefox.png` is asked for as `firefox`: themes store names without the extension.
fn strip_format_ext(name: &str) -> &str {
    for ext in FORMATS {
        if let Some(stem) = name.strip_suffix(ext).and_then(|s| s.strip_suffix('.'))
            && !stem.is_empty()
        {
            return stem;
        }
    }
    name
}

enum Cached {
    Found(PathBuf),
    Missing,
    Unknown,
}

enum Entry {
    Found(PathBuf),
    Miss(Instant),
}

#[derive(Default)]
struct Cache {
    map: HashMap<(String, u16), Entry>,
}

impl Cache {
    fn get(&mut self, key: &(String, u16), now: Instant) -> Cached {
        let stale = match self.map.get(key) {
            None => return Cached::Unknown,
            // A file removed since (package uninstalled) must not be returned.
            Some(Entry::Found(path)) if path.exists() => return Cached::Found(path.clone()),
            Some(Entry::Found(_)) => true,
            Some(Entry::Miss(at)) => {
                if now.saturating_duration_since(*at) < MISS_TTL {
                    return Cached::Missing;
                }
                true
            }
        };
        if stale {
            self.map.remove(key);
        }
        Cached::Unknown
    }

    fn put(&mut self, key: (String, u16), found: Option<PathBuf>, now: Instant) {
        if self.map.len() >= CACHE_CAP {
            self.map.clear();
        }
        let entry = found.map_or(Entry::Miss(now), Entry::Found);
        self.map.insert(key, entry);
    }
}

/// Searches `dir` for `name`: flat files first, then up to [`WALK_DEPTH`] levels of
/// subdirectories, preferring the directory whose size (`48x48`, `scalable`) is closest to `size`.
fn find_in_dir(dir: &Path, name: &str, size: u16) -> Option<PathBuf> {
    for ext in FORMATS {
        let candidate = dir.join(format!("{name}.{ext}"));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    // (distance, format rank, path); smaller is better.
    let mut best: Option<(u32, usize, PathBuf)> = None;
    let mut budget = WALK_BUDGET;
    let mut stack = vec![(dir.to_path_buf(), 0u8)];
    while let Some((current, depth)) = stack.pop() {
        if depth >= WALK_DEPTH {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let sub = entry.path();
            // Follows symlinks: themes link directories. Depth and budget stop loops.
            if !sub.is_dir() {
                continue;
            }
            if budget == 0 {
                return best.map(|(_, _, p)| p);
            }
            budget -= 1;
            let distance = sub
                .strip_prefix(dir)
                .map_or(0, |rel| size_distance(rel, size));
            for (rank, ext) in FORMATS.iter().enumerate() {
                let candidate = sub.join(format!("{name}.{ext}"));
                let better = best
                    .as_ref()
                    .is_none_or(|(d, r, _)| (distance, rank) < (*d, *r));
                if better && candidate.is_file() {
                    best = Some((distance, rank, candidate));
                }
            }
            stack.push((sub, depth + 1));
        }
    }
    best.map(|(_, _, p)| p)
}

/// How far a directory's nominal size is from `size`. `scalable` and unsized folders are 0.
fn size_distance(relative: &Path, size: u16) -> u32 {
    for part in relative.components() {
        let part = part.as_os_str().to_string_lossy();
        // `48x48`, `48x48@2`, `48`.
        let head = part.split(['x', '@']).next().unwrap_or("");
        if let Ok(n) = head.parse::<u32>() {
            return n.abs_diff(u32::from(size));
        }
    }
    0
}

/// `gtk-icon-theme-name` from `<config_home>/gtk-4.0/settings.ini`, else `gtk-3.0`. Blocking.
pub fn detect_theme(config_home: &Path) -> Option<String> {
    ["gtk-4.0", "gtk-3.0"].iter().find_map(|dir| {
        let text = std::fs::read_to_string(config_home.join(dir).join("settings.ini")).ok()?;
        parse_gtk_icon_theme(&text)
    })
}

fn parse_gtk_icon_theme(text: &str) -> Option<String> {
    let mut in_settings = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_settings = line == "[Settings]";
        } else if in_settings
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "gtk-icon-theme-name"
        {
            let value = value.trim().trim_matches(['"', '\'']);
            return (!value.is_empty()).then(|| value.to_owned());
        }
    }
    None
}

#[cfg(test)]
pub(crate) mod testutil {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A directory under the system temp dir, removed on drop. Tests never touch process env.
    pub struct TempDir(PathBuf);

    impl TempDir {
        pub fn new(tag: &str) -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "splinter-icons-{tag}-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }

        pub fn path(&self) -> &Path {
            &self.0
        }

        pub fn touch(&self, rel: &str) -> PathBuf {
            let path = self.0.join(rel);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            std::fs::write(&path, b"x").expect("write");
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::TempDir;
    use super::*;

    fn resolver() -> IconResolver {
        IconResolver::new(None)
    }

    #[test]
    fn absolute_paths_pass_through_when_they_exist() {
        let dir = TempDir::new("abs");
        let png = dir.touch("a.png");
        let xpm = dir.touch("b.xpm");
        let r = resolver();
        assert_eq!(
            r.resolve(png.to_str().unwrap(), 48, None),
            Some(png.clone())
        );
        assert_eq!(
            r.resolve(&format!("file://{}", png.display()), 48, None),
            Some(png)
        );
        assert_eq!(r.resolve(xpm.to_str().unwrap(), 48, None), None);
        assert_eq!(r.resolve("/nonexistent/zzz.png", 48, None), None);
    }

    #[test]
    fn file_uris_are_percent_decoded_strictly() {
        let dir = TempDir::new("uri");
        let spaced = dir.touch("my icon%1.png");
        let r = resolver();
        let uri = format!(
            "file://{}",
            spaced
                .display()
                .to_string()
                .replace('%', "%25")
                .replace(' ', "%20")
        );
        assert_eq!(r.resolve(&uri, 48, None), Some(spaced.clone()));
        let local = format!("file://localhost{}", uri.trim_start_matches("file://"));
        assert_eq!(r.resolve(&local, 48, None), Some(spaced.clone()));
        // A plain path keeps its `%`.
        assert_eq!(r.resolve(spaced.to_str().unwrap(), 48, None), Some(spaced));

        assert_eq!(file_uri_path("/a%20b"), Some(PathBuf::from("/a b")));
        assert_eq!(file_uri_path("/caf%C3%A9"), Some(PathBuf::from("/café")));
        for bad in [
            "/a%2", "/a%zz", "/a%", "/a%00b", "/a%ff", "rel/x", "", "host/x", "other/a",
        ] {
            assert_eq!(file_uri_path(bad), None, "{bad:?}");
        }
        assert_eq!(r.resolve("file://relative.png", 48, None), None);
        assert_eq!(r.resolve("file://", 48, None), None);
    }

    #[test]
    fn unsafe_or_empty_names_are_rejected() {
        let r = resolver();
        for name in ["", "  ", "a/b", "../x", "x\0y", "./x"] {
            assert_eq!(r.resolve(name, 48, None), None, "{name:?}");
        }
    }

    #[test]
    fn extra_dir_flat_and_tree() {
        let dir = TempDir::new("extra");
        let flat = dir.touch("flat.svg");
        dir.touch("tree/16x16/apps/ico.png");
        let near = dir.touch("tree/48x48/apps/ico.png");
        dir.touch("tree/256x256/apps/ico.png");
        let r = resolver();
        assert_eq!(r.resolve("flat", 48, Some(dir.path())), Some(flat));
        assert_eq!(
            r.resolve("ico", 40, Some(&dir.path().join("tree"))),
            Some(near)
        );
    }

    #[test]
    fn extra_dir_prefers_png_and_skips_xpm() {
        let dir = TempDir::new("fmt");
        dir.touch("x.xpm");
        dir.touch("x.svg");
        let png = dir.touch("x.png");
        let r = resolver();
        assert_eq!(r.resolve("x", 48, Some(dir.path())), Some(png));
        let only_xpm = TempDir::new("xpm");
        only_xpm.touch("y.xpm");
        // Nothing drawable there; falls through to the theme, which has no `y` either.
        assert_eq!(
            r.resolve("splinter-test-no-such-icon-y", 48, Some(only_xpm.path())),
            None
        );
    }

    #[test]
    fn relative_extra_dir_is_ignored() {
        let r = resolver();
        assert_eq!(
            r.resolve("splinter-test-no-such-icon", 48, Some(Path::new("rel"))),
            None
        );
    }

    #[test]
    fn extension_in_name_is_stripped() {
        assert_eq!(strip_format_ext("a.png"), "a");
        assert_eq!(strip_format_ext("a.b.svg"), "a.b");
        assert_eq!(strip_format_ext(".png"), ".png");
        assert_eq!(strip_format_ext("plain"), "plain");
    }

    #[test]
    fn cache_revalidates_hits_and_expires_misses() {
        let dir = TempDir::new("cache");
        let file = dir.touch("i.png");
        let key = ("i".to_owned(), 48);
        let t0 = Instant::now();
        let mut cache = Cache::default();
        assert!(matches!(cache.get(&key, t0), Cached::Unknown));

        cache.put(key.clone(), Some(file.clone()), t0);
        assert!(matches!(cache.get(&key, t0), Cached::Found(p) if p == file));
        std::fs::remove_file(&file).unwrap();
        assert!(
            matches!(cache.get(&key, t0), Cached::Unknown),
            "removed file is dropped"
        );

        cache.put(key.clone(), None, t0);
        assert!(matches!(
            cache.get(&key, t0 + MISS_TTL / 2),
            Cached::Missing
        ));
        assert!(
            matches!(cache.get(&key, t0 + MISS_TTL), Cached::Unknown),
            "an icon installed later is looked up again"
        );
    }

    #[test]
    fn cache_is_bounded() {
        let mut cache = Cache::default();
        let now = Instant::now();
        for i in 0..CACHE_CAP * 3 {
            cache.put((format!("n{i}"), 48), None, now);
            assert!(cache.map.len() <= CACHE_CAP);
        }
    }

    #[test]
    fn unknown_theme_name_does_not_panic() {
        let r = IconResolver::new(Some("no-such-theme".into()));
        assert_eq!(r.theme(), "no-such-theme");
        assert_eq!(r.resolve("splinter-test-no-such-icon", 48, None), None);
        // Second call is answered by the remembered miss.
        assert_eq!(r.resolve("splinter-test-no-such-icon", 48, None), None);
        assert_eq!(IconResolver::new(Some(String::new())).theme(), "hicolor");
    }

    #[test]
    fn gtk_settings_parse() {
        let ini = "[Other]\ngtk-icon-theme-name=Wrong\n[Settings]\ngtk-theme-name=x\n\
                   gtk-icon-theme-name = 'Papirus-Dark'\n";
        assert_eq!(parse_gtk_icon_theme(ini).as_deref(), Some("Papirus-Dark"));
        assert_eq!(
            parse_gtk_icon_theme("[Settings]\ngtk-icon-theme-name=\n"),
            None
        );
        assert_eq!(parse_gtk_icon_theme(""), None);
    }

    #[test]
    fn detect_theme_prefers_gtk4_then_gtk3() {
        let dir = TempDir::new("gtk");
        assert_eq!(detect_theme(dir.path()), None);
        std::fs::create_dir_all(dir.path().join("gtk-3.0")).unwrap();
        std::fs::write(
            dir.path().join("gtk-3.0/settings.ini"),
            "[Settings]\ngtk-icon-theme-name=Three\n",
        )
        .unwrap();
        assert_eq!(detect_theme(dir.path()).as_deref(), Some("Three"));
        std::fs::create_dir_all(dir.path().join("gtk-4.0")).unwrap();
        std::fs::write(
            dir.path().join("gtk-4.0/settings.ini"),
            "[Settings]\ngtk-icon-theme-name=Four\n",
        )
        .unwrap();
        assert_eq!(detect_theme(dir.path()).as_deref(), Some("Four"));
    }

    #[test]
    fn size_distance_reads_directory_names() {
        assert_eq!(size_distance(Path::new("48x48/apps"), 32), 16);
        assert_eq!(size_distance(Path::new("scalable/apps"), 32), 0);
        assert_eq!(size_distance(Path::new("apps"), 32), 0);
        assert_eq!(size_distance(Path::new("64x64@2/apps"), 64), 0);
    }
}
