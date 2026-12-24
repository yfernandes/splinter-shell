//! Resolves `[plugins.<alias>]` to a launch plan by reading each package's `plugin.toml`.
//! Spec: `docs/config.md` → Plugin packages, `docs/plugins.md` → Package and identity.
//!
//! Reads files but starts nothing and creates no directories: the supervisor (`plugins`) does both.
//! Diagnostics name files, tables and keys, never the value of a plugin setting.

use super::load;
use super::paths::{self, Env};
use super::types::{Plugin, PluginSettings};
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};

/// The SPP core version this host speaks.
const SPEC: i64 = 1;
/// The only service runtime this host can start.
const RUNTIME: &str = "exec";
/// Namespaces the host owns, so no package can provide a capability in them.
const HOST_NAMESPACES: [&str; 4] = ["bus", "plugin", "shell", "system"];
/// `plugin.toml` keys that are part of the draft but that Splinter does nothing with.
const UNUSED_KEYS: [&str; 3] = ["ext", "license", "system_deps"];
const UNUSED_SERVICE_KEYS: [&str; 1] = ["interface"];

/// A package that can't run, with the message for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageError(String);

impl fmt::Display for PackageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PackageError {}

/// Every enabled plugin, validated, by alias. Package ids are unique in a plan.
pub type PluginPlan = BTreeMap<String, PluginLaunch>;

/// What the supervisor needs to start one plugin and to check its `hello`.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginLaunch {
    /// Stable `<namespace>/<name>`. The alias is only the local, public channel name.
    pub id: String,
    pub name: Option<String>,
    pub version: Option<String>,
    /// Canonical package directory, the child's working directory.
    pub package_dir: PathBuf,
    /// Canonical executable inside `package_dir`.
    pub entry: PathBuf,
    pub requires: Vec<Capability>,
    pub optional: Vec<Capability>,
    /// A key that is in no public capability here is private.
    pub provides: Vec<Provided>,
    pub restart_on_exit: bool,
    /// Per shell and per id. May not exist yet.
    pub data_dir: PathBuf,
    /// Per shell and per id. May not exist yet.
    pub cache_dir: PathBuf,
    /// Package defaults with the user's values on top, for the host-owned `plugin.<id>.config`.
    pub settings: PluginSettings,
}

impl PluginLaunch {
    /// Whether a running instance of `self` can become `other` with only a new
    /// `plugin.<id>.config`.
    pub fn same_but_settings(&self, other: &Self) -> bool {
        let with_new_settings = Self {
            settings: other.settings.clone(),
            ..self.clone()
        };
        with_new_settings == *other
    }
}

/// A capability with its major version, written `system.exec@1`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Capability {
    pub name: String,
    pub major: u32,
}

impl Capability {
    fn parse(text: &str) -> Option<Self> {
        let (name, major) = text.split_once('@')?;
        let canonical = !major.starts_with('0') && major.bytes().all(|b| b.is_ascii_digit());
        (name.contains('.') && splinter_ipc::channel::is_valid_channel(name) && canonical)
            .then(|| major.parse().ok())
            .flatten()
            .map(|major| Self {
                name: name.to_owned(),
                major,
            })
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.name, self.major)
    }
}

/// Who may reach the keys of a provided capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Public,
    Private,
}

/// One `[[provides]]` entry. Keys are local to the plugin's own scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provided {
    pub capability: Capability,
    pub visibility: Visibility,
    pub sensitive: bool,
    pub state: Vec<String>,
    pub events: Vec<String>,
    pub commands: Vec<String>,
}

#[derive(Deserialize)]
struct RawManifest {
    id: String,
    name: Option<String>,
    version: Option<String>,
    spec: i64,
    #[serde(default)]
    requires: Vec<String>,
    #[serde(default)]
    optional: Vec<String>,
    service: Option<RawService>,
    #[serde(default)]
    provides: Vec<RawProvided>,
    #[serde(default)]
    setting: Vec<RawSetting>,
    #[serde(flatten)]
    other: BTreeMap<String, IgnoredAny>,
}

#[derive(Deserialize)]
struct RawService {
    runtime: String,
    entry: String,
    #[serde(flatten)]
    other: BTreeMap<String, IgnoredAny>,
}

// Unknown keys are errors here: a misspelled `sensitive` must not expose anything.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProvided {
    capability: String,
    visibility: Visibility,
    #[serde(default)]
    sensitive: bool,
    #[serde(default)]
    state: Vec<String>,
    #[serde(default)]
    events: Vec<String>,
    #[serde(default)]
    commands: Vec<String>,
}

/// `[[setting]]`. Keys that only matter to a settings UI (`label`, `visible_when`) are ignored.
#[derive(Deserialize)]
struct RawSetting {
    key: String,
    #[serde(rename = "type")]
    kind: SettingKind,
    default: Option<Value>,
    #[serde(default)]
    options: Vec<String>,
    min: Option<i64>,
    max: Option<i64>,
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SettingKind {
    String,
    Bool,
    Int,
    Select,
    Folder,
    Glyph,
}

/// What [`resolve`] found.
#[derive(Debug, Default)]
pub struct Resolved {
    pub plan: PluginPlan,
    /// For the log.
    pub warnings: Vec<String>,
    /// Why the plugins that aren't in `plan` can't run. The caller decides whether that is fatal.
    pub errors: Vec<PackageError>,
}

/// Resolves every enabled plugin. One that can't run doesn't affect the others. If two share an
/// id, the first alias keeps it.
pub fn resolve(env: &Env, app_id: &str, plugins: &BTreeMap<String, Plugin>) -> Resolved {
    let mut resolved = Resolved::default();
    let Resolved {
        plan,
        warnings,
        errors,
    } = &mut resolved;
    for (alias, plugin) in plugins.iter().filter(|(_, plugin)| plugin.enabled) {
        let launch = match resolve_one(env, app_id, alias, plugin, warnings) {
            Ok(launch) => launch,
            Err(message) => {
                errors.push(PackageError(format!("plugins.{alias}: {message}")));
                continue;
            }
        };
        if let Some((other, _)) = plan.iter().find(|(_, other)| other.id == launch.id) {
            errors.push(PackageError(format!(
                "plugins.{alias}: package id `{}` is already used by plugins.{other}; \
                 disable one of them",
                launch.id
            )));
            continue;
        }
        plan.insert(alias.clone(), launch);
    }
    resolved
}

fn resolve_one(
    env: &Env,
    app_id: &str,
    alias: &str,
    plugin: &Plugin,
    warnings: &mut Vec<String>,
) -> Result<PluginLaunch, String> {
    let package_dir = std::fs::canonicalize(&plugin.package)
        .map_err(|e| format!("package `{}`: {e}", plugin.package))?;
    let path = package_dir.join("plugin.toml");
    let at = |message: String| format!("{}: {message}", path.display());

    // Checked before reading: a FIFO would block.
    let meta = std::fs::metadata(&path).map_err(|e| at(e.to_string()))?;
    if !meta.is_file() {
        return Err(at("not a regular file".into()));
    }
    let bytes = std::fs::read(&path).map_err(|e| at(e.to_string()))?;
    let source = load::decode_utf8(bytes, &path).map_err(|e| e.to_string())?;
    let raw: RawManifest =
        toml::from_str(&source).map_err(|e| load::toml_error(&source, &path, &e).to_string())?;

    if !is_valid_id(&raw.id) {
        return Err(at(format!(
            "id: invalid value `{}`, expected `<namespace>/<name>` in [a-z0-9_-]",
            raw.id
        )));
    }
    if raw.spec != SPEC {
        return Err(at(format!(
            "spec: version {} is not supported, expected {SPEC}",
            raw.spec
        )));
    }
    let service = raw
        .service
        .ok_or_else(|| at("[service] is missing, so there is nothing to run".into()))?;
    if service.runtime != RUNTIME {
        return Err(at(format!(
            "service.runtime: `{}` is not supported, expected `{RUNTIME}`",
            service.runtime
        )));
    }
    let entry = resolve_entry(&package_dir, &service.entry)
        .map_err(|e| at(format!("service.entry: `{}` {e}", service.entry)))?;
    let requires = parse_capabilities("requires", &raw.requires).map_err(at)?;
    let optional = parse_capabilities("optional", &raw.optional).map_err(at)?;
    if let Some(both) = optional.iter().find(|c| requires.contains(c)) {
        return Err(at(format!("optional: `{both}` is already in requires")));
    }
    let provides = parse_provides(raw.provides).map_err(at)?;

    let unknown = |keys: &BTreeMap<String, IgnoredAny>, prefix: &str, unused: &[&str]| {
        keys.keys()
            .filter(|key| !unused.contains(&key.as_str()))
            .map(|key| at(format!("ignoring unknown key `{prefix}{key}`")))
            .collect::<Vec<_>>()
    };
    warnings.extend(unknown(&raw.other, "", &UNUSED_KEYS));
    warnings.extend(unknown(&service.other, "service.", &UNUSED_SERVICE_KEYS));

    check_declarations(&raw.setting).map_err(at)?;
    let (settings, undeclared) = resolve_settings(&raw.setting, plugin.settings.expose())?;
    warnings.extend(undeclared.iter().map(|key| {
        format!("plugins.{alias}.settings.{key}: ignored, the package has no such setting")
    }));

    let no_home = |var: &str| format!("no directory for its files: set HOME or {var}");
    Ok(PluginLaunch {
        data_dir: paths::plugin_data_dir(env, app_id, &raw.id)
            .ok_or_else(|| no_home("XDG_DATA_HOME"))?,
        cache_dir: paths::plugin_cache_dir(env, app_id, &raw.id)
            .ok_or_else(|| no_home("XDG_CACHE_HOME"))?,
        id: raw.id,
        name: raw.name,
        version: raw.version,
        package_dir,
        entry,
        requires,
        optional,
        provides,
        restart_on_exit: plugin.restart_on_exit,
        settings,
    })
}

/// `<namespace>/<name>`. Also safe as two directory names, since `.` isn't allowed.
fn is_valid_id(id: &str) -> bool {
    let valid = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
    };
    id.split_once('/')
        .is_some_and(|(namespace, name)| valid(namespace) && valid(name))
}

/// The canonical entry, which must be an executable file inside the package.
fn resolve_entry(package_dir: &Path, entry: &str) -> Result<PathBuf, String> {
    const ESCAPES: &str = "must stay inside the package directory";
    let relative = Path::new(entry);
    if entry.is_empty() {
        return Err("must not be empty".into());
    }
    if !relative
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err(ESCAPES.into());
    }
    // Follows symlinks, so one that leads outside is caught too.
    let path = std::fs::canonicalize(package_dir.join(relative)).map_err(|e| e.to_string())?;
    if !path.starts_with(package_dir) {
        return Err(ESCAPES.into());
    }
    let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("is not a regular file".into());
    }
    if meta.permissions().mode() & 0o111 == 0 {
        return Err("is not executable, run `chmod +x` on it".into());
    }
    Ok(path)
}

fn parse_capability(field: &str, text: &str) -> Result<Capability, String> {
    Capability::parse(text).ok_or_else(|| {
        format!("{field}: invalid capability `{text}`, expected a form like `system.exec@1`")
    })
}

fn parse_capabilities(field: &str, texts: &[String]) -> Result<Vec<Capability>, String> {
    let mut all = Vec::new();
    for text in texts {
        let capability = parse_capability(field, text)?;
        if all.contains(&capability) {
            return Err(format!("{field}: `{capability}` is listed twice"));
        }
        all.push(capability);
    }
    Ok(all)
}

fn parse_provides(raw: Vec<RawProvided>) -> Result<Vec<Provided>, String> {
    let mut all: Vec<Provided> = Vec::new();
    for item in raw {
        let capability = parse_capability("provides", &item.capability)?;
        let namespace = capability.name.split('.').next().unwrap_or_default();
        if HOST_NAMESPACES.contains(&namespace) {
            return Err(format!(
                "provides: `{capability}` is in the host's `{namespace}` namespace"
            ));
        }
        if all.iter().any(|other| other.capability == capability) {
            return Err(format!("provides: `{capability}` is listed twice"));
        }
        for (kind, keys) in [
            ("state", &item.state),
            ("events", &item.events),
            ("commands", &item.commands),
        ] {
            let mut seen = BTreeSet::new();
            for key in keys {
                let at = format!("provides `{capability}`: {kind}");
                if !is_valid_local_key(key) {
                    return Err(format!("{at}: invalid key `{key}`"));
                }
                if key == "config" {
                    return Err(format!(
                        "{at}: `config` holds the plugin's private settings and belongs to the host"
                    ));
                }
                if !seen.insert(key) {
                    return Err(format!("{at}: `{key}` is listed twice"));
                }
            }
        }
        all.push(Provided {
            capability,
            visibility: item.visibility,
            sensitive: item.sensitive,
            state: item.state,
            events: item.events,
            commands: item.commands,
        });
    }
    Ok(all)
}

/// Dotted, non-empty segments. Wider than a channel name (mixed case is fine), but no wildcard.
fn is_valid_local_key(key: &str) -> bool {
    key.split('.').all(|segment| {
        !segment.is_empty()
            && !segment
                .chars()
                .any(|c| c == '*' || c.is_whitespace() || c.is_control())
    })
}

/// Checks the package's own `[[setting]]` tables.
fn check_declarations(declared: &[RawSetting]) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for setting in declared {
        let key = &setting.key;
        if key.is_empty() {
            return Err("setting: key must not be empty".into());
        }
        if !seen.insert(key) {
            return Err(format!("setting `{key}`: declared twice"));
        }
        if setting.kind == SettingKind::Select && setting.options.is_empty() {
            return Err(format!("setting `{key}`: a select needs options"));
        }
        if let Some(default) = &setting.default {
            check_value(setting, default).map_err(|e| format!("setting `{key}`: default: {e}"))?;
        }
    }
    Ok(())
}

/// Defaults with the user's values on top, and the user's keys the package doesn't declare.
fn resolve_settings(
    declared: &[RawSetting],
    user: &Map<String, Value>,
) -> Result<(PluginSettings, Vec<String>), String> {
    let mut resolved = Map::new();
    for setting in declared {
        let key = &setting.key;
        if let Some(value) = user.get(key) {
            check_value(setting, value).map_err(|e| format!("settings.{key}: {e}"))?;
            resolved.insert(key.clone(), value.clone());
        } else if let Some(default) = &setting.default {
            resolved.insert(key.clone(), default.clone());
        }
    }
    let undeclared = user
        .keys()
        .filter(|key| !declared.iter().any(|setting| setting.key == **key))
        .cloned()
        .collect();
    Ok((PluginSettings::new(resolved), undeclared))
}

/// The error says what was expected and never repeats the value.
fn check_value(setting: &RawSetting, value: &Value) -> Result<(), String> {
    let (ok, expected) = match setting.kind {
        SettingKind::String | SettingKind::Folder | SettingKind::Glyph => {
            (value.is_string(), "a string".to_owned())
        }
        SettingKind::Bool => (value.is_boolean(), "true or false".to_owned()),
        SettingKind::Int => {
            let ok = value.as_i64().is_some_and(|n| {
                setting.min.is_none_or(|min| n >= min) && setting.max.is_none_or(|max| n <= max)
            });
            let mut expected = "an integer".to_owned();
            if let Some(min) = setting.min {
                expected += &format!(", at least {min}");
            }
            if let Some(max) = setting.max {
                expected += &format!(", at most {max}");
            }
            (ok, expected)
        }
        SettingKind::Select => (
            value
                .as_str()
                .is_some_and(|s| setting.options.iter().any(|option| option == s)),
            format!("one of: {}", setting.options.join(", ")),
        ),
    };
    if ok {
        Ok(())
    } else {
        Err(format!("expected {expected}"))
    }
}

/// A shell directory with packages, for the tests here and in `reload`.
#[cfg(test)]
pub(crate) mod fixture {
    use super::*;

    pub const HELLO: &str = r#"
id = "example/hello"
spec = 1

[service]
runtime = "exec"
entry = "hello.py"

[[setting]]
key = "greeting"
type = "string"
default = "hi"
"#;

    pub struct Shell {
        pub root: PathBuf,
    }

    impl Shell {
        /// `name` must be unique among the tests of this binary.
        pub fn new(name: &str) -> Self {
            let root = std::env::temp_dir()
                .join(format!("splinter-packages-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            // Plans hold canonical paths.
            let root = root.canonicalize().unwrap();
            Self { root }
        }

        pub fn write(&self, relative: &str, text: &str) {
            let path = self.root.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        pub fn executable(&self, relative: &str) {
            self.write(relative, "#!/bin/sh\n");
            let mode = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(self.root.join(relative), mode).unwrap();
        }

        /// A package in `plugins/<dir>` with an executable `hello.py`.
        pub fn package(&self, dir: &str, manifest: &str) {
            self.write(&format!("plugins/{dir}/plugin.toml"), manifest);
            self.executable(&format!("plugins/{dir}/hello.py"));
        }

        /// Writes `shell.toml` with `extra` after the identity fields.
        pub fn manifest(&self, extra: &str) {
            self.write(
                "shell.toml",
                &format!("app_id = \"test\"\nui = \"ui.js\"\n{extra}"),
            );
        }

        pub fn env(&self) -> Env {
            Env {
                home: Some(self.root.join("home").into()),
                cwd: self.root.clone(),
                ..Default::default()
            }
        }

        pub fn load(&self) -> Result<load::Loaded, String> {
            load::load_shell(&self.env(), self.root.as_os_str())
        }

        pub fn load_at_startup(&self) -> Result<load::Loaded, String> {
            load::load_shell_at_startup(&self.env(), self.root.as_os_str())
        }
    }

    impl Drop for Shell {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixture::{HELLO, Shell};
    use super::*;
    use serde_json::json;

    const ENABLE: &str = "[plugins.hello]\npackage = \"plugins/hello\"\n";
    const MARKER: &str = "s3cr3t-marker";

    /// The load error for a `hello` package with this manifest.
    fn error(name: &str, manifest: &str) -> String {
        let shell = Shell::new(name);
        shell.package("hello", manifest);
        shell.manifest(ENABLE);
        shell.load().unwrap_err()
    }

    #[test]
    fn full_manifest_becomes_a_launch_plan() {
        let shell = Shell::new("full");
        shell.package(
            "hello",
            r#"
id = "example/hello"
name = "Hello"
version = "1.2.0"
license = "MIT"
spec = 1
requires = ["system.exec@1"]
optional = ["shell.notify@2", "shell.notify@1"]
system_deps = ["python3"]

[service]
runtime = "exec"
entry = "./hello.py"
interface = "interface.json"

[[provides]]
capability = "example.hello@1"
visibility = "public"
state = ["greeting", "deep.Mixed"]
events = ["greeted"]

[[provides]]
capability = "example.hello.vault@1"
visibility = "private"
sensitive = true
commands = ["unlock"]

[[setting]]
key = "greeting"
type = "string"
label = "Greeting"

[ext.splinter]
frontend = "frontends/splinter"
"#,
        );
        shell.manifest(&format!("{ENABLE}restart_on_exit = false\n"));
        let loaded = shell.load().unwrap();
        assert_eq!(loaded.warnings, Vec::<String>::new());

        let cap = |name: &str, major| Capability {
            name: name.into(),
            major,
        };
        let dir = shell.root.join("plugins/hello");
        let expected = PluginLaunch {
            id: "example/hello".into(),
            name: Some("Hello".into()),
            version: Some("1.2.0".into()),
            entry: dir.join("hello.py"),
            package_dir: dir,
            requires: vec![cap("system.exec", 1)],
            optional: vec![cap("shell.notify", 2), cap("shell.notify", 1)],
            provides: vec![
                Provided {
                    capability: cap("example.hello", 1),
                    visibility: Visibility::Public,
                    sensitive: false,
                    state: vec!["greeting".into(), "deep.Mixed".into()],
                    events: vec!["greeted".into()],
                    commands: vec![],
                },
                Provided {
                    capability: cap("example.hello.vault", 1),
                    visibility: Visibility::Private,
                    sensitive: true,
                    state: vec![],
                    events: vec![],
                    commands: vec!["unlock".into()],
                },
            ],
            restart_on_exit: false,
            data_dir: shell
                .root
                .join("home/.local/share/test/plugins/example/hello"),
            cache_dir: shell.root.join("home/.cache/test/plugins/example/hello"),
            // No default and no user value: the key is absent.
            settings: PluginSettings::default(),
        };
        assert_eq!(loaded.plugins["hello"], expected);
        assert_eq!(
            loaded.plugins["hello"].requires[0].to_string(),
            "system.exec@1"
        );
        // Resolving creates nothing.
        assert!(!shell.root.join("home").exists());
    }

    #[test]
    fn a_broken_package_is_skipped_at_startup_and_fatal_on_reload() {
        let shell = Shell::new("lenient");
        shell.package("bad", &HELLO.replace("\"exec\"", "\"luau@1\""));
        shell.package("good", HELLO);
        shell.package("twin", HELLO);
        shell.manifest(
            "[plugins.bad]\npackage = \"plugins/bad\"\n\
             [plugins.good]\npackage = \"plugins/good\"\n\
             [plugins.twin]\npackage = \"plugins/twin\"\n",
        );
        let loaded = shell.load_at_startup().unwrap();
        assert_eq!(loaded.plugins.keys().collect::<Vec<_>>(), ["good"]);
        assert_eq!(loaded.skipped.len(), 2, "{:?}", loaded.skipped);
        assert!(loaded.skipped[0].contains("plugins.bad: "));
        assert!(loaded.skipped[1].contains("already used by plugins.good"));

        assert!(shell.load().unwrap_err().contains("plugins.bad: "));
        // Anything else that is wrong still stops the start.
        shell.manifest("renderer = \"steam\"\n");
        assert!(shell.load_at_startup().is_err());
    }

    #[test]
    fn docs_plugin_manifest_example_resolves() {
        let doc = include_str!("../../../../docs/config.md");
        let start = doc.find("```toml\nid = ").expect("plugin.toml example") + "```toml\n".len();
        let end = start + doc[start..].find("```").unwrap();
        let shell = Shell::new("docs");
        shell.package("hello", &doc[start..end]);
        shell.manifest(ENABLE);
        let loaded = shell.load().unwrap();
        assert_eq!(loaded.warnings, Vec::<String>::new());
        assert_eq!(loaded.plugins["hello"].id, "example/hello");
    }

    #[test]
    fn disabled_plugins_need_no_package() {
        let shell = Shell::new("disabled");
        shell.manifest("[plugins.gone]\npackage = \"plugins/gone\"\nenabled = false\n");
        let loaded = shell.load().unwrap();
        assert!(loaded.plugins.is_empty());
        assert!(!loaded.config.plugins["gone"].enabled);
    }

    #[test]
    fn missing_package_and_manifest_name_the_alias_and_path() {
        let shell = Shell::new("missing");
        shell.manifest(ENABLE);
        let err = shell.load().unwrap_err();
        assert!(err.contains("plugins.hello: package `"), "{err}");
        assert!(err.contains("plugins/hello"), "{err}");

        shell.executable("plugins/hello/hello.py");
        let err = shell.load().unwrap_err();
        assert!(err.contains("plugins/hello/plugin.toml"), "{err}");
    }

    #[test]
    fn invalid_manifests_are_rejected() {
        let provides = |body: &str| format!("{HELLO}\n[[provides]]\n{body}\n");
        let public = "capability = \"a.b@1\"\nvisibility = \"public\"";
        let cases = [
            (
                "no-id",
                HELLO.replace("id =", "name ="),
                "missing field `id`",
            ),
            (
                "id-dot",
                HELLO.replace("example/hello", "example/he.llo"),
                "id: invalid value",
            ),
            (
                "id-flat",
                HELLO.replace("example/hello", "hello"),
                "id: invalid value",
            ),
            (
                "id-deep",
                HELLO.replace("example/hello", "a/b/c"),
                "id: invalid value",
            ),
            (
                "id-case",
                HELLO.replace("example/hello", "a/B"),
                "id: invalid value",
            ),
            (
                "spec",
                HELLO.replace("spec = 1", "spec = 2"),
                "version 2 is not supported",
            ),
            (
                "runtime",
                HELLO.replace("\"exec\"", "\"luau@1\""),
                "`luau@1` is not supported",
            ),
            (
                "no-service",
                "id = \"a/b\"\nspec = 1\n".into(),
                "[service] is missing",
            ),
            (
                "syntax",
                "id = \"a/b\"\nspec = = 1\n".into(),
                "plugin.toml:2:",
            ),
            (
                "requires",
                HELLO.replace("spec = 1", "spec = 1\nrequires = [\"system.exec\"]"),
                "requires: invalid capability `system.exec`",
            ),
            (
                "major-zero",
                HELLO.replace("spec = 1", "spec = 1\noptional = [\"system.exec@0\"]"),
                "optional: invalid capability",
            ),
            (
                "twice",
                HELLO.replace("spec = 1", "spec = 1\nrequires = [\"a.b@1\", \"a.b@1\"]"),
                "`a.b@1` is listed twice",
            ),
            (
                "both",
                HELLO.replace(
                    "spec = 1",
                    "spec = 1\nrequires = [\"a.b@1\"]\noptional = [\"a.b@1\"]",
                ),
                "already in requires",
            ),
            (
                "no-visibility",
                provides("capability = \"a.b@1\"\nstate = [\"x\"]"),
                "missing field `visibility`",
            ),
            (
                "sensitive-typo",
                provides(&format!("{public}\nsensitve = true")),
                "unknown field `sensitve`",
            ),
            (
                "host-namespace",
                provides("capability = \"shell.notify@1\"\nvisibility = \"public\""),
                "host's `shell` namespace",
            ),
            (
                "config-key",
                provides(&format!("{public}\nstate = [\"config\"]")),
                "belongs to the host",
            ),
            (
                "wildcard",
                provides(&format!("{public}\nevents = [\"a.*\"]")),
                "invalid key `a.*`",
            ),
            (
                "key-twice",
                provides(&format!("{public}\ncommands = [\"x\", \"x\"]")),
                "`x` is listed twice",
            ),
            (
                "provides-twice",
                provides(&format!("{public}\n[[provides]]\n{public}")),
                "`a.b@1` is listed twice",
            ),
            (
                "setting-type",
                HELLO.replace("\"string\"", "\"colour\""),
                "unknown variant `colour`",
            ),
            (
                "setting-default",
                HELLO.replace("\"hi\"", "3"),
                "default: expected a string",
            ),
            (
                "select",
                HELLO.replace("\"string\"", "\"select\""),
                "a select needs options",
            ),
        ];
        for (name, manifest, expected) in cases {
            let err = error(name, &manifest);
            assert!(err.contains("plugins.hello: "), "{name}: {err}");
            assert!(err.contains("plugin.toml"), "{name}: {err}");
            assert!(err.contains(expected), "{name}: {err}");
        }
    }

    #[test]
    fn entry_must_be_an_executable_inside_the_package() {
        let shell = Shell::new("entry");
        shell.package("hello", HELLO);
        shell.executable("plugins/outside.sh");
        // A sibling whose name starts with the package's name.
        shell.executable("plugins/hello-evil/run");
        shell.write("plugins/hello/plain.txt", "");
        shell.executable("plugins/hello/bin/run");
        let link = |target: &str, name: &str| {
            std::os::unix::fs::symlink(target, shell.root.join("plugins/hello").join(name)).unwrap()
        };
        link("../outside.sh", "file-link");
        link("../hello-evil", "dir-link");
        link("bin/run", "inside-link");
        shell.manifest(ENABLE);

        let load = |entry: &str| {
            shell.write(
                "plugins/hello/plugin.toml",
                &HELLO.replace("hello.py", entry),
            );
            shell.load()
        };
        let absolute = shell.root.join("plugins/outside.sh");
        for (entry, expected) in [
            ("../outside.sh", "must stay inside"),
            ("bin/../../outside.sh", "must stay inside"),
            (absolute.to_str().unwrap(), "must stay inside"),
            ("file-link", "must stay inside"),
            ("dir-link/run", "must stay inside"),
            ("", "must not be empty"),
            ("nope", "No such file"),
            ("bin", "not a regular file"),
            ("plain.txt", "chmod +x"),
        ] {
            let err = load(entry).unwrap_err();
            assert!(err.contains("service.entry"), "{entry}: {err}");
            assert!(err.contains(expected), "{entry}: {err}");
        }
        let inside = load("inside-link").unwrap();
        assert_eq!(
            inside.plugins["hello"].entry,
            shell.root.join("plugins/hello/bin/run")
        );
    }

    #[test]
    fn duplicate_ids_are_rejected_unless_disabled() {
        let shell = Shell::new("duplicate");
        shell.package("hello", HELLO);
        shell.package("copy", HELLO);
        let both = format!("{ENABLE}[plugins.copy]\npackage = \"plugins/copy\"\n");
        shell.manifest(&both);
        let err = shell.load().unwrap_err();
        assert!(err.contains("`example/hello` is already used by"), "{err}");
        assert!(
            err.contains("plugins.copy") && err.contains("plugins.hello"),
            "{err}"
        );

        shell.manifest(&format!("{both}enabled = false\n"));
        assert_eq!(shell.load().unwrap().plugins.len(), 1);
    }

    #[test]
    fn alias_collisions_and_invalid_aliases_are_rejected() {
        let shell = Shell::new("alias");
        shell.package("hello", HELLO);
        shell.manifest(&format!("{ENABLE}{ENABLE}"));
        let err = shell.load().unwrap_err();
        assert!(err.contains("duplicate key"), "{err}");

        // Each of these would land on another plugin's `ext.<alias>.*` channels.
        for alias in ["hello.greeting", "Hello", "example/hello", "", "-x"] {
            shell.manifest(&format!(
                "[plugins.\"{alias}\"]\npackage = \"plugins/hello\"\n"
            ));
            let err = shell.load().unwrap_err();
            assert!(err.contains("invalid plugin name"), "{alias}: {err}");
        }
    }

    #[test]
    fn user_config_overrides_and_adds_packages() {
        let shell = Shell::new("user");
        shell.package("hello", HELLO);
        shell.manifest(&format!("{ENABLE}settings = {{ greeting = \"shell\" }}\n"));
        // Relative to the file that names it, like `css`.
        let user = "home/.config/test/plugins/mine";
        shell.write(
            &format!("{user}/plugin.toml"),
            &HELLO.replace("example/hello", "me/mine"),
        );
        shell.executable(&format!("{user}/hello.py"));
        shell.write(
            "home/.config/test/config.toml",
            "[plugins.hello]\nrestart_on_exit = false\nsettings = { greeting = \"user\" }\n\
             [plugins.mine]\npackage = \"plugins/mine\"\n",
        );
        let loaded = shell.load().unwrap();
        let hello = &loaded.plugins["hello"];
        assert!(!hello.restart_on_exit);
        assert_eq!(hello.package_dir, shell.root.join("plugins/hello"));
        assert_eq!(hello.settings.expose()["greeting"], json!("user"));
        let mine = &loaded.plugins["mine"];
        assert_eq!(mine.id, "me/mine");
        assert_eq!(mine.package_dir, shell.root.join(user));
        assert_eq!(mine.settings.expose()["greeting"], json!("hi"));
        assert_eq!(loaded.warnings.len(), 1, "{:?}", loaded.warnings);
        assert!(loaded.warnings[0].contains("`mine`"));
    }

    #[test]
    fn settings_follow_the_declared_types() {
        let shell = Shell::new("types");
        shell.package(
            "hello",
            &format!(
                "{HELLO}
[[setting]]
key = \"count\"
type = \"int\"
default = 5
min = 1
max = 9
[[setting]]
key = \"mode\"
type = \"select\"
options = [\"a\", \"b\"]
[[setting]]
key = \"on\"
type = \"bool\"
"
            ),
        );
        let load = |settings: &str| {
            shell.manifest(&format!("{ENABLE}settings = {{ {settings} }}\n"));
            shell.load()
        };
        let loaded = load("count = 9, mode = \"b\", on = true, typo = 1").unwrap();
        assert_eq!(
            Value::Object(loaded.plugins["hello"].settings.expose().clone()),
            json!({ "greeting": "hi", "count": 9, "mode": "b", "on": true })
        );
        assert_eq!(loaded.warnings.len(), 1);
        assert!(loaded.warnings[0].contains("plugins.hello.settings.typo"));

        for (settings, expected) in [
            (
                "count = 10",
                "count: expected an integer, at least 1, at most 9",
            ),
            ("count = 0", "count: expected an integer"),
            ("count = 5.0", "count: expected an integer"),
            ("mode = \"c\"", "mode: expected one of: a, b"),
            ("on = \"yes\"", "on: expected true or false"),
            ("greeting = [1]", "greeting: expected a string"),
        ] {
            let err = load(settings).unwrap_err();
            assert!(err.contains("plugins.hello: settings."), "{err}");
            assert!(err.contains(expected), "{settings}: {err}");
        }
    }

    #[test]
    fn unknown_manifest_keys_warn() {
        let shell = Shell::new("unknown");
        shell.package(
            "hello",
            &HELLO
                .replace("spec = 1", "spec = 1\noptinal = []")
                .replace("runtime =", "args = [1]\nruntime ="),
        );
        shell.manifest(ENABLE);
        let warnings = shell.load().unwrap().warnings;
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].contains("`optinal`"), "{warnings:?}");
        assert!(warnings[1].contains("`service.args`"), "{warnings:?}");
    }

    #[test]
    fn settings_stay_out_of_the_bus_and_debug_output() {
        let shell = Shell::new("private");
        shell.package("hello", HELLO);
        shell.manifest(&format!(
            "{ENABLE}[plugins.hello.settings]\ngreeting = \"{MARKER}\"\nundeclared = \"{MARKER}\"\n\
             [settings]\ntheme = \"dark\"\n"
        ));
        let loaded = shell.load().unwrap();
        // It did reach the plan.
        assert_eq!(
            loaded.plugins["hello"].settings.expose()["greeting"],
            json!(MARKER)
        );
        assert!(!format!("{loaded:?} {loaded:#?}").contains(MARKER));
        let serialized = serde_json::to_string(&loaded.config).unwrap();
        assert!(!serialized.contains(MARKER), "{serialized}");

        let mut broker = splinter_ipc::broker::Broker::new();
        let client = broker.connect();
        broker.subscribe(client, "config.*").unwrap();
        broker
            .publish(
                "config.settings",
                Value::Object(loaded.config.settings.clone()),
            )
            .unwrap();
        let sent = broker.drain_one().unwrap();
        assert_eq!(sent.envelope.payload, json!({ "theme": "dark" }));
    }

    #[test]
    fn settings_stay_out_of_diagnostics() {
        let shell = Shell::new("diagnostics");
        shell.package(
            "hello",
            &format!("{HELLO}[[setting]]\nkey = \"n\"\ntype = \"int\"\n"),
        );
        for body in [
            format!("settings = \"{MARKER}\""),
            format!("settings = [\"{MARKER}\"]"),
            format!("settings = {{ n = \"{MARKER}\" }}"),
            format!("settings = {{ greeting = [\"{MARKER}\"] }}"),
            format!("settings = {{ greeting = \"{MARKER}\", x = nan }}"),
            format!("settings = {{ greeting = \"{MARKER}\" \"{MARKER}\" }}"),
            format!("settings = {{ greeting = {MARKER} }}"),
            format!("settings = {{ greeting = \"{MARKER}\\q\" }}"),
            format!("settings = {{ greeting = \"{MARKER}\", greeting = \"{MARKER}\" }}"),
            format!("enabled = \"{MARKER}\""),
            format!("restart_on_exit = \"{MARKER}\""),
            format!("command = [\"run\", \"--token={MARKER}\"]"),
        ] {
            shell.manifest(&format!("{ENABLE}{body}\n"));
            let err = shell.load().unwrap_err();
            assert!(!err.contains(MARKER), "{body}: {err}");
        }
        shell.manifest(&format!("[plugins]\nhello = \"{MARKER}\"\n"));
        let err = shell.load().unwrap_err();
        assert!(!err.contains(MARKER), "{err}");
    }
}
