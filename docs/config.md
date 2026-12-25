# Shell manifest and config

A shell is a directory with `shell.toml`. The framework is the interpreter and owns no config
namespace. The manifest and the user config are both TOML (decided 2026-12-17, D-01): `serde_yaml`
is deprecated and `toml` is already in the crate list. There is no second file format; anything
more complex goes in the Lua layer. Keep the schema shallow, since nested TOML reads badly.

## `shell.toml`

```toml
app_id = "caelestia"          # required; [a-z0-9-]+; keys config dir, socket, layer namespace
name = "Caelestia"
version = "0.1.0"
ui = "dist/app.js"            # required; ES module bundle, relative to shell.toml
css = ["dist/app.css"]        # injected as <style> into every surface
fonts = ["dist/MaterialSymbolsRounded.ttf"]
lua = "shell.lua"
log_level = "info"            # debug | info | warn | error
renderer = "cpu"              # cpu | gpu

[surfaces.bar]                # the table key is the surface name, passed to start()
enabled = true                # false = never created; lets a user remove a surface
order = 0                     # creation order, lowest first; ties go by name
layer = "top"                 # background | bottom | top | overlay
anchor = ["left", "top", "bottom"]
width = 48                    # 0 = stretch along anchored axis
height = 0
exclusive_zone = 48
keyboard = "none"             # none | exclusive | on_demand
input = "full"                # full | none (passthrough); the UI can set rects at runtime
monitors = []                 # connector names; empty = all
singleton = false             # one instance total instead of one per monitor

[surfaces.launcher]
layer = "overlay"
anchor = ["top", "bottom", "left", "right"]
keyboard = "on_demand"
input = "none"
visible = false

[surfaces.lock]
kind = "lock"                 # layer (the default) | lock; see Lock surface

[plugins.sysload]             # the table key is the alias: one channel segment, ext.sysload.*
enabled = true                # false = never started; its package may be missing
package = "plugins/sysload"   # required; directory with a plugin.toml
restart_on_exit = true

[plugins.sysload.settings]    # private to the plugin; never in `config.settings`
interval = 5

[settings]                    # free-form, shell-owned; published to the UI as `config.settings`
bar_count = 20
favourite_apps = ["firefox", "foot"]
```

### Plugin packages

`package` names a directory with a `plugin.toml`. Like `css`, it is relative to the file that
sets it: `shell.toml` or the user's `config.toml`. Splinter merges the layers first, then reads
the package of every enabled plugin. The result is a checked launch plan, which the
[supervisor](plugins.md#supervision) runs. At startup a package that can't run is skipped with an
error in the log, and the shell starts without it. A reload is strict instead, see below.

The alias names the public channels, while the package id identifies the service. See
[package rules](plugins.md#package-and-identity). Two enabled plugins can't share an id.

The old `command`, `events`, `commands` and `subscribe` keys are errors, even on a disabled
plugin. To migrate, move the program into a package and declare its keys there.

```toml
id = "example/hello"               # required; <namespace>/<name> in [a-z0-9_-]
name = "Hello"
version = "1.0.0"
spec = 1                           # required; the only supported version
requires = []                      # capabilities it can't run without, like "system.exec@1"
optional = ["shell.notify@1"]

[service]                          # required
runtime = "exec"                   # the only supported runtime
entry = "hello.py"                 # executable file inside the package

[[provides]]                       # a key in no public capability is private
capability = "example.hello@1"
visibility = "public"              # required; public | private
sensitive = false
state = ["greeting"]
events = ["greeted"]
commands = ["greet"]

[[setting]]
key = "greeting"
type = "string"                    # string | bool | int | select | folder | glyph
default = "hi"

[[setting]]
key = "volume"
type = "int"
default = 5
min = 0
max = 10
```

This is a subset of the [SPP Draft 1.2 package](reference/spp/draft-1.2.md#package):

- **Entry.** The path is relative, has no `..`, and may not lead outside the package through a
  symlink. It needs its executable bit.
- **Capabilities** are checked for form only. Whether the host grants them is decided when the
  plugin connects. A package can't provide one under `bus`, `plugin`, `shell` or `system`, nor
  a key called `config`, which holds its private settings.
- **Settings.** The user's values go on top of the defaults and must match the declared type,
  `min`, `max` and `options`. A setting without either is absent. A value for a setting the
  package doesn't declare is dropped with a warning.
- **Accepted but unused:** `license`, `system_deps`, `service.interface`, `[ext.*]`, and any other
  key in `[[setting]]`, such as `visible_when`.
- **Unknown keys** are errors in `[[provides]]`, so a misspelled `sensitive` can't expose
  anything. At the top level and in `[service]` they are warnings.

Plugin settings stay out of `config.settings`, the bus, logs and error messages. Errors name the
setting and what was expected, not the value.

### Changes from zig-shell `shell.yaml`

| zig-shell                                   | Splinter                                                              | Why                                                         |
| ------------------------------------------- | --------------------------------------------------------------------- | ----------------------------------------------------------- |
| `entry: index.html` per shell and surface   | `ui` (JS module) + `css` + `fonts`                                    | No HTML or browser; the bundle mounts into a Blitz document |
| `anchor_left/right/top/bottom` bools        | `anchor = [...]`                                                      | Shorter, same meaning                                       |
| `transparent_surface`, `low_memory_webkit`  | dropped                                                               | Surfaces always have alpha; no WebKit                       |
| `passthrough_input`, `input_region_*`       | `input = "full" \| "none"` + runtime `shell.surface.set_input_region` | Static rects never matched animated UI                      |
| `bars_count`, `favourite_apps` at top level | `[settings]` table                                                    | Shell-specific data had leaked into the framework schema    |
| `surfaces` and `plugins` lists              | named tables, plus `enabled` and `order`                              | Users override one field without copying the list           |
| `binary` + `args`, nested `channels`        | `package`, with the entry and keys in its `plugin.toml`               | The package describes itself; the shell only picks it       |
| `min_core_version` in plugin config         | SPP spec and capability majors in Wave 2                              | Independent versioning                                       |
| —                                           | `renderer`, `visible`, `singleton`                                    | New                                                         |

## Layering

1. framework defaults (Rust `Default`)
2. `shell.toml`
3. user `$XDG_CONFIG_HOME/<app_id>/config.toml` (same schema minus identity fields, `ui` and `lua`)
4. the shell's Lua: manifest `lua`, if that file exists
5. the user's Lua: `$XDG_CONFIG_HOME/<app_id>/shell.lua`, if it exists (same rules as step 3)

Merge rules: tables merge by key, scalars by presence, arrays replace wholesale.

Surfaces and plugins are named tables, not arrays (decided 2026-12-17, D-06), so the same rules
cover them and a user file holds only the user's changes:

```toml
# ~/.config/caelestia/config.toml
[surfaces.bar]
width = 60                    # everything else still comes from shell.toml

[plugins.sysload]
enabled = false
```

- `shell.toml` belongs to the author and users never edit it, so a shell can update without
  touching user changes.
- A name the manifest doesn't have adds a surface or plugin. Log it, since it may be a typo.
- `enabled = false` removes one. `visible = false` only starts a surface hidden.
- Lua uses the same shape: `surfaces = { bar = { width = 60 } }`. Its layers go through the same
  checks as TOML: unknown fields and wrong types are errors that name the key, the file and, for
  `config()`, the line of the call. Details are under [Lua layers](#lua-layers).
- Tables have no order, in Lua especially. Surfaces are created by `order`, then by name. It
  matters when two surfaces reserve space on adjacent edges.
- Surface and plugin names are a public contract: renaming one breaks user overrides.

## Lua layers

Both Lua files run when both exist (decided with W2-06; it settles roadmap #14). The shell's own
runs first and the user's after it, each in a VM of its own, so neither can redefine the other's
globals. Each file's config is merged on top of the layers below it, the user's last, so a user
can always change what the shell's Lua set. A shell without either file has no Lua thread and no
VM. API and sandbox: [sdk.md](sdk.md#lua-shelllua).

- **Rules.** The user's Lua may not set identity fields, `ui` or `lua`, like their `config.toml`.
  The shell's may set what the manifest sets except `app_id` and `lua`.
- **What a file gives.** `return { ... }` or `config({ ... })`, the last call winning. A file
  that does both is an error, since one would be dropped silently. A file that does neither gives
  an empty layer: it may exist only for hooks (`subscribe`).
- **Lua values.** A key that is `nil` is absent, so the layer below keeps its value, while `false`
  and `0` are values. A float with a whole value is an integer (`120 / 2` is `60`), since Lua's `/`
  always gives a float. `nan`, `inf`, functions, coroutines, tables with a metatable, tables that
  contain themselves, lists with holes and strings that aren't UTF-8 are errors naming the key.
  An empty table is an empty list where the schema has a list (`css`, `fonts`, `anchor`,
  `monitors`) and a table everywhere else, `settings` included.
- **Paths** in a Lua layer (`css`, `fonts`, `package`, `ui`) are relative to the Lua file, whatever
  file `toml()` read them from.
- **`toml(path)`** reads a TOML file relative to the Lua file with the loader of `config.toml`, so
  the errors name the same file, line and column. It reads any regular file the user can read, up
  to 4 MiB.
- **Failure.** At startup a Lua file that fails is logged with its file and line and left out;
  the shell starts with the rest. If the layers don't fit together after the merge, the shell
  starts with the TOML layers alone. On reload any such error keeps the running config and publishes
  `config.error`, like a bad `config.toml`.
- **Time and memory.** All Lua files of one startup or reload may run for 2 s together, and each VM
  may use 64 MiB. A script past its time is stopped, wherever it is, including inside `pcall`, a
  coroutine or a metamethod (finalizers can't be set). A reload doesn't wait for Lua on the main
  thread: the loop goes on and the reload ends when the Lua thread answers. A callback that is running
  finishes first, which takes at most 1 s, and a `command` it waits for is cut short. Only at startup, with
  nothing on screen yet, does the shell wait, for at most 2 s. A long native function (a
  pathological `string.find` pattern) can't be interrupted: the reload fails after 4 s, or the
  startup goes on without Lua after 3 s, and that thread is abandoned with its subscriptions, burning one
  core until the call returns. The next reload starts a new thread.
- **Hooks.** What a file subscribes to counts from the moment its config is adopted, and ends when a
  later one is. If a reload fails, the running files keep their subscriptions and the new ones
  never begin. If the Lua files are gone, their thread and subscriptions end. `state.get` reads the live
  value on a reload but is always `nil` at startup, so config that depends on it can differ between
  the two. `command` raises while a file runs for its config. See [Lua and the bus](sdk.md#lua-and-the-bus).
- **Dev reload** (`SPLINTER_DEV=1`) watches only the bundle, CSS and fonts. It never re-reads any
  config file, `shell.lua` included. Use `ctl reload` for that.

## Popups

A surface opened with `shell.popup.open` ([services.md](services.md#popups)) is an ordinary table
with `visible = false`:

```toml
[surfaces.menu]
width = 200                   # used when the command gives no size
height = 300
keyboard = "on_demand"
visible = false               # required: true puts it on screen as a surface of its own
```

`layer`, `anchor`, `exclusive_zone`, `monitors`, `singleton` and `order` don't apply: a popup sits
where its parent is. `keyboard` works through the parent, which asks for the keyboard while the popup
is open and goes back to its own setting after:

| `keyboard`  | While the popup is open                                                                                |
| ----------- | ------------------------------------------------------------------------------------------------------ |
| `none`      | Keys go where they went before. Escape and text fields don't work in it                               |
| `on_demand` | The compositor decides when. On Hyprland: once the pointer is on the parent or the popup, which it is after a click on the parent. Opened from a key binding, it gets no keys until then |
| `exclusive` | At once, however it was opened, until it closes                                                       |

`on_demand` suits menus and most popouts, `exclusive` something to type in that a key binding opens.
On Hyprland the window that had the keyboard gets it back when the popup closes. With `on_demand`
the parent takes keyboard focus from it as soon as the pointer is there. A parent whose own mode is
stronger keeps that. Tested on Hyprland 0.57 only.

## Lock surface

`kind = "lock"` makes a table the lock screen. `session.lock` ([services.md](services.md#session-lock))
puts one instance on every output, and unlocking removes them. Outputs plugged in meanwhile get one
too.

```toml
[surfaces.lock]               # any name; start() gets it
kind = "lock"
```

- `enabled` is the only other key. The compositor decides the rest: a lock surface covers its output and
  gets the keyboard. So `order`, `layer`, `anchor`, `width`, `height`, `exclusive_zone`, `keyboard`,
  `input`, `monitors`, `singleton` and `visible` are config errors there, on a disabled table too. An
  ignored `monitors` would suggest that an output can be left out.
- Only one enabled table can have it. To replace the shell's lock screen, a user disables that table and
  adds one of their own.
- Without one, `session.lock` is refused: nothing could unlock the session.
- `shell.surface.*` commands don't find it, and it can't be a popup or a popup's parent.
- A reload while locked keeps the lock surfaces. A changed declaration applies to the next lock.

## Paths

| What                                    | Where                                                                   |
| --------------------------------------- | ----------------------------------------------------------------------- |
| installed shells                        | `$XDG_DATA_DIRS/splinter/shells/<app_id>/shell.toml`                    |
| user config                             | `$XDG_CONFIG_HOME/<app_id>/config.toml`, `shell.lua`                    |
| socket                                  | `$XDG_RUNTIME_DIR/<app_id>/ipc.sock`, fallback `/tmp/<app_id>/ipc.sock` |
| caches (images, lyrics)                 | `$XDG_CACHE_HOME/<app_id>/`                                             |
| plugin data                             | `$XDG_DATA_HOME/<app_id>/plugins/<id>/`                                 |
| plugin caches                           | `$XDG_CACHE_HOME/<app_id>/plugins/<id>/`                                |
| state (app launch counts, lyrics prefs) | `$XDG_STATE_HOME/<app_id>/`                                             |

## Reload

`SIGHUP` or `splinter-shell ctl reload` re-reads all layers and validates. Then:

- `[settings]` changed → publish `config.settings`.
- surfaces changed → recreate only the changed surfaces.
- plugins changed → start, stop, replace, or only give new settings, by the
  [plugin lifecycle](plugins.md#lifecycle). Everything that goes has stopped before anything
  starts. The reply doesn't wait for that. Packages are compared by their `plugin.toml` and `[plugins.*]` table, so an edited script alone isn't noticed:
  bump the package's `version`.
- invalid config or plugin package, including one that was skipped at startup → keep the running config, log the error, publish `config.error`.
