//! Reads `shell.toml` and `config.toml` into partial config layers, and all of a shell's config
//! at once with [`load_shell`] and [`load_shell_at_startup`].

use super::packages::{self, PluginPlan};
use super::paths::{self, Env, LuaKind, LuaLayer};
use super::types::{Config, PartialConfig};
use super::validate::{ConfigError, is_valid_app_id};
use std::ffi::OsStr;
use std::fmt;
use std::path::{Path, PathBuf};

const TOML_DATETIME_KEY: &str = "$__toml_private_datetime";

/// Error returned when loading or parsing a manifest or user config file.
#[derive(Debug)]
pub enum LoadError {
    /// Failed to read the config file from disk.
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// Failed to parse TOML or deserialize into [`PartialConfig`].
    Parse {
        path: PathBuf,
        line: Option<usize>,
        column: Option<usize>,
        message: String,
    },
    /// Manifest failed identity or entry validation.
    Config { path: PathBuf, source: ConfigError },
    /// User config attempted to set a manifest-only identity field.
    DisallowedField { path: PathBuf, field: &'static str },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Parse {
                path,
                line: Some(line),
                column: Some(column),
                message,
            } => write!(f, "{}:{line}:{column}: {message}", path.display()),
            Self::Parse {
                path,
                line: Some(line),
                column: None,
                message,
            } => write!(f, "{}:{line}: {message}", path.display()),
            Self::Parse { path, message, .. } => write!(f, "{}: {message}", path.display()),
            Self::Config { path, source } => write!(f, "{}: {source}", path.display()),
            Self::DisallowedField { path, field } => {
                write!(f, "{}: user config cannot set `{field}`", path.display())
            }
        }
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Config { source, .. } => Some(source),
            Self::Parse { .. } | Self::DisallowedField { .. } => None,
        }
    }
}

/// A shell's whole config: every layer merged and validated, and its plugin packages resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    pub config: Config,
    pub plugins: PluginPlan,
    /// For the log. They name files and keys, never values.
    pub warnings: Vec<String>,
    /// Why some plugins are missing from `plugins`. Only [`load_shell_at_startup`] skips any.
    pub skipped: Vec<String>,
}

/// Resolves `shell` and loads, merges and validates its config layers and plugin packages.
/// For a reload: one plugin that can't run fails it, so that the running config stays.
///
/// Without the Lua layers: [`load_layers`] and [`Layers::finish`] are the parts, for a caller that
/// has to run Lua in between.
pub fn load_shell(env: &Env, shell: &OsStr) -> Result<Loaded, String> {
    let mut loaded = load_shell_at_startup(env, shell)?;
    if loaded.skipped.is_empty() {
        Ok(loaded)
    } else {
        Err(loaded.skipped.swap_remove(0))
    }
}

/// Like [`load_shell`], but leaves out plugins that can't run: there is no running config to
/// keep, and one broken package is no reason to have no shell at all.
pub fn load_shell_at_startup(env: &Env, shell: &OsStr) -> Result<Loaded, String> {
    load_layers(env, shell)?.finish(env, &[])
}

/// The TOML layers of a shell, merged but not yet resolved, and the Lua files that go on top.
///
/// Lua is a separate step because it runs on its own thread and can take a while: the caller
/// decides how long to wait for it, and whether to wait at all.
#[derive(Debug, Clone)]
pub struct Layers {
    manifest_path: PathBuf,
    merged: PartialConfig,
    warnings: Vec<String>,
    /// In the order they run, the shell's first. Empty means no Lua thread is needed.
    pub lua: Vec<LuaLayer>,
}

/// Resolves `shell` and reads `shell.toml` and the user's `config.toml` (layers 2 and 3).
pub fn load_layers(env: &Env, shell: &OsStr) -> Result<Layers, String> {
    let manifest_path = paths::resolve_shell(env, shell).map_err(|e| e.to_string())?;
    let mut merged = load_manifest(&manifest_path).map_err(|e| e.to_string())?;

    let mut warnings = Vec::new();
    if let Some(app_id) = merged.app_id.as_deref()
        && let Some(user_path) = paths::user_config_path(env, app_id)
    {
        let user = load_user_config(&user_path).map_err(|e| e.to_string())?;
        let result = super::merge::merge_user(merged, user);
        warnings.extend(unknown_names(&result, &user_path));
        merged = result.config;
    }
    let mut lua = Vec::new();
    if let Some(app_id) = merged.app_id.as_deref() {
        let manifest_lua = merged.lua.as_deref().map(Path::new);
        lua = paths::resolve_lua_layers(env, app_id, manifest_lua);
        if let Some(missing) = manifest_lua.filter(|_| lua.iter().all(|l| l.kind != LuaKind::Shell))
        {
            warnings.push(format!(
                "{}: the shell's `lua` file {} can't be read, skipping it",
                manifest_path.display(),
                missing.display()
            ));
        }
    }
    Ok(Layers {
        manifest_path,
        merged,
        warnings,
        lua,
    })
}

fn unknown_names(result: &super::merge::UserMerge, from: &Path) -> Vec<String> {
    let mut warnings = Vec::new();
    for (kind, names) in [
        ("surface", &result.unknown_surfaces),
        ("plugin", &result.unknown_plugins),
    ] {
        warnings.extend(names.iter().map(|name| {
            format!(
                "{}: {kind} `{name}` is not in the shell's manifest, adding it",
                from.display()
            )
        }));
    }
    warnings
}

impl Layers {
    /// Puts the Lua layers on top (step 4, in the order given), resolves and validates the result
    /// and reads the plugin packages. `lua` is what [`parse_lua_layer`] returned for each file.
    pub fn finish(&self, env: &Env, lua: &[(LuaLayer, PartialConfig)]) -> Result<Loaded, String> {
        let mut merged = self.merged.clone();
        let mut warnings = self.warnings.clone();
        for (layer, partial) in lua {
            match layer.kind {
                // A typo in the shell's own Lua is the author's to find, not a user's.
                LuaKind::Shell => merged = super::merge::merge(merged, partial.clone()),
                LuaKind::User => {
                    let result = super::merge::merge_user(merged, partial.clone());
                    warnings.extend(unknown_names(&result, &layer.path));
                    merged = result.config;
                }
            }
        }
        let config = merged
            .resolve()
            .map_err(|e| format!("{}: {e}", self.manifest_path.display()))?;
        let resolved = packages::resolve(env, &config.app_id, &config.plugins);
        warnings.extend(resolved.warnings);
        Ok(Loaded {
            config,
            plugins: resolved.plan,
            warnings,
            skipped: resolved.errors.iter().map(ToString::to_string).collect(),
        })
    }
}

/// Loads and validates a shell manifest (`shell.toml`) from disk.
pub fn load_manifest(path: &Path) -> Result<PartialConfig, LoadError> {
    let bytes = std::fs::read(path).map_err(|source| LoadError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    parse_manifest(&decode_utf8(bytes, path)?, path)
}

/// Loads a user config (`config.toml`) from disk, returning defaults if the file is missing.
pub fn load_user_config(path: &Path) -> Result<PartialConfig, LoadError> {
    match std::fs::read(path) {
        Ok(bytes) => parse_user_config(&decode_utf8(bytes, path)?, path),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(PartialConfig::default()),
        Err(source) => Err(LoadError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Parses a shell manifest from TOML source text, resolving relative paths against `path`'s directory.
pub fn parse_manifest(source: &str, path: &Path) -> Result<PartialConfig, LoadError> {
    let mut partial = parse_toml(source, path)?;

    let Some(app_id) = partial.app_id.as_deref() else {
        return Err(LoadError::Config {
            path: path.to_path_buf(),
            source: ConfigError::MissingAppId,
        });
    };
    if !is_valid_app_id(app_id) {
        return Err(LoadError::Config {
            path: path.to_path_buf(),
            source: ConfigError::InvalidAppId(app_id.to_owned()),
        });
    }

    let Some(ui) = partial.ui.as_deref() else {
        return Err(LoadError::Config {
            path: path.to_path_buf(),
            source: ConfigError::MissingUi,
        });
    };
    if ui.is_empty() {
        return Err(LoadError::Config {
            path: path.to_path_buf(),
            source: ConfigError::EmptyUi,
        });
    }

    let base_dir = path.parent().unwrap_or_else(|| Path::new(""));
    partial.ui = partial.ui.map(|p| resolve_relative_path(base_dir, &p));
    resolve_shared_paths(&mut partial, base_dir);

    Ok(partial)
}

/// Parses a user config from TOML source text, rejecting identity fields and resolving relative paths.
pub fn parse_user_config(source: &str, path: &Path) -> Result<PartialConfig, LoadError> {
    let mut partial = parse_toml(source, path)?;

    for (present, field) in [
        (partial.app_id.is_some(), "app_id"),
        (partial.name.is_some(), "name"),
        (partial.version.is_some(), "version"),
        (partial.ui.is_some(), "ui"),
        // The shell's Lua is part of the shell, like `ui` (W0-17 decision, 2026-12-18).
        (partial.lua.is_some(), "lua"),
    ] {
        if present {
            return Err(LoadError::DisallowedField {
                path: path.to_path_buf(),
                field,
            });
        }
    }

    let base_dir = path.parent().unwrap_or_else(|| Path::new(""));
    resolve_shared_paths(&mut partial, base_dir);

    Ok(partial)
}

/// Turns what a `shell.lua` produced (JSON, after the Lua thread converted it) into a config layer,
/// with the same checks as a TOML file: the same fields, the same errors, paths relative to the
/// Lua file, and no identity fields for the user's.
///
/// `line` is where the script handed over its config, when it did that with a call.
pub fn parse_lua_layer(
    mut value: serde_json::Value,
    layer: &LuaLayer,
    line: Option<usize>,
) -> Result<PartialConfig, LoadError> {
    // An empty Lua table can't say whether it is a list or a table; the schema can.
    make_empty_lists(&mut value);
    let mut partial: PartialConfig =
        serde_json::from_value(value.clone()).map_err(|err| LoadError::Parse {
            path: layer.path.clone(),
            line,
            column: None,
            message: locate_error(&value, &err.to_string()),
        })?;

    check_and_normalize(&mut partial.settings, "settings", &layer.path)?;
    for (name, plugin) in &mut partial.plugins {
        let at = format!("plugins.{name}.settings");
        check_and_normalize(plugin.settings.expose_mut(), &at, &layer.path)?;
    }

    // The shell's own Lua may set what the manifest sets, except what names the shell and what
    // loads it. The user's may set none of it, as in `config.toml`.
    for (present, field) in [
        (partial.app_id.is_some(), "app_id"),
        (partial.lua.is_some(), "lua"),
        (partial.name.is_some(), "name"),
        (partial.version.is_some(), "version"),
        (partial.ui.is_some(), "ui"),
    ] {
        let allowed = layer.kind == LuaKind::Shell && !matches!(field, "app_id" | "lua");
        if present && !allowed {
            return Err(LoadError::DisallowedField {
                path: layer.path.clone(),
                field,
            });
        }
    }

    let base_dir = layer.path.parent().unwrap_or_else(|| Path::new(""));
    partial.ui = partial.ui.map(|p| resolve_relative_path(base_dir, &p));
    resolve_shared_paths(&mut partial, base_dir);
    Ok(partial)
}

/// The keys whose value is a list. An empty Lua table written there is an empty list.
fn make_empty_lists(value: &mut serde_json::Value) {
    use serde_json::Value;
    let empty_list = |v: &mut Value| {
        if matches!(v, Value::Object(map) if map.is_empty()) {
            *v = Value::Array(Vec::new());
        }
    };
    let Value::Object(root) = value else { return };
    for key in ["css", "fonts"] {
        root.get_mut(key).map(empty_list);
    }
    if let Some(Value::Object(surfaces)) = root.get_mut("surfaces") {
        for surface in surfaces.values_mut() {
            if let Value::Object(surface) = surface {
                for key in ["anchor", "monitors"] {
                    surface.get_mut(key).map(empty_list);
                }
            }
        }
    }
}

/// serde's message for a value that doesn't fit doesn't say where it is. Find the key by trying
/// each one alone, outermost first, and put its path in front of the message.
fn locate_error(value: &serde_json::Value, message: &str) -> String {
    use serde_json::Value;
    let fits = |path: &[&str], key: &str, child: &Value| {
        let mut alone = child.clone();
        for name in std::iter::once(key).chain(path.iter().rev().copied()) {
            alone = Value::Object(std::iter::once((name.to_owned(), alone)).collect());
        }
        serde_json::from_value::<PartialConfig>(alone).is_ok()
    };
    let mut path: Vec<&str> = Vec::new();
    let mut at = value;
    while let Value::Object(map) = at {
        let Some((key, child)) = map.iter().find(|(key, child)| !fits(&path, key, child)) else {
            break;
        };
        path.push(key);
        at = child;
    }
    let Some(last) = path.last() else {
        return message.to_owned();
    };
    // Some of the field deserializers name the field themselves.
    let message = message
        .strip_prefix(&format!("{last}: "))
        .unwrap_or(message);
    format!("{}: {message}", path.join("."))
}

/// Reads a TOML file for a script's `toml(path)`: UTF-8, parsing and the `inf`/`nan` and datetime
/// handling are those of `config.toml`, so the errors name the file, line and column alike.
/// Unlike a layer it can hold anything, so it isn't checked against the schema here: whatever the
/// script puts in its config goes through [`parse_lua_layer`].
pub fn load_toml_fragment(path: &Path) -> Result<serde_json::Value, LoadError> {
    /// Far more than any config; a script could point `toml()` at a huge file otherwise.
    const MAX_BYTES: u64 = 4 << 20;
    let io = |source| LoadError::Io {
        path: path.to_path_buf(),
        source,
    };
    // Opening a FIFO would block with nothing to interrupt it.
    let meta = std::fs::metadata(path).map_err(io)?;
    if !meta.is_file() {
        return Err(io(std::io::Error::other("not a regular file")));
    }
    if meta.len() > MAX_BYTES {
        return Err(io(std::io::Error::other("file is larger than 4 MiB")));
    }
    let source = decode_utf8(std::fs::read(path).map_err(io)?, path)?;
    let mut value: serde_json::Value =
        toml::from_str(&source).map_err(|err| toml_error(&source, path, &err))?;
    if let Some(at) = find_null(&value, "") {
        return Err(LoadError::Parse {
            path: path.to_path_buf(),
            line: None,
            column: None,
            message: format!(
                "{}: inf and nan are not supported",
                at.trim_start_matches('.')
            ),
        });
    }
    normalize_toml_datetimes(&mut value);
    Ok(value)
}

/// Like `read_to_string`, but the error names the line and column of the first bad byte.
pub(super) fn decode_utf8(bytes: Vec<u8>, path: &Path) -> Result<String, LoadError> {
    String::from_utf8(bytes).map_err(|err| {
        let valid = err.utf8_error().valid_up_to();
        let prefix = std::str::from_utf8(&err.as_bytes()[..valid]).unwrap_or_default();
        let (line, column) = line_col_from_offset(prefix, valid);
        LoadError::Parse {
            path: path.to_path_buf(),
            line: Some(line),
            column: Some(column),
            message: "invalid UTF-8".to_owned(),
        }
    })
}

/// TOML has no null, so a null after parsing is an `inf` or `nan` that JSON can't hold.
fn find_null(value: &serde_json::Value, at: &str) -> Option<String> {
    match value {
        serde_json::Value::Null => Some(at.to_owned()),
        serde_json::Value::Array(items) => items
            .iter()
            .enumerate()
            .find_map(|(i, v)| find_null(v, &format!("{at}[{i}]"))),
        serde_json::Value::Object(map) => map
            .iter()
            .find_map(|(k, v)| find_null(v, &format!("{at}.{k}"))),
        _ => None,
    }
}

fn parse_toml(source: &str, path: &Path) -> Result<PartialConfig, LoadError> {
    let mut partial: PartialConfig =
        toml::from_str(source).map_err(|err| toml_error(source, path, &err))?;

    check_and_normalize(&mut partial.settings, "settings", path)?;
    for (name, plugin) in &mut partial.plugins {
        let at = format!("plugins.{name}.settings");
        check_and_normalize(plugin.settings.expose_mut(), &at, path)?;
    }

    Ok(partial)
}

/// A TOML error with its line and column, without the source line that `Display` would quote.
pub(super) fn toml_error(source: &str, path: &Path, err: &toml::de::Error) -> LoadError {
    let position = err.span().map(|s| line_col_from_offset(source, s.start));
    LoadError::Parse {
        path: path.to_path_buf(),
        line: position.map(|(line, _)| line),
        column: position.map(|(_, column)| column),
        message: err.message().to_owned(),
    }
}

/// Rejects numbers JSON can't hold and turns TOML dates into strings.
fn check_and_normalize(
    settings: &mut serde_json::Map<String, serde_json::Value>,
    at: &str,
    path: &Path,
) -> Result<(), LoadError> {
    for (key, value) in settings {
        if let Some(at) = find_null(value, &format!("{at}.{key}")) {
            return Err(LoadError::Parse {
                path: path.to_path_buf(),
                line: None,
                column: None,
                message: format!("{at}: inf and nan are not supported"),
            });
        }
        normalize_toml_datetimes(value);
    }
    Ok(())
}

fn resolve_shared_paths(partial: &mut PartialConfig, base_dir: &Path) {
    partial.lua = partial
        .lua
        .take()
        .map(|p| resolve_relative_path(base_dir, &p));
    if let Some(css) = partial.css.as_mut() {
        for p in css {
            *p = resolve_relative_path(base_dir, p);
        }
    }
    if let Some(fonts) = partial.fonts.as_mut() {
        for p in fonts {
            *p = resolve_relative_path(base_dir, p);
        }
    }
    for plugin in partial.plugins.values_mut() {
        // An empty path is reported as missing later, not taken as `base_dir`.
        if let Some(package) = plugin.package.as_mut().filter(|p| !p.is_empty()) {
            *package = resolve_relative_path(base_dir, package);
        }
    }
}

fn resolve_relative_path(base_dir: &Path, raw: &str) -> String {
    let path = Path::new(raw);
    if path.is_absolute() {
        raw.to_owned()
    } else {
        base_dir.join(path).to_string_lossy().into_owned()
    }
}

fn normalize_toml_datetimes(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            if map.len() == 1
                && let Some(serde_json::Value::String(dt)) = map.get(TOML_DATETIME_KEY)
            {
                *value = serde_json::Value::String(dt.clone());
                return;
            }
            for v in map.values_mut() {
                normalize_toml_datetimes(v);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                normalize_toml_datetimes(item);
            }
        }
        _ => {}
    }
}

fn line_col_from_offset(source: &str, byte_offset: usize) -> (usize, usize) {
    let mut line = 1;
    let mut col = 1;
    for (idx, ch) in source.char_indices() {
        if idx >= byte_offset {
            break;
        }
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Anchor, InputMode, KeyboardMode, Layer, LogLevel, Renderer};

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("splinter-load-{}-{name}", std::process::id()));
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

    #[test]
    fn a_parse_error_with_only_a_line_names_the_line() {
        let err = LoadError::Parse {
            path: PathBuf::from("/x/shell.lua"),
            line: Some(7),
            column: None,
            message: "bad".into(),
        };
        assert_eq!(err.to_string(), "/x/shell.lua:7: bad");
    }

    #[test]
    fn invalid_utf8_reports_line_and_column() {
        let dir = TempDir::new("utf8");
        let path = dir.path.join("config.toml");
        std::fs::write(&path, b"log_level = \"info\"\nrenderer = \"\xff\"\n").unwrap();
        let err = load_user_config(&path).unwrap_err();
        assert!(
            matches!(
                err,
                LoadError::Parse {
                    line: Some(2),
                    column: Some(13),
                    ..
                }
            ),
            "{err}"
        );
    }

    #[test]
    fn non_finite_settings_are_rejected() {
        let path = Path::new("/home/u/.config/caelestia/config.toml");
        for src in [
            "[settings]\nlimit = inf\n",
            "[settings]\nlimits = [1.0, nan]\n",
        ] {
            let err = parse_user_config(src, path).unwrap_err();
            assert!(err.to_string().contains("inf and nan"), "{src}: {err}");
        }
    }

    #[test]
    fn docs_manifest_example_loads_and_resolves() {
        let doc = include_str!("../../../../docs/config.md");
        let start = doc.find("```toml\n").expect("missing toml fence") + "```toml\n".len();
        let end = start + doc[start..].find("```").expect("unclosed toml fence");
        let toml_src = &doc[start..end];

        let manifest_path = Path::new("/shells/caelestia/shell.toml");
        let partial = parse_manifest(toml_src, manifest_path).unwrap();
        let cfg = partial.resolve().unwrap();

        assert_eq!(cfg.app_id, "caelestia");
        assert_eq!(cfg.name.as_deref(), Some("Caelestia"));
        assert_eq!(cfg.version.as_deref(), Some("0.1.0"));
        assert_eq!(cfg.ui, "/shells/caelestia/dist/app.js");
        assert_eq!(cfg.css, vec!["/shells/caelestia/dist/app.css"]);
        assert_eq!(
            cfg.fonts,
            vec!["/shells/caelestia/dist/MaterialSymbolsRounded.ttf"]
        );
        assert_eq!(cfg.lua.as_deref(), Some("/shells/caelestia/shell.lua"));
        assert_eq!(cfg.log_level, LogLevel::Info);
        assert_eq!(cfg.renderer, Renderer::Cpu);

        let bar = &cfg.surfaces["bar"];
        assert!(bar.enabled);
        assert_eq!(bar.order, 0);
        assert_eq!(bar.layer, Layer::Top);
        assert_eq!(bar.anchor, vec![Anchor::Left, Anchor::Top, Anchor::Bottom]);
        assert_eq!(bar.width, 48);
        assert_eq!(bar.height, 0);
        assert_eq!(bar.exclusive_zone, 48);
        assert_eq!(bar.keyboard, KeyboardMode::None);
        assert_eq!(bar.input, InputMode::Full);
        assert!(bar.monitors.is_empty());
        assert!(!bar.singleton);
        assert!(bar.visible);

        let launcher = &cfg.surfaces["launcher"];
        assert_eq!(launcher.layer, Layer::Overlay);
        assert_eq!(launcher.keyboard, KeyboardMode::OnDemand);
        assert_eq!(launcher.input, InputMode::None);
        assert!(!launcher.visible);

        let sysload = &cfg.plugins["sysload"];
        assert!(sysload.enabled);
        assert_eq!(sysload.package, "/shells/caelestia/plugins/sysload");
        assert!(sysload.restart_on_exit);
        assert_eq!(sysload.settings.expose()["interval"], serde_json::json!(5));

        assert_eq!(cfg.settings.get("bar_count"), Some(&serde_json::json!(20)));
        assert_eq!(
            cfg.settings.get("favourite_apps"),
            Some(&serde_json::json!(["firefox", "foot"]))
        );
    }

    #[test]
    fn manifest_valid_parses_to_partial_and_config() {
        let toml = r#"
app_id = "myshell"
name = "My Shell"
version = "1.0.0"
ui = "dist/app.js"
log_level = "warn"
"#;
        let partial = parse_manifest(toml, Path::new("/fake/shells/myshell/shell.toml")).unwrap();
        assert_eq!(partial.app_id.as_deref(), Some("myshell"));
        assert_eq!(partial.name.as_deref(), Some("My Shell"));
        assert_eq!(partial.version.as_deref(), Some("1.0.0"));
        assert_eq!(partial.lua, None);
        assert_eq!(
            partial.ui.as_deref(),
            Some("/fake/shells/myshell/dist/app.js")
        );
        assert_eq!(partial.log_level, Some(LogLevel::Warn));

        let cfg = partial.resolve().unwrap();
        assert_eq!(cfg.ui, "/fake/shells/myshell/dist/app.js");
        assert_eq!(cfg.log_level, LogLevel::Warn);
        assert!(cfg.surfaces.is_empty());
    }

    #[test]
    fn manifest_missing_app_id_returns_missing_app_id() {
        let err = parse_manifest("ui = \"dist/app.js\"\n", Path::new("/fake/dir/shell.toml"))
            .unwrap_err();
        assert!(matches!(
            err,
            LoadError::Config {
                source: ConfigError::MissingAppId,
                ..
            }
        ));
        assert!(err.to_string().starts_with("/fake/dir/shell.toml:"));
    }

    #[test]
    fn manifest_missing_or_empty_ui_returns_config_error() {
        let missing = parse_manifest("app_id = \"myshell\"\n", Path::new("/fake/dir/shell.toml"))
            .unwrap_err();
        assert!(matches!(
            missing,
            LoadError::Config {
                source: ConfigError::MissingUi,
                ..
            }
        ));
        assert!(missing.to_string().starts_with("/fake/dir/shell.toml:"));

        let empty = parse_manifest(
            "app_id = \"myshell\"\nui = \"\"\n",
            Path::new("/fake/dir/shell.toml"),
        )
        .unwrap_err();
        assert!(matches!(
            empty,
            LoadError::Config {
                source: ConfigError::EmptyUi,
                ..
            }
        ));
        assert!(empty.to_string().starts_with("/fake/dir/shell.toml:"));
    }

    #[test]
    fn manifest_invalid_or_empty_app_id_returns_invalid_app_id() {
        for bad in ["My_Shell", "", "MyShell"] {
            let src = format!("app_id = \"{bad}\"\nui = \"app.js\"\n");
            let err = parse_manifest(&src, Path::new("/fake/dir/shell.toml")).unwrap_err();
            assert!(
                matches!(
                    &err,
                    LoadError::Config {
                        source: ConfigError::InvalidAppId(id),
                        ..
                    } if id == bad
                ),
                "unexpected error for {bad:?}: {err}"
            );
            assert!(err.to_string().starts_with("/fake/dir/shell.toml:"));
        }
    }

    #[test]
    fn manifest_app_id_allows_digits_and_hyphens() {
        let p = parse_manifest(
            "app_id = \"my-shell-2\"\nui = \"app.js\"\n",
            Path::new("/dir/shell.toml"),
        )
        .unwrap();
        assert_eq!(p.app_id.as_deref(), Some("my-shell-2"));
    }

    #[test]
    fn manifest_relative_and_absolute_paths() {
        let toml = r#"
app_id = "bar"
ui = "ui/app.js"
lua = "config.lua"
css = ["styles/a.css", "/etc/bar/global.css"]
fonts = ["fonts/icon.ttf", "/usr/share/fonts/mono.ttf"]
"#;
        let p = parse_manifest(toml, Path::new("/home/user/shells/bar/shell.toml")).unwrap();
        assert_eq!(p.ui.as_deref(), Some("/home/user/shells/bar/ui/app.js"));
        assert_eq!(p.lua.as_deref(), Some("/home/user/shells/bar/config.lua"));
        assert_eq!(
            p.css,
            Some(vec![
                "/home/user/shells/bar/styles/a.css".to_owned(),
                "/etc/bar/global.css".to_owned(),
            ])
        );
        assert_eq!(
            p.fonts,
            Some(vec![
                "/home/user/shells/bar/fonts/icon.ttf".to_owned(),
                "/usr/share/fonts/mono.ttf".to_owned(),
            ])
        );

        let abs_toml = r#"
app_id = "bar"
ui = "/opt/bar/app.js"
lua = "/opt/bar/shell.lua"
"#;
        let p_abs = parse_manifest(abs_toml, Path::new("/some/dir/shell.toml")).unwrap();
        assert_eq!(p_abs.ui.as_deref(), Some("/opt/bar/app.js"));
        assert_eq!(p_abs.lua.as_deref(), Some("/opt/bar/shell.lua"));
    }

    #[test]
    fn manifest_does_not_apply_defaults_or_validate_surfaces_plugins() {
        let toml = r#"
app_id = "minimal"
ui = "app.js"

[surfaces.bar]
width = 0
height = 0

[plugins.sysload]
package = "plugins/sysload"
"#;
        let p = parse_manifest(toml, Path::new("/shells/minimal/shell.toml")).unwrap();
        assert_eq!(p.log_level, None);
        assert_eq!(p.renderer, None);
        assert_eq!(p.css, None);
        assert_eq!(p.fonts, None);
        assert_eq!(
            p.plugins["sysload"].package.as_deref(),
            Some("/shells/minimal/plugins/sysload")
        );
    }

    #[test]
    fn user_config_missing_file_returns_default() {
        let tmp = TempDir::new("missing-user-cfg");
        let missing = tmp.path().join("config.toml");
        let cfg = load_user_config(&missing).unwrap();
        assert_eq!(cfg, PartialConfig::default());
    }

    #[test]
    fn missing_manifest_and_unreadable_files_error_with_path() {
        let tmp = TempDir::new("io-errors");
        let missing_manifest = tmp.path().join("shell.toml");
        let err = load_manifest(&missing_manifest).unwrap_err();
        assert!(matches!(err, LoadError::Io { .. }));
        assert!(
            err.to_string()
                .starts_with(&missing_manifest.display().to_string())
        );

        let dir_as_file = tmp.create_dir("a-dir");
        let manifest_dir_err = load_manifest(&dir_as_file).unwrap_err();
        assert!(matches!(manifest_dir_err, LoadError::Io { .. }));
        assert!(
            manifest_dir_err
                .to_string()
                .starts_with(&dir_as_file.display().to_string())
        );

        let user_dir_err = load_user_config(&dir_as_file).unwrap_err();
        assert!(matches!(user_dir_err, LoadError::Io { .. }));
        assert!(
            user_dir_err
                .to_string()
                .starts_with(&dir_as_file.display().to_string())
        );
    }

    #[test]
    fn user_config_loads_from_disk_and_resolves_relative_paths() {
        let tmp = TempDir::new("user-cfg-disk");
        let cfg_path = tmp.write(
            "caelestia/config.toml",
            r#"
css = ["extra.css", "/abs/theme.css"]
fonts = ["my.ttf"]

[plugins.helper]
package = "plugins/helper"
"#,
        );
        let p = load_user_config(&cfg_path).unwrap();
        let dir = cfg_path.parent().unwrap();
        assert_eq!(
            p.css,
            Some(vec![
                dir.join("extra.css").to_string_lossy().into_owned(),
                "/abs/theme.css".to_owned(),
            ])
        );
        assert_eq!(
            p.fonts,
            Some(vec![dir.join("my.ttf").to_string_lossy().into_owned()])
        );
        assert_eq!(
            p.plugins["helper"].package.as_deref(),
            dir.join("plugins/helper").to_str()
        );
    }

    #[test]
    fn user_config_rejects_identity_fields_by_name() {
        let path = Path::new("/home/alice/.config/caelestia/config.toml");
        for (field, snippet) in [
            ("app_id", "app_id = \"other\"\n"),
            ("name", "name = \"Other\"\n"),
            ("version", "version = \"2.0.0\"\n"),
            ("ui", "ui = \"other.js\"\n"),
            ("lua", "lua = \"custom.lua\"\n"),
        ] {
            let err = parse_user_config(snippet, path).unwrap_err();
            let msg = err.to_string();
            assert!(
                msg.starts_with("/home/alice/.config/caelestia/config.toml:"),
                "msg: {msg}"
            );
            assert!(msg.contains(field), "msg: {msg}");
        }
    }

    #[test]
    fn parse_errors_include_path_line_and_char_column() {
        let path = Path::new("/tmp/test/config.toml");

        let malformed = "log_level = \"info\"\nbad_key = [\n";
        let err = parse_user_config(malformed, path).unwrap_err();
        let msg = err.to_string();
        assert!(msg.starts_with("/tmp/test/config.toml:2:12:"), "msg: {msg}");

        // Multi-byte UTF-8 characters before the syntax error: column must count chars, not bytes.
        let utf8 = "name = \"café☕\" = \n";
        let err = parse_manifest(utf8, path).unwrap_err();
        let msg = err.to_string();
        assert!(msg.starts_with("/tmp/test/config.toml:1:16:"), "msg: {msg}");
    }

    #[test]
    fn unknown_enum_and_unknown_key_report_line() {
        let path = Path::new("/etc/shell/config.toml");

        let bad_enum = "\n\n[surfaces.bar]\nwidth = 48\nlayer = \"middle\"\n";
        let err = parse_user_config(bad_enum, path).unwrap_err();
        let msg = err.to_string();
        assert!(msg.starts_with("/etc/shell/config.toml:5:"), "msg: {msg}");
        assert!(msg.contains("layer"), "msg: {msg}");
        assert!(msg.contains("middle"), "msg: {msg}");

        let bad_key = "[surfaces.bar]\nwidth = 48\nnonsense = true\n";
        let err = parse_user_config(bad_key, path).unwrap_err();
        let msg = err.to_string();
        assert!(msg.starts_with("/etc/shell/config.toml:3:"), "msg: {msg}");
        assert!(msg.contains("nonsense"), "msg: {msg}");
    }

    #[test]
    fn legacy_plugin_keys_say_what_replaced_them() {
        let source = "[plugins.sysload]\nenabled = false\ncommand = [\"python3\", \"x.py\"]\n";
        let err = parse_user_config(source, Path::new("/etc/shell/config.toml")).unwrap_err();
        let msg = err.to_string();
        assert!(msg.starts_with("/etc/shell/config.toml:3:"), "msg: {msg}");
        assert!(msg.contains("set `package` to a directory"), "msg: {msg}");
    }

    #[test]
    fn plugin_settings_dates_become_strings() {
        let source = "[plugins.a.settings]\nday = 2026-12-17\n";
        let p = parse_user_config(source, Path::new("/tmp/config.toml")).unwrap();
        assert_eq!(
            p.plugins["a"].settings.expose()["day"],
            serde_json::json!("2026-12-17")
        );
    }

    #[test]
    fn settings_toml_datetimes_become_plain_strings() {
        let toml = r#"
[settings]
created = 2026-12-17
timestamp = 2026-12-17T18:24:53Z
alarm = 08:30:00
dates = [2026-01-01, { when = 2026-06-15 }]

[settings.nested]
updated = 2026-12-18T09:00:00-03:00
"#;
        let p = parse_user_config(toml, Path::new("/tmp/config.toml")).unwrap();
        assert_eq!(
            p.settings.get("created"),
            Some(&serde_json::json!("2026-12-17"))
        );
        assert_eq!(
            p.settings.get("timestamp"),
            Some(&serde_json::json!("2026-12-17T18:24:53Z"))
        );
        assert_eq!(
            p.settings.get("alarm"),
            Some(&serde_json::json!("08:30:00"))
        );
        assert_eq!(
            p.settings.get("dates"),
            Some(&serde_json::json!(["2026-01-01", { "when": "2026-06-15" }]))
        );
        assert_eq!(
            p.settings.get("nested"),
            Some(&serde_json::json!({ "updated": "2026-12-18T09:00:00-03:00" }))
        );
    }
}
