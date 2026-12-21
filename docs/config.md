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

[plugins.sysload]             # current parser, before W2-15
enabled = true                # false = never started
command = ["python3", "plugins/sysload.py"]
events = ["ext.sysload.load"]
commands = []
subscribe = ["hyprland.*"]
restart_on_exit = true

[settings]                    # free-form, shell-owned; published to the UI as `config.settings`
bar_count = 20
favourite_apps = ["firefox", "foot"]
```

### Plugin packages (Wave 2)

W2-15 replaces the pre-supervisor command and channel lists above with a package path.
This is the proposed target syntax. The current parser still requires `command`.

```toml
[plugins.hello]
enabled = true
package = "plugins/hello"    # directory relative to the shell
restart_on_exit = true
```

Keep named overrides and merge before validation. Disabled entries need no installed
package. Resolve the package's `plugin.toml` separately. The alias names public channels,
while the package id identifies the service. Keep plugin settings separate from the
shell's public `config.settings`. See [package rules](plugins.md#package-and-identity).

### Changes from zig-shell `shell.yaml`

| zig-shell                                   | Splinter                                                              | Why                                                         |
| ------------------------------------------- | --------------------------------------------------------------------- | ----------------------------------------------------------- |
| `entry: index.html` per shell and surface   | `ui` (JS module) + `css` + `fonts`                                    | No HTML or browser; the bundle mounts into a Blitz document |
| `anchor_left/right/top/bottom` bools        | `anchor = [...]`                                                      | Shorter, same meaning                                       |
| `transparent_surface`, `low_memory_webkit`  | dropped                                                               | Surfaces always have alpha; no WebKit                       |
| `passthrough_input`, `input_region_*`       | `input = "full" \| "none"` + runtime `shell.surface.set_input_region` | Static rects never matched animated UI                      |
| `bars_count`, `favourite_apps` at top level | `[settings]` table                                                    | Shell-specific data had leaked into the framework schema    |
| `surfaces` and `plugins` lists              | named tables, plus `enabled` and `order`                              | Users override one field without copying the list           |
| `binary` + `args`, nested `channels`        | `command = [...]`, flat `events`/`commands`                           | Flatter TOML                                                |
| `min_core_version` in plugin config         | SPP spec and capability majors in Wave 2                              | Independent versioning                                       |
| —                                           | `renderer`, `visible`, `singleton`                                    | New                                                         |

## Layering

1. framework defaults (Rust `Default`)
2. `shell.toml`
3. user `$XDG_CONFIG_HOME/<app_id>/config.toml` (same schema minus identity fields, `ui` and `lua`)
4. Lua: manifest `lua`, else `$XDG_CONFIG_HOME/<app_id>/shell.lua`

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
- Lua uses the same shape: `surfaces = { bar = { width = 60 } }`.
- Tables have no order, in Lua especially. Surfaces are created by `order`, then by name. It
  matters when two surfaces reserve space on adjacent edges.
- Surface and plugin names are a public contract: renaming one breaks user overrides.

## Paths

| What                                    | Where                                                                   |
| --------------------------------------- | ----------------------------------------------------------------------- |
| installed shells                        | `$XDG_DATA_DIRS/splinter/shells/<app_id>/shell.toml`                    |
| user config                             | `$XDG_CONFIG_HOME/<app_id>/config.toml`, `shell.lua`                    |
| socket                                  | `$XDG_RUNTIME_DIR/<app_id>/ipc.sock`, fallback `/tmp/<app_id>/ipc.sock` |
| caches (images, lyrics)                 | `$XDG_CACHE_HOME/<app_id>/`                                             |
| state (app launch counts, lyrics prefs) | `$XDG_STATE_HOME/<app_id>/`                                             |

## Reload

`SIGHUP` or `splinter-shell ctl reload` re-reads all layers and validates. Then:

- `[settings]` changed → publish `config.settings`.
- surfaces changed → recreate only the changed surfaces.
- plugins changed → compute a pure diff. Wave 2 applies the [plugin lifecycle](plugins.md#lifecycle).
- invalid config → keep the running config, log the error, publish `config.error`.
