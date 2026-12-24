//! Reading the application directories into entries.
//!
//! **Blocking**: reads many small files and resolves every icon. Call it through `spawn_blocking`.
//!
//! The rules, from the Desktop Entry spec:
//!
//! - Directories are searched in priority order, `$XDG_DATA_HOME` first. The first file with an id
//!   wins, **whatever it says**: a user's `Hidden=true` or `NoDisplay=true` copy hides the system
//!   one rather than letting it show through. (zig-shell let the system entry reappear.)
//! - The id is the path below `applications/` with `/` turned into `-`, `.desktop` kept, so
//!   `kde/foo.desktop` is `kde-foo.desktop`.
//! - Only `Type=Application` with an `Exec` and a `Name` is listed. `Hidden`, `NoDisplay` and a
//!   `TryExec` that doesn't resolve to an executable file leave the entry out. (zig-shell ignored
//!   `TryExec`.)
//!
//! `OnlyShowIn` and `NotShowIn` are not applied: zig-shell didn't either, and they depend on the
//! desktop the shell claims to be, which nothing here knows.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use freedesktop_desktop_entry::DesktopEntry;
use splinter_ipc::schema::apps::AppEntry;

use super::exec::process_exec;
use super::launch::Launch;
use crate::icons::{DEFAULT_SIZE, IconResolver};

/// A `.desktop` file larger than this is not an application entry.
const MAX_FILE: u64 = 1 << 20;

/// How many directories deep below `applications/` entries are read.
const MAX_DEPTH: usize = 4;

/// One listed application and what it takes to start it.
#[derive(Debug, Clone)]
pub struct App {
    /// With `frequency` 0: counts are added by the service.
    pub entry: AppEntry,
    pub launch: Launch,
}

/// What a scan found.
#[derive(Debug, Default)]
pub struct Scan {
    pub apps: Vec<App>,
    /// Every directory that existed and was read, the roots and what is below them.
    pub walked: Vec<PathBuf>,
}

/// The `applications` directories to search, highest priority first.
///
/// `$XDG_DATA_HOME` (or `$HOME/.local/share`), then each of `$XDG_DATA_DIRS` (default
/// `/usr/local/share:/usr/share`). Empty and relative entries are ignored, as the XDG spec says
/// for a relative path. Duplicates are dropped.
pub fn application_dirs(
    data_home: Option<&OsStr>,
    home: Option<&OsStr>,
    data_dirs: Option<&OsStr>,
) -> Vec<PathBuf> {
    let mut bases: Vec<PathBuf> = Vec::new();
    match data_home.filter(|v| !v.is_empty()) {
        Some(dir) => bases.push(PathBuf::from(dir)),
        None => {
            if let Some(home) = home.filter(|v| !v.is_empty()) {
                bases.push(PathBuf::from(home).join(".local/share"));
            }
        }
    }
    let data_dirs = data_dirs.filter(|v| !v.is_empty()).map_or_else(
        || OsString::from("/usr/local/share:/usr/share"),
        OsStr::to_owned,
    );
    bases.extend(std::env::split_paths(&data_dirs));

    let mut seen = HashSet::new();
    bases
        .into_iter()
        .filter(|base| base.is_absolute())
        .map(|base| base.join("applications"))
        .filter(|dir| seen.insert(dir.clone()))
        .collect()
}

/// Reads every directory in `dirs`. A directory that can't be read is skipped.
///
/// `locales` pick the translated names; `path_var` is `$PATH`, for `TryExec`.
pub fn scan(
    dirs: &[PathBuf],
    icons: &IconResolver,
    locales: &[String],
    path_var: Option<&OsStr>,
) -> Scan {
    let mut out = Scan::default();
    let mut seen = HashSet::new();
    for root in dirs {
        let mut files = Vec::new();
        walk(root, "", 0, &mut files, &mut out.walked);
        for (id, path) in files {
            let Some(text) = read_small(&path) else {
                continue;
            };
            let Ok(parsed) = DesktopEntry::from_str(path.clone(), &text, Some(locales)) else {
                tracing::debug!("apps: {} does not parse", path.display());
                continue;
            };
            // Marked before the checks below: a user's Hidden copy has to hide the system one.
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Some(app) = to_app(id, path, &parsed, icons, locales, path_var) {
                out.apps.push(app);
            }
        }
    }
    out
}

fn to_app(
    id: String,
    path: PathBuf,
    de: &DesktopEntry,
    icons: &IconResolver,
    locales: &[String],
    path_var: Option<&OsStr>,
) -> Option<App> {
    if de.type_() != Some("Application") || de.hidden() || de.no_display() {
        return None;
    }
    let exec = de.exec().map(str::trim).filter(|e| !e.is_empty())?;
    let name = de.name(locales).filter(|n| !n.is_empty())?.into_owned();
    if let Some(try_exec) = de.try_exec().filter(|t| !t.is_empty())
        && !is_executable(try_exec, path_var)
    {
        return None;
    }
    let icon_key = de.icon().filter(|i| !i.is_empty()).map(str::to_owned);
    let icon = icon_key
        .as_deref()
        .and_then(|name| icons.resolve(name, DEFAULT_SIZE, None))
        .map(|p| p.to_string_lossy().into_owned());
    let list = |values: Vec<&str>| {
        values
            .into_iter()
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let entry = AppEntry {
        id,
        name: name.clone(),
        exec: process_exec(exec),
        frequency: 0,
        comment: de
            .comment(locales)
            .map(|c| c.into_owned())
            .filter(|c| !c.is_empty()),
        icon,
        generic_name: de
            .generic_name(locales)
            .map(|g| g.into_owned())
            .filter(|g| !g.is_empty()),
        categories: de.categories().map(list).unwrap_or_default(),
        keywords: de
            .keywords(locales)
            .map(|k| {
                k.iter()
                    .map(|k| k.as_ref())
                    .filter(|k| !k.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
    };
    let launch = Launch {
        exec: exec.to_owned(),
        terminal: de.terminal(),
        path: de.path().filter(|p| !p.is_empty()).map(PathBuf::from),
        desktop_file: path,
        name,
        icon: icon_key,
    };
    Some(App { entry, launch })
}

/// `.desktop` files below `dir`, as `(id, path)`, in a stable order. `prefix` is the id part
/// contributed by the directories above.
fn walk(
    dir: &Path,
    prefix: &str,
    depth: usize,
    files: &mut Vec<(String, PathBuf)>,
    walked: &mut Vec<PathBuf>,
) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    walked.push(dir.to_owned());
    let mut items: Vec<_> = read.filter_map(Result::ok).collect();
    items.sort_by_key(fs::DirEntry::file_name);
    for item in items {
        let Ok(name) = item.file_name().into_string() else {
            continue;
        };
        let path = item.path();
        // Not followed: a symlinked directory could loop. A symlinked file is common (stow, nix).
        if item.file_type().is_ok_and(|t| t.is_dir()) {
            if depth < MAX_DEPTH {
                walk(&path, &format!("{prefix}{name}-"), depth + 1, files, walked);
            }
        } else if name.ends_with(".desktop") && fs::metadata(&path).is_ok_and(|m| m.is_file()) {
            files.push((format!("{prefix}{name}"), path));
        }
    }
}

fn read_small(path: &Path) -> Option<String> {
    let mut text = String::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_FILE + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() as u64 <= MAX_FILE).then_some(text)
}

/// Whether `TryExec` names a file this user can run: an absolute path, or a name found in `PATH`.
fn is_executable(try_exec: &str, path_var: Option<&OsStr>) -> bool {
    let runnable = |p: &Path| {
        fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if try_exec.starts_with('/') {
        return runnable(Path::new(try_exec));
    }
    if try_exec.contains('/') {
        return false;
    }
    path_var.is_some_and(|path| std::env::split_paths(path).any(|d| runnable(&d.join(try_exec))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons::testutil::TempDir;

    fn entry(name: &str, extra: &str) -> String {
        format!("[Desktop Entry]\nType=Application\nName={name}\nExec={name} %u\n{extra}")
    }

    fn write(dir: &TempDir, rel: &str, text: &str) {
        let path = dir.path().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn run(dirs: &[PathBuf]) -> Vec<AppEntry> {
        let mut apps = scan_with_path(dirs, None).apps;
        apps.sort_by(|a, b| a.entry.id.cmp(&b.entry.id));
        apps.into_iter().map(|a| a.entry).collect()
    }

    fn scan_with_path(dirs: &[PathBuf], path: Option<&OsStr>) -> Scan {
        scan(dirs, &IconResolver::new(None), &[], path)
    }

    fn ids(entries: &[AppEntry]) -> Vec<&str> {
        entries.iter().map(|e| e.id.as_str()).collect()
    }

    #[test]
    fn lists_a_plain_entry_with_its_fields() {
        let dir = TempDir::new("scan-plain");
        write(
            &dir,
            "applications/foo.desktop",
            "[Desktop Entry]\nType=Application\nName=Foo\nComment=Does foo\nGenericName=Fooer\n\
             Exec=foo --flag %U\nCategories=Utility;Foo;\nKeywords=a;b;\nIcon=/nonexistent.png\n",
        );
        let apps = run(&[dir.path().join("applications")]);
        assert_eq!(apps.len(), 1);
        let app = &apps[0];
        assert_eq!(app.id, "foo.desktop");
        assert_eq!(app.name, "Foo");
        assert_eq!(app.exec, "foo --flag ");
        assert_eq!(app.comment.as_deref(), Some("Does foo"));
        assert_eq!(app.generic_name.as_deref(), Some("Fooer"));
        assert_eq!(app.categories, ["Utility", "Foo"]);
        assert_eq!(app.keywords, ["a", "b"]);
        assert_eq!(app.frequency, 0);
        // A name nothing can resolve is left out; the UI never gets a bare name.
        assert_eq!(app.icon, None);
    }

    #[test]
    fn icons_become_file_paths() {
        let dir = TempDir::new("scan-icon");
        let icon = dir.touch("icons/foo.png");
        write(
            &dir,
            "applications/foo.desktop",
            &entry("Foo", &format!("Icon={}\n", icon.display())),
        );
        let apps = run(&[dir.path().join("applications")]);
        assert_eq!(apps[0].icon.as_deref(), icon.to_str());
    }

    #[test]
    fn no_display_hidden_and_other_types_are_left_out() {
        let dir = TempDir::new("scan-filter");
        write(&dir, "a/shown.desktop", &entry("Shown", ""));
        write(&dir, "a/nodisplay.desktop", &entry("N", "NoDisplay=true\n"));
        write(&dir, "a/hidden.desktop", &entry("H", "Hidden=true\n"));
        write(
            &dir,
            "a/link.desktop",
            "[Desktop Entry]\nType=Link\nName=L\nURL=http://x\n",
        );
        write(
            &dir,
            "a/notype.desktop",
            "[Desktop Entry]\nName=T\nExec=t\n",
        );
        write(
            &dir,
            "a/noexec.desktop",
            "[Desktop Entry]\nType=Application\nName=E\n",
        );
        write(
            &dir,
            "a/noname.desktop",
            "[Desktop Entry]\nType=Application\nExec=x\n",
        );
        write(
            &dir,
            "a/broken.desktop",
            "this is not a desktop entry\n\x00\n",
        );
        write(&dir, "a/readme.txt", &entry("Text", ""));
        // The value `false` doesn't hide anything.
        write(
            &dir,
            "a/visible.desktop",
            &entry("V", "NoDisplay=false\nHidden=false\n"),
        );
        let apps = run(&[dir.path().join("a")]);
        assert_eq!(ids(&apps), ["shown.desktop", "visible.desktop"]);
    }

    #[test]
    fn a_user_entry_overrides_the_system_one() {
        let dir = TempDir::new("scan-override");
        write(
            &dir,
            "user/applications/foo.desktop",
            &entry("User Foo", ""),
        );
        write(
            &dir,
            "system/applications/foo.desktop",
            &entry("System Foo", ""),
        );
        write(&dir, "system/applications/bar.desktop", &entry("Bar", ""));
        let apps = run(&[
            dir.path().join("user/applications"),
            dir.path().join("system/applications"),
        ]);
        assert_eq!(ids(&apps), ["bar.desktop", "foo.desktop"]);
        assert_eq!(apps[1].name, "User Foo");
    }

    #[test]
    fn a_hidden_user_copy_removes_the_system_entry() {
        let dir = TempDir::new("scan-mask");
        write(
            &dir,
            "user/applications/foo.desktop",
            &entry("Foo", "Hidden=true\n"),
        );
        write(
            &dir,
            "user/applications/baz.desktop",
            &entry("Baz", "NoDisplay=true\n"),
        );
        write(&dir, "system/applications/foo.desktop", &entry("Foo", ""));
        write(&dir, "system/applications/baz.desktop", &entry("Baz", ""));
        write(&dir, "system/applications/bar.desktop", &entry("Bar", ""));
        let apps = run(&[
            dir.path().join("user/applications"),
            dir.path().join("system/applications"),
        ]);
        assert_eq!(ids(&apps), ["bar.desktop"]);
    }

    #[test]
    fn a_broken_user_file_does_not_hide_the_system_entry() {
        let dir = TempDir::new("scan-broken-user");
        write(&dir, "user/applications/foo.desktop", "garbage\n");
        write(&dir, "system/applications/foo.desktop", &entry("Foo", ""));
        let apps = run(&[
            dir.path().join("user/applications"),
            dir.path().join("system/applications"),
        ]);
        assert_eq!(ids(&apps), ["foo.desktop"]);
    }

    #[test]
    fn subdirectories_join_the_id_with_dashes() {
        let dir = TempDir::new("scan-subdir");
        write(&dir, "applications/kde/foo.desktop", &entry("Foo", ""));
        let scan = scan_with_path(&[dir.path().join("applications")], None);
        assert_eq!(scan.apps[0].entry.id, "kde-foo.desktop");
        assert_eq!(scan.walked.len(), 2);
    }

    #[test]
    fn missing_directories_are_skipped() {
        let dir = TempDir::new("scan-missing");
        write(&dir, "applications/foo.desktop", &entry("Foo", ""));
        let scan = scan_with_path(
            &[
                dir.path().join("nope/applications"),
                dir.path().join("applications"),
            ],
            None,
        );
        assert_eq!(scan.apps.len(), 1);
        assert_eq!(scan.walked, [dir.path().join("applications")]);
    }

    #[test]
    fn try_exec_must_resolve_to_an_executable() {
        let dir = TempDir::new("scan-tryexec");
        let bin = dir.touch("bin/present");
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        dir.touch("bin/not-executable");
        write(&dir, "a/yes.desktop", &entry("Y", "TryExec=present\n"));
        write(
            &dir,
            "a/abs.desktop",
            &entry("A", &format!("TryExec={}\n", bin.display())),
        );
        write(&dir, "a/missing.desktop", &entry("M", "TryExec=absent\n"));
        write(
            &dir,
            "a/plain.desktop",
            &entry("P", "TryExec=not-executable\n"),
        );
        let path = std::env::join_paths([dir.path().join("bin")]).unwrap();
        let scan = scan_with_path(&[dir.path().join("a")], Some(&path));
        let mut ids: Vec<_> = scan.apps.iter().map(|a| a.entry.id.as_str()).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["abs.desktop", "yes.desktop"]);
    }

    #[test]
    fn launch_data_comes_from_the_raw_entry() {
        let dir = TempDir::new("scan-launch");
        write(
            &dir,
            "a/t.desktop",
            "[Desktop Entry]\nType=Application\nName=T\nExec=\"/opt/a b/t\" \"%f\"\nTerminal=true\nPath=/tmp\n",
        );
        let scan = scan_with_path(&[dir.path().join("a")], None);
        let launch = &scan.apps[0].launch;
        assert_eq!(launch.exec, "\"/opt/a b/t\" \"%f\"");
        assert!(launch.terminal);
        assert_eq!(launch.path.as_deref(), Some(Path::new("/tmp")));
        assert_eq!(launch.desktop_file, dir.path().join("a/t.desktop"));
    }

    #[test]
    fn application_dirs_follow_the_xdg_rules() {
        let dirs = application_dirs(
            Some(OsStr::new("/data")),
            Some(OsStr::new("/home/u")),
            Some(OsStr::new("/a:relative:/b::/data")),
        );
        assert_eq!(
            dirs,
            [
                PathBuf::from("/data/applications"),
                PathBuf::from("/a/applications"),
                PathBuf::from("/b/applications"),
            ]
        );
        let defaults = application_dirs(None, Some(OsStr::new("/home/u")), None);
        assert_eq!(
            defaults,
            [
                PathBuf::from("/home/u/.local/share/applications"),
                PathBuf::from("/usr/local/share/applications"),
                PathBuf::from("/usr/share/applications"),
            ]
        );
        assert!(application_dirs(Some(OsStr::new("")), None, Some(OsStr::new(""))).len() == 2);
    }
}
