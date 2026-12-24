//! Where shells, user config, sockets, caches and state live. Spec: `docs/config.md` → Paths.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

const DEFAULT_DATA_DIRS: &str = "/usr/local/share:/usr/share";
const FALLBACK_RUNTIME_DIR: &str = "/tmp";

/// Environment inputs used for path resolution.
#[derive(Debug, Clone, Default)]
pub struct Env {
    pub xdg_config_home: Option<OsString>,
    pub xdg_data_dirs: Option<OsString>,
    pub xdg_runtime_dir: Option<OsString>,
    pub xdg_cache_home: Option<OsString>,
    pub xdg_state_home: Option<OsString>,
    pub xdg_data_home: Option<OsString>,
    pub home: Option<OsString>,
    pub cwd: PathBuf,
}

impl Env {
    /// Captures the relevant environment variables and current working directory.
    pub fn from_process() -> std::io::Result<Self> {
        Ok(Self {
            xdg_config_home: std::env::var_os("XDG_CONFIG_HOME"),
            xdg_data_dirs: std::env::var_os("XDG_DATA_DIRS"),
            xdg_runtime_dir: std::env::var_os("XDG_RUNTIME_DIR"),
            xdg_cache_home: std::env::var_os("XDG_CACHE_HOME"),
            xdg_state_home: std::env::var_os("XDG_STATE_HOME"),
            xdg_data_home: std::env::var_os("XDG_DATA_HOME"),
            home: std::env::var_os("HOME"),
            cwd: std::env::current_dir()?,
        })
    }
}

/// Error returned when resolving a shell manifest path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathError {
    EmptyShell,
    InvalidAppId(String),
    PathNotFound {
        path: PathBuf,
        reason: String,
    },
    ShellNotFound {
        app_id: String,
        searched: Vec<PathBuf>,
    },
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyShell => write!(f, "shell argument must not be empty"),
            Self::InvalidAppId(id) => {
                write!(f, "invalid app_id `{id}`, expected [a-z0-9-]+")
            }
            Self::PathNotFound { path, reason } => {
                write!(f, "shell path `{}` not found: {reason}", path.display())
            }
            Self::ShellNotFound { app_id, searched } => {
                if searched.is_empty() {
                    write!(
                        f,
                        "shell `{app_id}` not found (no valid data directories to search)"
                    )
                } else {
                    let dirs = searched
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect::<Vec<_>>()
                        .join(", ");
                    write!(f, "shell `{app_id}` not found in: {dirs}")
                }
            }
        }
    }
}

impl std::error::Error for PathError {}

/// Resolves a shell argument to the absolute path of a `shell.toml` manifest.
pub fn resolve_shell(env: &Env, shell: &OsStr) -> Result<PathBuf, PathError> {
    if shell.is_empty() {
        return Err(PathError::EmptyShell);
    }

    let bytes = shell.as_bytes();
    let is_path = bytes.contains(&b'/') || bytes.starts_with(b".");

    if is_path {
        resolve_path_arg(env, Path::new(shell))
    } else {
        resolve_installed_shell(env, shell)
    }
}

/// Returns `$XDG_CONFIG_HOME/<app_id>/config.toml` (falling back to `$HOME/.config`).
pub fn user_config_path(env: &Env, app_id: &str) -> Option<PathBuf> {
    xdg_app_dir(
        env.xdg_config_home.as_deref(),
        env.home.as_deref(),
        &[".config"],
        app_id,
    )
    .map(|dir| dir.join("config.toml"))
}

/// Returns `$XDG_CONFIG_HOME/<app_id>/shell.lua` (falling back to `$HOME/.config`).
pub fn user_lua_path(env: &Env, app_id: &str) -> Option<PathBuf> {
    xdg_app_dir(
        env.xdg_config_home.as_deref(),
        env.home.as_deref(),
        &[".config"],
        app_id,
    )
    .map(|dir| dir.join("shell.lua"))
}

/// Returns `$XDG_CACHE_HOME/<app_id>` (falling back to `$HOME/.cache`).
pub fn cache_dir(env: &Env, app_id: &str) -> Option<PathBuf> {
    xdg_app_dir(
        env.xdg_cache_home.as_deref(),
        env.home.as_deref(),
        &[".cache"],
        app_id,
    )
}

/// Returns `$XDG_STATE_HOME/<app_id>` (falling back to `$HOME/.local/state`).
pub fn state_dir(env: &Env, app_id: &str) -> Option<PathBuf> {
    xdg_app_dir(
        env.xdg_state_home.as_deref(),
        env.home.as_deref(),
        &[".local", "state"],
        app_id,
    )
}

/// Returns `$XDG_DATA_HOME/<app_id>/plugins/<id>` (falling back to `$HOME/.local/share`).
///
/// `id` is a validated `<namespace>/<name>`, so it is two directories.
pub fn plugin_data_dir(env: &Env, app_id: &str, id: &str) -> Option<PathBuf> {
    xdg_app_dir(
        env.xdg_data_home.as_deref(),
        env.home.as_deref(),
        &[".local", "share"],
        app_id,
    )
    .map(|dir| dir.join("plugins").join(id))
}

/// Returns `<cache_dir>/plugins/<id>`, with `id` as in [`plugin_data_dir`].
pub fn plugin_cache_dir(env: &Env, app_id: &str, id: &str) -> Option<PathBuf> {
    cache_dir(env, app_id).map(|dir| dir.join("plugins").join(id))
}

/// Returns `$XDG_RUNTIME_DIR/<app_id>/ipc.sock`, falling back to `/tmp/<app_id>/ipc.sock`.
pub fn socket_path(env: &Env, app_id: &str) -> PathBuf {
    usable_abs_path(env.xdg_runtime_dir.as_deref())
        .unwrap_or_else(|| Path::new(FALLBACK_RUNTIME_DIR))
        .join(app_id)
        .join("ipc.sock")
}

/// Whose Lua file it is, which sets what it may do (`docs/config.md` → Layering).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LuaKind {
    /// The manifest's `lua`: part of the shell, like `ui`.
    Shell,
    /// `$XDG_CONFIG_HOME/<app_id>/shell.lua`: the user's, with the limits of their `config.toml`.
    User,
}

/// A Lua file that runs as a config layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LuaLayer {
    pub kind: LuaKind,
    pub path: PathBuf,
}

/// The Lua files to run, in order: the manifest's `lua` if that file exists, then the user's
/// `shell.lua` if it exists. Both run when both exist (roadmap #14), so the user can always change
/// what a shell's own Lua set. Empty when there is neither.
pub fn resolve_lua_layers(env: &Env, app_id: &str, manifest_lua: Option<&Path>) -> Vec<LuaLayer> {
    let shell = manifest_lua
        .filter(|path| is_existing_file(path))
        .map(|path| LuaLayer {
            kind: LuaKind::Shell,
            path: path.to_path_buf(),
        });
    let user = user_lua_path(env, app_id)
        .filter(|path| is_existing_file(path))
        .map(|path| LuaLayer {
            kind: LuaKind::User,
            path,
        });
    shell.into_iter().chain(user).collect()
}

fn resolve_path_arg(env: &Env, path: &Path) -> Result<PathBuf, PathError> {
    let raw_abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env.cwd.join(path)
    };
    let abs: PathBuf = raw_abs.components().collect();

    let meta = std::fs::metadata(&abs).map_err(|err| PathError::PathNotFound {
        path: abs.clone(),
        reason: err.to_string(),
    })?;

    if meta.is_dir() {
        Ok(abs.join("shell.toml"))
    } else if meta.is_file() {
        Ok(abs)
    } else {
        // A FIFO or device would block or misbehave when read as a manifest.
        Err(PathError::PathNotFound {
            path: abs,
            reason: "not a regular file or directory".to_owned(),
        })
    }
}

fn resolve_installed_shell(env: &Env, shell: &OsStr) -> Result<PathBuf, PathError> {
    let app_id = shell
        .to_str()
        .ok_or_else(|| PathError::InvalidAppId(shell.to_string_lossy().into_owned()))?;
    if !super::is_valid_app_id(app_id) {
        return Err(PathError::InvalidAppId(app_id.to_owned()));
    }

    let dirs = data_dirs(env);
    for dir in &dirs {
        let candidate = dir
            .join("splinter")
            .join("shells")
            .join(app_id)
            .join("shell.toml");
        if is_existing_file(&candidate) {
            return Ok(candidate);
        }
    }

    Err(PathError::ShellNotFound {
        app_id: app_id.to_owned(),
        searched: dirs,
    })
}

fn data_dirs(env: &Env) -> Vec<PathBuf> {
    let raw = match env.xdg_data_dirs.as_deref() {
        Some(s) if !s.is_empty() => s,
        _ => OsStr::new(DEFAULT_DATA_DIRS),
    };
    let dirs: Vec<PathBuf> = std::env::split_paths(raw)
        .filter(|p| p.is_absolute())
        .collect();
    if dirs.is_empty() {
        // Only relative entries: treated as unset, like an empty value.
        return std::env::split_paths(DEFAULT_DATA_DIRS).collect();
    }
    dirs
}

fn usable_abs_path(val: Option<&OsStr>) -> Option<&Path> {
    let s = val.filter(|v| !v.is_empty())?;
    let path = Path::new(s);
    path.is_absolute().then_some(path)
}

fn xdg_app_dir(
    xdg: Option<&OsStr>,
    home: Option<&OsStr>,
    home_suffix: &[&str],
    app_id: &str,
) -> Option<PathBuf> {
    if let Some(base) = usable_abs_path(xdg) {
        return Some(base.join(app_id));
    }
    let home = usable_abs_path(home)?;
    let mut path = home.to_path_buf();
    for segment in home_suffix {
        path.push(segment);
    }
    path.push(app_id);
    Some(path)
}

/// A regular file we can open: an unreadable one must not shadow a later candidate.
fn is_existing_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file()) && std::fs::File::open(path).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("splinter-paths-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }

        fn write(&self, rel: &str, contents: &str) -> PathBuf {
            let full = self.path.join(rel);
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&full, contents).unwrap();
            full
        }

        fn create_dir(&self, rel: &str) -> PathBuf {
            let full = self.path.join(rel);
            std::fs::create_dir_all(&full).unwrap();
            full
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn os(s: &str) -> Option<OsString> {
        Some(OsString::from(s))
    }

    #[test]
    fn plugin_dirs_are_per_shell_and_per_id() {
        let env = Env {
            xdg_data_home: os("/data"),
            xdg_cache_home: os("/cache"),
            home: os("/home/user"),
            ..Default::default()
        };
        assert_eq!(
            plugin_data_dir(&env, "myshell", "a/b"),
            Some(PathBuf::from("/data/myshell/plugins/a/b"))
        );
        assert_eq!(
            plugin_cache_dir(&env, "myshell", "a/b"),
            Some(PathBuf::from("/cache/myshell/plugins/a/b"))
        );
        assert_eq!(plugin_data_dir(&Env::default(), "myshell", "a/b"), None);
    }

    #[test]
    fn user_config_path_xdg_config_home_takes_priority() {
        let env = Env {
            xdg_config_home: os("/run/user/1000"),
            home: os("/home/user"),
            ..Default::default()
        };
        assert_eq!(
            user_config_path(&env, "myshell"),
            Some(PathBuf::from("/run/user/1000/myshell/config.toml"))
        );
    }

    #[test]
    fn user_config_path_falls_back_to_home() {
        let env = Env {
            home: os("/home/user"),
            ..Default::default()
        };
        assert_eq!(
            user_config_path(&env, "myshell"),
            Some(PathBuf::from("/home/user/.config/myshell/config.toml"))
        );
    }

    #[test]
    fn user_config_path_none_when_no_env_set() {
        let env = Env::default();
        assert_eq!(user_config_path(&env, "myshell"), None);
    }

    #[test]
    fn user_lua_path_uses_app_id_namespace() {
        let xdg_env = Env {
            xdg_config_home: os("/run/user/1000"),
            home: os("/home/user"),
            ..Default::default()
        };
        assert_eq!(
            user_lua_path(&xdg_env, "myshell"),
            Some(PathBuf::from("/run/user/1000/myshell/shell.lua"))
        );

        let home_env = Env {
            home: os("/home/user"),
            ..Default::default()
        };
        assert_eq!(
            user_lua_path(&home_env, "myshell"),
            Some(PathBuf::from("/home/user/.config/myshell/shell.lua"))
        );
    }

    fn layer(kind: LuaKind, path: &Path) -> LuaLayer {
        LuaLayer {
            kind,
            path: path.to_path_buf(),
        }
    }

    fn xdg(tmp: &TempDir) -> Env {
        Env {
            xdg_config_home: Some(tmp.path().as_os_str().to_os_string()),
            ..Default::default()
        }
    }

    #[test]
    fn no_lua_layers_without_files() {
        let env = Env::default();
        assert_eq!(resolve_lua_layers(&env, "myshell", None), vec![]);
    }

    #[test]
    fn the_manifests_lua_is_a_layer_when_the_file_exists() {
        let tmp = TempDir::new("lua-manifest-exists");
        let manifest_lua = tmp.write("manifest.lua", "-- manifest lua\n");
        assert_eq!(
            resolve_lua_layers(&Env::default(), "myshell", Some(&manifest_lua)),
            vec![layer(LuaKind::Shell, &manifest_lua)]
        );
    }

    #[test]
    fn the_users_lua_is_a_layer_without_a_manifest_lua() {
        let tmp = TempDir::new("lua-fallback-absent");
        let user_lua = tmp.write("myshell/shell.lua", "-- user lua\n");
        assert_eq!(
            resolve_lua_layers(&xdg(&tmp), "myshell", None),
            vec![layer(LuaKind::User, &user_lua)]
        );
    }

    #[test]
    fn a_missing_manifest_lua_leaves_the_users_alone() {
        let tmp = TempDir::new("lua-fallback-missing");
        let user_lua = tmp.write("myshell/shell.lua", "-- user lua\n");
        let missing_manifest = tmp.path().join("nonexistent/config.lua");
        assert_eq!(
            resolve_lua_layers(&xdg(&tmp), "myshell", Some(&missing_manifest)),
            vec![layer(LuaKind::User, &user_lua)]
        );
    }

    #[test]
    fn both_lua_files_run_the_shells_first() {
        let tmp = TempDir::new("lua-manifest-priority");
        let manifest_lua = tmp.write("manifest.lua", "-- manifest lua\n");
        let user_lua = tmp.write("myshell/shell.lua", "-- user lua\n");
        assert_eq!(
            resolve_lua_layers(&xdg(&tmp), "myshell", Some(&manifest_lua)),
            vec![
                layer(LuaKind::Shell, &manifest_lua),
                layer(LuaKind::User, &user_lua)
            ]
        );
    }

    #[test]
    fn socket_path_uses_xdg_runtime_dir_and_app_id() {
        let env = Env {
            xdg_runtime_dir: os("/run/user/1000"),
            ..Default::default()
        };
        assert_eq!(
            socket_path(&env, "myshell"),
            PathBuf::from("/run/user/1000/myshell/ipc.sock")
        );
    }

    #[test]
    fn socket_path_falls_back_to_tmp_app_dir() {
        let env = Env::default();
        assert_eq!(
            socket_path(&env, "myshell"),
            PathBuf::from("/tmp/myshell/ipc.sock")
        );
    }

    #[test]
    fn docs_paths_table_rows() {
        let tmp = TempDir::new("docs-table");
        let data_dir = tmp.create_dir("data");
        let installed = tmp.write("data/splinter/shells/caelestia/shell.toml", "");

        let env = Env {
            xdg_data_dirs: Some(data_dir.as_os_str().to_os_string()),
            xdg_config_home: os("/home/alice/.config"),
            xdg_runtime_dir: os("/run/user/1000"),
            xdg_cache_home: os("/home/alice/.cache"),
            xdg_state_home: os("/home/alice/.local/state"),
            xdg_data_home: os("/home/alice/.local/share"),
            home: os("/home/alice"),
            cwd: tmp.path().to_path_buf(),
        };

        assert_eq!(
            resolve_shell(&env, OsStr::new("caelestia")).unwrap(),
            installed
        );
        assert_eq!(
            user_config_path(&env, "caelestia"),
            Some(PathBuf::from("/home/alice/.config/caelestia/config.toml"))
        );
        assert_eq!(
            user_lua_path(&env, "caelestia"),
            Some(PathBuf::from("/home/alice/.config/caelestia/shell.lua"))
        );
        assert_eq!(
            socket_path(&env, "caelestia"),
            PathBuf::from("/run/user/1000/caelestia/ipc.sock")
        );
        assert_eq!(
            cache_dir(&env, "caelestia"),
            Some(PathBuf::from("/home/alice/.cache/caelestia"))
        );
        assert_eq!(
            state_dir(&env, "caelestia"),
            Some(PathBuf::from("/home/alice/.local/state/caelestia"))
        );
    }

    #[test]
    fn cache_and_state_dir_fallbacks() {
        let home_only = Env {
            home: os("/home/alice"),
            ..Default::default()
        };
        assert_eq!(
            cache_dir(&home_only, "caelestia"),
            Some(PathBuf::from("/home/alice/.cache/caelestia"))
        );
        assert_eq!(
            state_dir(&home_only, "caelestia"),
            Some(PathBuf::from("/home/alice/.local/state/caelestia"))
        );

        let empty = Env::default();
        assert_eq!(cache_dir(&empty, "caelestia"), None);
        assert_eq!(state_dir(&empty, "caelestia"), None);
    }

    #[test]
    fn resolve_shell_directory_and_file_arguments() {
        let tmp = TempDir::new("dir-and-file");
        let dir = tmp.create_dir("my-shell");
        let manifest = tmp.write("my-shell/shell.toml", "");
        let custom = tmp.write("custom.toml", "");

        let env = Env {
            cwd: tmp.path().to_path_buf(),
            ..Default::default()
        };

        assert_eq!(resolve_shell(&env, dir.as_os_str()).unwrap(), manifest);
        assert_eq!(resolve_shell(&env, custom.as_os_str()).unwrap(), custom);
    }

    #[test]
    fn resolve_shell_relative_path_against_cwd() {
        let tmp = TempDir::new("relative-cwd");
        let manifest = tmp.write("sub/dir/shell.toml", "");
        let env = Env {
            cwd: tmp.path().to_path_buf(),
            ..Default::default()
        };

        assert_eq!(
            resolve_shell(&env, OsStr::new("sub/dir")).unwrap(),
            manifest
        );
        assert_eq!(
            resolve_shell(&env, OsStr::new("sub/dir/shell.toml")).unwrap(),
            manifest
        );
    }

    #[test]
    fn resolve_shell_leading_dot_argument() {
        let tmp = TempDir::new("leading-dot");
        let manifest = tmp.write("shell.toml", "");
        let nested = tmp.write("nested/shell.toml", "");
        let env = Env {
            cwd: tmp.path().to_path_buf(),
            ..Default::default()
        };

        assert_eq!(resolve_shell(&env, OsStr::new(".")).unwrap(), manifest);
        assert_eq!(resolve_shell(&env, OsStr::new("./nested")).unwrap(), nested);
    }

    #[test]
    fn resolve_shell_rejects_an_explicit_fifo() {
        let tmp = TempDir::new("fifo");
        let fifo = tmp.path().join("shell.toml");
        let status = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(status.success());
        let env = Env {
            cwd: tmp.path().to_path_buf(),
            ..Default::default()
        };
        assert!(matches!(
            resolve_shell(&env, OsStr::new("./shell.toml")),
            Err(PathError::PathNotFound { .. })
        ));
    }

    #[test]
    fn resolve_shell_skips_an_unreadable_manifest() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = TempDir::new("unreadable");
        let first = tmp.create_dir("first");
        let second = tmp.create_dir("second");
        let locked = tmp.write("first/splinter/shells/caelestia/shell.toml", "");
        let expected = tmp.write("second/splinter/shells/caelestia/shell.toml", "");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::File::open(&locked).is_ok() {
            return; // running as root: permissions are not enforced
        }

        let env = Env {
            xdg_data_dirs: Some(std::env::join_paths([&first, &second]).unwrap()),
            ..Default::default()
        };
        assert_eq!(
            resolve_shell(&env, OsStr::new("caelestia")).unwrap(),
            expected
        );
    }

    #[test]
    fn relative_only_data_dirs_fall_back_to_the_default() {
        let env = Env {
            xdg_data_dirs: Some(OsString::from("relative/share")),
            ..Default::default()
        };
        assert_eq!(
            data_dirs(&env),
            std::env::split_paths(DEFAULT_DATA_DIRS).collect::<Vec<_>>()
        );
    }

    #[test]
    fn resolve_shell_first_data_dir_wins() {
        let tmp = TempDir::new("first-data-dir");
        let first = tmp.create_dir("first");
        let second = tmp.create_dir("second");
        let expected = tmp.write("first/splinter/shells/caelestia/shell.toml", "");
        tmp.write("second/splinter/shells/caelestia/shell.toml", "");

        let joined = std::env::join_paths([&first, &second]).unwrap();
        let env = Env {
            xdg_data_dirs: Some(joined),
            ..Default::default()
        };

        assert_eq!(
            resolve_shell(&env, OsStr::new("caelestia")).unwrap(),
            expected
        );
    }

    #[test]
    fn resolve_shell_missing_shell_errors() {
        let tmp = TempDir::new("missing-shell");
        let d1 = tmp.create_dir("d1");
        let d2 = tmp.create_dir("d2");
        let joined = std::env::join_paths([&d1, &d2]).unwrap();

        let env = Env {
            xdg_data_dirs: Some(joined),
            cwd: tmp.path().to_path_buf(),
            ..Default::default()
        };

        let err = resolve_shell(&env, OsStr::new("missing-app")).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("missing-app"), "unexpected msg: {msg}");
        assert!(
            msg.contains(&d1.display().to_string()),
            "unexpected msg: {msg}"
        );
        assert!(
            msg.contains(&d2.display().to_string()),
            "unexpected msg: {msg}"
        );

        let path_err = resolve_shell(&env, OsStr::new("./does-not-exist")).unwrap_err();
        assert!(matches!(path_err, PathError::PathNotFound { .. }));

        let empty_err = resolve_shell(&env, OsStr::new("")).unwrap_err();
        assert_eq!(empty_err, PathError::EmptyShell);
    }

    #[test]
    fn resolve_shell_invalid_app_id() {
        let env = Env::default();
        assert_eq!(
            resolve_shell(&env, OsStr::new("Invalid_ID")),
            Err(PathError::InvalidAppId("Invalid_ID".into()))
        );
        assert_eq!(
            resolve_shell(&env, OsStr::new("Upper")),
            Err(PathError::InvalidAppId("Upper".into()))
        );
    }

    #[test]
    fn empty_and_relative_xdg_values_count_as_unset() {
        let tmp = TempDir::new("empty-relative-xdg");
        let valid_data = tmp.create_dir("valid-data");
        let expected_shell = tmp.write("valid-data/splinter/shells/myshell/shell.toml", "");

        let mut data_dirs = OsString::from(":relative/path:");
        data_dirs.push(valid_data.as_os_str());
        data_dirs.push(":");

        let env = Env {
            xdg_config_home: os(""),
            xdg_cache_home: os("relative/cache"),
            xdg_state_home: os("relative/state"),
            xdg_runtime_dir: os("relative/runtime"),
            xdg_data_dirs: Some(data_dirs),
            home: os("/home/alice"),
            ..Default::default()
        };

        assert_eq!(
            user_config_path(&env, "myshell"),
            Some(PathBuf::from("/home/alice/.config/myshell/config.toml"))
        );
        assert_eq!(
            user_lua_path(&env, "myshell"),
            Some(PathBuf::from("/home/alice/.config/myshell/shell.lua"))
        );
        assert_eq!(
            cache_dir(&env, "myshell"),
            Some(PathBuf::from("/home/alice/.cache/myshell"))
        );
        assert_eq!(
            state_dir(&env, "myshell"),
            Some(PathBuf::from("/home/alice/.local/state/myshell"))
        );
        assert_eq!(
            socket_path(&env, "myshell"),
            PathBuf::from("/tmp/myshell/ipc.sock")
        );
        assert_eq!(
            resolve_shell(&env, OsStr::new("myshell")).unwrap(),
            expected_shell
        );

        let relative_home = Env {
            xdg_config_home: os("relative/config"),
            home: os("relative/home"),
            ..Default::default()
        };
        assert_eq!(user_config_path(&relative_home, "myshell"), None);

        let empty_data_dirs = Env {
            xdg_data_dirs: os(""),
            ..Default::default()
        };
        let err = resolve_shell(&empty_data_dirs, OsStr::new("definitely-missing")).unwrap_err();
        assert_eq!(
            err,
            PathError::ShellNotFound {
                app_id: "definitely-missing".into(),
                searched: vec![
                    PathBuf::from("/usr/local/share"),
                    PathBuf::from("/usr/share"),
                ],
            }
        );
    }
}
