# Services

One module per subsystem in `crates/splinter-services/src/<module>/`. Each module declares its
channels, owns its I/O, and degrades to `available: false` instead of failing the process.

**Payloads:** v1 payload shapes are the zig-shell ones, frozen in
[reference/zig-shell-ipc.md](reference/zig-shell-ipc.md). They are a
starting point, not a contract: improve a name or shape when there is a reason, and record the
change in the row.

**Casing:** every channel name, command name, payload field and fixed string value is snake_case
(`audio.set_volume`, `idle_inhibitor.state`, `bus_name`, `"pending_charge"`), decided 2026-12-17 (D-02). The generated TS types keep it: shell code follows
its own conventions, and snake_case marks data that belongs to the core. Where the zig-shell
reference uses another casing, convert it: the reference keeps the old names. Keys that a user or shell wrote, such as those in
`[settings]`, pass through unchanged. SDK functions are ordinary TypeScript and stay camelCase.

**Columns:** _Thread_: S = services (tokio), P = PipeWire, M = main (Wayland). _Crate_: from
[dependencies.md](dependencies.md); "hand" = hand-rolled on zbus or std. _Wave_: when it lands
([roadmap.md](roadmap.md)).

## Module contract

```text
declare  → channels (events) and commands, with Rust payload types (serde + TS export)
start    → spawn on its thread; get a ServiceCtx { publish, reply, on_first_subscriber, on_last_unsubscriber }
run      → turn subsystem noise into whole-state snapshots; publish only on change
stop     → on shutdown or last unsubscriber (polling services only)
```

- Publish whole snapshots, not diffs. Last-value cache makes late subscribers correct for free.
- Pure parsing and reducing lives in its own file with tests (`parse.rs`, `reducer.rs`), as in
  zig-shell. D-Bus, Wayland and PipeWire glue is not unit-tested.
- Polling services start on first subscriber and stop on last. Nothing polls at idle.
- Proxies for D-Bus are generated with `zbus-xmlgen` from live introspection.

## Window manager

| Module    | Events                                                                                | Commands                                         | Thread | Crate                          | Wave |
| --------- | ------------------------------------------------------------------------------------- | ------------------------------------------------ | ------ | ------------------------------ | ---- |
| hyprland  | `hyprland.workspaces`, `.active_workspace`, `.clients`, `.monitors`, `.active_window` | `hyprland.dispatch`                              | S      | hand (UnixStream + serde_json) | 1    |
| toplevels | `toplevels.list`                                                                      | `toplevels.activate`, `.close`, `.set_maximized` | M      | wayland-protocols-wlr          | 3    |

- Hyprland 0.55+ dispatch uses the Lua socket syntax (`hl.dsp.*`); see zig-shell
  `docs/hyprland-compat.md`. Keep `hyprland.dispatch` a raw string pass-through.
- `hyprland.focus` exists in the zig schema but has no handler. Drop it, or implement it as a
  dispatch helper.
- New, from Caelestia's `HyprExtras`/`HyprDevices`: `hyprland.keyboards` (layout, caps/num lock)
  and `hyprland.options`. Wave 3.
- niri later, through `niri-ipc`, behind the same `wm.*`-shaped data. Not designed yet.

## Shell runtime (main thread, owned by `splinter-ui`)

| Module   | Events                     | Commands                                                                                                                 | Wave |
| -------- | -------------------------- | ------------------------------------------------------------------------------------------------------------------------ | ---- |
| outputs  | `shell.monitors`           |                                                                                                                          | 0    |
| surfaces |                            | `shell.surface.set_exclusive_zone`, `.set_input_region`, `.claim_edge`, `.set_keyboard_mode` (new), `.set_visible` (new) | 0–2  |
| popups   |                            | `shell.popup.open`, `.close`, `.toggle` → reshaped by PORT-02                                                            | 2    |
| ui state | `ui.<key>` (shell-defined) | `ui.set`, `ui.toggle` (new)                                                                                              | 0    |

- `shell.popup.*` in zig opened a separate WebView by URL. In the port a popup is a named
  surface from `shell.toml`; the commands take the surface name and an anchor rect.

## Audio and media

| Module              | Events                                                 | Commands                                                         | Thread | Crate       | Wave |
| ------------------- | ------------------------------------------------------ | ---------------------------------------------------------------- | ------ | ----------- | ---- |
| audio               | `audio.sinks`, `.sources`, `.default`, `.sink.default` | `audio.set_volume`, `.set_mute`, `.set_default`                  | P      | pipewire    | 1    |
| audio streams (new) | `audio.streams`                                        | `audio.stream.set_volume`, `.set_mute`                           | P      | pipewire    | 3    |
| mpris               | `media.players`, `.active`                             | `media.play_pause`, `.next`, `.previous`, `.seek`, `.set_active` | S      | hand (zbus) | 1    |

- Per-app streams are new: Caelestia's `Audio.qml` exposes them, zig-shell never did.
- `audio.sink.default` duplicates data in `audio.sinks` + `audio.default`. Keep for v1; candidate
  to drop.

## Hardware and power

| Module         | Events                                           | Commands                                                           | Thread | Crate                                         | Wave |
| -------------- | ------------------------------------------------ | ------------------------------------------------------------------ | ------ | --------------------------------------------- | ---- |
| brightness     | `brightness.screen`, `.keyboard`                 | `brightness.set`                                                   | S      | sysfs + zbus_systemd (login1 `SetBrightness`) | 1    |
| power          | `power.battery`, `.profile`                      | `power.profile.set`                                                | S      | hand (UPower, power-profiles-daemon)          | 1    |
| sysstat        | `system.cpu`, `.memory`, `.disk`                 |                                                                    | S      | procfs                                        | 1    |
| sysstat, new   | `system.gpu`, `system.temps`, `system.net_usage` |                                                                    | S      | procfs, sysfs hwmon/drm                       | 3    |
| session (new)  | `session.sleep` (about to sleep / resumed)       | `session.poweroff`, `.reboot`, `.suspend`, `.hibernate`, `.logout` | S      | zbus_systemd login1                           | 2    |
| idle           | `idle.state`                                     |                                                                    | M      | wayland-protocols (ext-idle-notify)           | 3    |
| idle_inhibitor | `idle_inhibitor.state`                           | `idle_inhibitor.enable`, `.disable`, `.toggle`                     | M      | wayland-protocols (idle-inhibit)              | 3    |

- `brightness.set` gains an optional `device` and per-monitor DDC later (Caelestia
  `Brightness.qml`); not in the first port.
- `idle_inhibitor.*` and `isEnabled` were registered in zig but missing from its schema. Port with a
  schema entry; drop `isEnabled` (the event already says it).
- Battery warning levels are shell policy: the shell reads `power.battery`, no framework config.

## Connectivity

| Module         | Events                                   | Commands                                                                 | Thread | Crate                                             | Wave  |
| -------------- | ---------------------------------------- | ------------------------------------------------------------------------ | ------ | ------------------------------------------------- | ----- |
| network        | `network.state`, `.devices`, `.wifi.aps` | `network.scan`                                                           | S      | hand (NetworkManager proxies)                     | 1     |
| network, later |                                          | `network.connect`, `.disconnect`, `.forget`, `network.wifi.set_enabled`  | S      | nmrs (if on zbus 6) or proxies + SecretAgent      | later |
| bluetooth      | `bt.adapters`, `bt.devices`              | `bt.set_powered`, `.scan`, `.connect`, `.disconnect`, `.pair`, `.remove` | S      | hand (BlueZ ObjectManager)                        | 1     |
| vpn            |                                          |                                                                          | plugin | out of process (zig-shell `plugins/examples/vpn`) | later |

- Network starts read-only plus scan. Keep the state shape ready for connect (saved profiles,
  active connection per device).
- Pairing that needs a PIN needs a BlueZ agent; re-check bluer then.

## Desktop integration

| Module             | Events                               | Commands                                     | Thread       | Crate                                                  | Wave |
| ------------------ | ------------------------------------ | -------------------------------------------- | ------------ | ------------------------------------------------------ | ---- |
| notifications      | `notifications.posted`, `.closed`    | `notifications.invoke`, `.close`             | S            | hand (zbus `#[interface]` server)                      | 1    |
| notifications, new | `notifications.dnd`                  | `notifications.set_dnd`, `.clear`            | S            |                                                        | 2    |
| tray               | `tray.items`, `tray.menu`            | `tray.activate`, `.menu.open`, `.menu.click` | S            | system-tray                                            | 1    |
| apps               | `apps.list`                          | `apps.launch`                                | S + blocking | freedesktop-desktop-entry, freedesktop-icons, rusqlite | 3    |
| fs                 | `fs.changed`                         | `fs.list`, `.watch`, `.unwatch`              | S            | inotify                                                | 3    |
| image              | `image.ready`                        | `image.cache`, `.cache_path_for`             | blocking     | image + fast_image_resize                              | 3    |
| screencopy         | `screen.captured`, `.capture_failed` | `screen.capture`                             | M            | libwayshot                                             | 3    |

- `screen.*` was registered in zig but missing from its schema. Add it.
- Notifications: image hints arrive as raw pixmaps; hand them to the image cache and publish a
  file path, so payloads stay small.
- `apps.list` sort order: favourites (patterns from the shell), then launch frequency, then name.
  Favourite patterns come from the shell, not framework config.
- Icons: resolve names to file paths in the service, so the UI only sees paths.

## Auth and session

| Module       | Events                                                       | Commands                                               | Thread           | Crate                                 | Wave |
| ------------ | ------------------------------------------------------------ | ------------------------------------------------------ | ---------------- | ------------------------------------- | ---- |
| session lock | `session.state`                                              | `session.lock`, `.unlock`                              | M                | SCTK session_lock                     | 3    |
| auth (PAM)   | `auth.prompt`, `.result`                                     | `auth.begin`, `.respond`, `.cancel`                    | S + forked child | pam-client                            | 3    |
| polkit agent | `polkit.request`, `.prompt`, `.info`, `.error`, `.completed` | `polkit.respond`, `.cancel`                            | S                | zbus_polkit + own AuthenticationAgent | 3    |
| greetd       | `greetd.state`                                               | `greetd.authenticate`, `.respond`, `.start`, `.cancel` | S                | greetd_ipc                            | 3    |

- `polkit.*` was published in zig but missing from its schema. Add it.
- `session.unlock` only works after `auth.result { ok: true }` for the lock's conversation. The
  UI can't unlock on its own.
- Lock surfaces render with the same Blitz path as layer surfaces; text input (PORT-01) is a
  hard prerequisite.

## Out of the framework (shell-side)

From Caelestia's service map. These stay in the shell's TS, or become plugins:

- weather, wallpaper picking, colour scheme generation (Caelestia's `caelestia` CLI), toasts,
  calculator (qalculate as a plugin if wanted), time formatting, search/fuzzy matching.
- Shell TS has no network access: no `fetch`, no `http.get` (decided 2026-12-17, D-09). A plugin
  fetches and publishes on `ext.<name>.*`, and the UI subscribes or sends it commands. A shell can
  ship its plugins and declare them in `shell.toml`.

**Core or plugin?** The core takes what needs privileged or native access (Wayland, PipeWire, PAM,
D-Bus) and most shells want. Everything else, such as weather, status checks or web APIs, is a
plugin in any language. When in doubt, it's a plugin.

Moved out of the core by D-13 (2026-12-17): lyrics, screen recorder, game mode, visualizer and beat
detection. The message rate isn't a reason to keep one in: parsing 60 messages a second costs well
under 1% of a core. If measurements ever show a plugin is too slow, make it a normal service
module on the same bus; don't invent a second kind of plugin.

## Plugins

A plugin is any program that exchanges envelope v1 lines. Channels live under `ext.<name>.*`,
enforced by the broker, with cached replay on subscribe.

- **Started by Splinter** (listed in the config): one JSON line per message over stdin and stdout
  (decided 2026-12-17, D-09). No socket and no `identify`: the config already gives the name,
  channels and subscriptions. A shell script that prints lines is a complete plugin. stderr goes to
  the log; a stdout line that isn't a valid envelope is logged and ignored. Restart with backoff.
- **Started elsewhere** (a systemd service, a tool run by hand): the Unix socket, found through
  `SPLINTER_SOCKET` or the usual path, with the `identify` handshake from zig-shell
  `docs/plugin-protocol.md`.

Splinter tells a plugin when one of its channels gets its first subscriber and loses its last, so a
visualizer runs only while someone watches.

Plugin config access (`plugin.get_config`) is still planned, not built.
