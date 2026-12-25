# Feature coverage

Every Caelestia feature, and every zig-shell channel, is one of: **core** (a Splinter channel
exists), **shell** (the shell's own TypeScript on top of core channels), **plugin** (possible as an
SPP plugin), **later** (decided, not built) or **dropped**. Checked 2026-12-24 for W3-33
(Wave 3 exit: "every Caelestia feature is covered by the core or possible as a plugin", D-13).

Sources: the 18 files of `svelte-shell/reference/shell/services/`, `docs/reference/zig-shell-ipc.md`
checked against `zig-shell/src`, [services.md](services.md), [plugins.md](plugins.md),
[roadmap.md](roadmap.md) (D-13) and the W3 backlog. Anything neither covered nor decided is under
[Open](#open), with a recommendation.

`crates/splinter-ipc/tests/coverage.rs` reads this file:

- every channel in the **Channels or tool** cell of a `core` or `shell` row must be registered;
- every registered channel and command must appear in the cell of a `core` row, so this page can't
  go stale silently;
- a name in a `later` or `dropped` row must not be registered (when it lands, move the row);
- a `plugin` row names a tool or API in backticks and says `Reachable today` or `Missing`;
- every channel in `reference/zig-shell-ipc.md` is mentioned here.

Keep rows on one line, with no pipe character inside a cell, and channel names in backticks.

## What a plugin can reach today

Checked in `crates/splinter/src/plugins/` (not only in the docs):

- **Exec.** A plugin is an executable that the supervisor starts (`runtime = "exec"`) with the
  user's own OS authority. It can start any tool, open sockets, talk to D-Bus and read files by
  itself. `system.exec@1`, the host-side capability that launches programs for a plugin, does **not**
  exist.
- **Host capabilities.** The host implements `system.log@1` and nothing else (`SYSTEM_LOG` in
  `plugins/mod.rs`; the welcome message of a test says `{"system.log": 1}`). A package that requires
  `system.exec`, `system.http`, `system.fs`, `system.clipboard` or `shell.notify` is rejected.
- **No bus access.** `host_call` answers only `system.log.write`. A plugin cannot subscribe to a
  typed channel (`media.active`, `hyprland.options`) or send a command (`hyprland.dispatch`,
  `notifications.set_dnd`). It reads the system itself, and the shell reads the plugin.
- **What it publishes.** Public state `ext.<alias>.<key>`, transient events `ext-event.<alias>.<key>`
  and commands, all declared in `plugin.toml`. Retained state is never persisted. There is no signal
  that a subscriber came or left, so a plugin can't start work on demand (plugins.md: needs a
  negotiated Splinter extension).
- **Processes.** Each service leads a process group that is killed when the service ends. A helper
  that has to outlive it leaves the group with `setsid`. Re-adopting a helper after a crash is
  deferred in SPP 1.2 (needs durable storage).
- **Network.** The shell's TypeScript has none (D-09). A plugin can use any HTTP client.

## Caelestia services

| Feature | Source | Class | Channels or tool | Reason or reach |
| --- | --- | --- | --- | --- |
| Output and input device lists, default sink and source, volume and mute of each node | `Audio.qml`, zig `audio.setVolume`, `audio.setMute`, `audio.setDefault` | core | `audio.sinks`, `audio.sources`, `audio.default`, `audio.sink.default`, `audio.set_volume`, `audio.set_mute`, `audio.set_default` | `audio.sink.default` duplicates `audio.sinks` plus `audio.default` and is a candidate to drop. Node description is carried as `nick`. |
| Volume step, maximum volume, cycle to the next output | `Audio.qml`, IPC handler `audio` | shell | `audio.sinks`, `audio.set_default`, `audio.set_volume` | Policy over the core channels. The `cycleOutput` handler is shell logic, see Open 11 for calling it from outside. |
| Per-application streams: name, volume, mute | `Audio.qml` | core | `audio.streams`, `audio.stream.set_volume`, `audio.stream.set_mute` | `app_name`, `description` and `name` cover `getStreamName`. |
| Toasts when the default output or input changes | `Audio.qml` | shell | `audio.default` | Services.md: toasts are shell-side. |
| Audio visualizer (cava bars) | `Audio.qml` CavaProvider, zig `audio.bars` | plugin | `cava` | D-13. Reachable today: the plugin runs `cava` or captures PipeWire itself and emits `ext-event.<alias>.bars` (60 messages a second is under 1 percent of a core). Missing: a demand signal, so it runs for as long as the plugin is enabled (idle wakeups). Enable the plugin only while the shell needs it, see Open 8. |
| Beat detection (BPM) | `Audio.qml` BeatTracker, zig `audio.beat` | plugin | `aubio` | D-13. Reachable today: the plugin captures PipeWire and runs aubio itself. Missing: the same demand signal. |
| Screen brightness, keyboard backlight, set | `Brightness.qml` | core | `brightness.screen`, `brightness.keyboard`, `brightness.set` | Sysfs and logind. One device, see the next row. |
| Per-monitor brightness for external displays (DDC, Apple Studio Display), value strings like `+10%` | `Brightness.qml` | later | `ddcutil`, `asdbctl` | Roadmap Later (per-monitor DDC), `brightness.set` gains `device` then. Reachable today as a plugin: it runs `ddcutil` or `asdbctl` itself. Percent parsing is shell logic. |
| Brightness keys and `qs ipc` handler | `Brightness.qml` | shell | `brightness.set`, `ui.set` | See Open 11. |
| Colour scheme from `scheme.json`, light and dark mode, `caelestia scheme set` | `Colours.qml` | plugin | `caelestia` | Services.md names colour scheme generation as shell-side or plugin. The shell's TypeScript can neither start `caelestia` nor read `scheme.json`, so it has to be a plugin. Reachable today: it runs the CLI, watches the file with inotify, exports `ext.<alias>.scheme`. Palette maths and transparency layers are shell code. |
| Wallpaper luminance for the transparency maths | `Colours.qml` ImageAnalyser | plugin | `magick` | Nothing in the core reads pixels, see Open 9. Reachable today: the wallpaper plugin can compute it with its own image library or ImageMagick. |
| Hyprland layer rules for blur and `ignore_alpha` on the shell's namespace | `Colours.qml` | plugin | `hyprctl` | `hyprland.dispatch` sends only `dispatch EXPR`, not `eval`, `keyword` or `reload`, see Open 10. Reachable today: the plugin calls `hyprctl`. A static rule in the user's Hyprland config also works. |
| Game mode: disable animations, blur, gaps, shadows; restore with reload; toggle | `GameMode.qml`, zig `gameMode.state`, `gameMode.enable`, `gameMode.disable`, `gameMode.toggle` | plugin | `hyprctl` | D-13. Reachable today: the plugin calls `hyprctl` (keyword or eval, reload), reads `getoption`, listens on Hyprland's event socket for `configreloaded`, and shows its toast through `org.freedesktop.Notifications` with `notify-send`. Missing: bus access, so it can't use `hyprland.options` or `hyprland.dispatch`. |
| Screen recorder: start, stop, pause, elapsed time | `Recorder.qml`, zig `recorder.state`, `recorder.start`, `recorder.stop`, `recorder.togglePause` | plugin | `gpu-screen-recorder` | D-13. Reachable today: the plugin starts it (through `caelestia record` or directly) and checks `pidof` as Caelestia does. Missing: the recorder must leave the process group with `setsid`, and re-adopting it after a plugin crash is deferred in SPP 1.2, so the restarted plugin checks for a running capture before it publishes. |
| Compositor state: workspaces, active workspace, monitors, clients, active window | `Hypr.qml`, zig `hyprland.activeworkspace`, `hyprland.activewindow` | core | `hyprland.workspaces`, `hyprland.active_workspace`, `hyprland.monitors`, `hyprland.clients`, `hyprland.active_window` | Field gaps in Open 3. |
| Dispatch a compositor request, special-workspace cycling, `qs ipc` handler `hypr` | `Hypr.qml` | core | `hyprland.dispatch` | Cycling is shell logic over `hyprland.workspaces` and `hyprland.monitors`, but the monitor's special workspace is missing, see Open 3. |
| Keyboard layout, caps lock and num lock, layout short code from `base.lst` | `Hypr.qml` | core | `hyprland.keyboards` | `layout` and `active_layout_index` give the short code, so the XKB rules file is not needed. W3-29 refreshes the lock keys with its own runtime binds. |
| All Hyprland options (`animations:enabled`, gaps and so on) | `Hypr.qml` | core | `hyprland.options` | Read only. Applying options is the game mode plugin. |
| Compositor config reload signal (`configReloaded`) | `Hypr.qml` | shell | `hyprland.options` | Not an event of its own. `hyprland.options` and `hyprland.keyboards` are read again on a reload but publish only when they changed. A plugin listens on the event socket itself. |
| Caps, num and layout toasts | `Hypr.qml` | shell | `hyprland.keyboards` | Toasts are shell-side. |
| Idle inhibitor: enable, disable, toggle, since when | `IdleInhibitor.qml`, zig `idleInhibitor.state`, `idleInhibitor.enable`, `idleInhibitor.disable`, `idleInhibitor.toggle` | core | `idle_inhibitor.state`, `idle_inhibitor.enable`, `idle_inhibitor.disable`, `idle_inhibitor.toggle` | `enabled_since` is in the state. `isEnabled` is dropped (the state says it). |
| Network speed, totals and history for the dashboard | `NetworkUsage.qml` | core | `system.net_usage` | Rates are averaged since the previous sample. Totals are kernel counters since boot, so the shell subtracts the first value it saw. History buffer and byte formatting are shell code. |
| Wi-Fi networks: SSID, signal, security, BSSID, active, rescan | `Nmcli.qml` | core | `network.wifi.aps`, `network.scan` | Frequency and saved-profile flag are missing, see Open 6. |
| Network state, devices | `Nmcli.qml` | core | `network.state`, `network.devices` | Device details (address, gateway, DNS, MAC, speed) are missing, see Open 6. |
| Wi-Fi connect, disconnect, forget, radio on and off, Ethernet connect and disconnect | `Nmcli.qml`, zig `network.connect`, `network.disconnect` | later | `network.connect`, `network.disconnect`, `network.forget`, `network.wifi.set_enabled` | Roadmap Later. Reachable today as a plugin through `nmcli`, which would also need a polkit prompt or a password from the shell. |
| Static IPv4 editor for a connection | `Nmcli.qml` | plugin | `nmcli` | Not in the core or the roadmap. Reachable today: the plugin runs `nmcli connection modify`. Open 6 asks whether to keep it. |
| Notifications: receive, close, invoke an action, clear all | `Notifs.qml`, `NotifData.qml` | core | `notifications.posted`, `notifications.closed`, `notifications.invoke`, `notifications.close`, `notifications.clear` | Gaps in Open 5: urgency, resident, timestamps, body markup and persistence. |
| Do not disturb | `Notifs.qml` | core | `notifications.dnd`, `notifications.set_dnd` | The service keeps the flag only. The shell decides what to show. |
| Popup list, expiry timers, time-ago text, hiding popups in fullscreen or while the sidebar is open | `Notifs.qml`, `NotifData.qml` | shell | `notifications.posted`, `toplevels.list` | Shell state. Fullscreen per workspace is not exact, see Open 3. |
| Notification image cache (hash, save as PNG) | `NotifData.qml` | core | `image.cache`, `image.cache_path_for`, `image.ready` | The service already turns raw pixmaps into a file path. |
| Player list, active player, play pause, next, previous, seek, choose the player | `Players.qml`, zig `media.playpause`, `media.setActive` | core | `media.players`, `media.active`, `media.play_pause`, `media.next`, `media.previous`, `media.seek`, `media.set_active` | Missing: `stop`, `play`, `pause`, player identity, see Open 4. |
| Now-playing toast, default player and aliases from config | `Players.qml` | shell | `media.active` | Shell-side. |
| Lyrics: fetch, synced lines, offset, candidates | zig `lyrics.state`, `lyrics.candidates`, `lyrics.setOffset`, `lyrics.selectCandidate`, Caelestia `lyrics.cpp` | plugin | `lrclib.net` | D-13. Reachable today: the plugin calls the HTTP API itself (no network in the shell, D-09) and follows the player over MPRIS D-Bus itself. Missing: bus access, so it can't read `media.active` and watches MPRIS a second time. |
| Screens list and per-screen enabled flag | `Screens.qml` | core | `shell.monitors` | Per-screen config is `[surfaces]` tables merged by key (D-06). |
| Clock: seconds precision, 12 and 24 hour text | `Time.qml` | shell | | JavaScript `Date` and the host timers. Services.md lists time formatting as shell-side. |
| Per-screen drawer visibility, focused-monitor lookup | `Visibilities.qml` | core | `ui.*`, `ui.set`, `ui.toggle` | Cross-surface UI state is `ui.*` (D-08). |
| VPN: connect, disconnect, status for WireGuard, Tailscale, NetBird, WARP | `VPN.qml` | later | `wg-quick`, `tailscale`, `netbird`, `warp-cli` | Roadmap Later, out of process (zig-shell `plugins/examples/vpn`). Reachable today as a plugin: it runs those tools and `ip link`, and `pkexec` goes through the core polkit agent. |
| Wallpaper list, search and category | `Wallpapers.qml` | core | `fs.list`, `fs.watch`, `fs.unwatch`, `fs.changed`, `image.cache`, `image.ready` | `fs.list` has `recursive` and an image filter. Fuzzy matching is shell code (services.md). |
| Current wallpaper, set, random, colour preview | `Wallpapers.qml` | plugin | `caelestia` | Services.md: wallpaper picking is shell-side or a plugin. The shell can't start `caelestia` or read `path.txt`, so a plugin does both. Reachable today: it runs the CLI, watches the file and exports `ext.<alias>.current`. Same plugin as the colour scheme. |
| Weather: location, forecast, sunrise, units | `Weather.qml` | plugin | `api.open-meteo.com` | Services.md and D-09. Reachable today: the plugin calls Open-Meteo, Nominatim and ipinfo itself and exports public state. Its settings are plugin settings, not the shell's `[settings]`. |

## Core services without a Caelestia service file

Caelestia uses these in `modules/`, or zig-shell had them. The registry is the source of truth.

| Feature | Source | Class | Channels or tool | Reason or reach |
| --- | --- | --- | --- | --- |
| Shell runtime: monitors, surfaces, exclusive zone, input region, edge claim, keyboard mode, visibility | zig `shell.monitors`, `shell.surface.setExclusiveZone`, `shell.surface.claimEdge`, `shell.surface.setInputRegion` | core | `shell.surface.set_exclusive_zone`, `shell.surface.set_input_region`, `shell.surface.claim_edge`, `shell.surface.set_keyboard_mode`, `shell.surface.set_visible` | `shell.monitors` is in the previous table. Names converted to snake_case. |
| Popups next to an anchor | zig `shell.popup.open`, `shell.popup.close`, `shell.popup.toggle` | core | `shell.popup`, `shell.popup.open`, `shell.popup.close`, `shell.popup.toggle`, `shell.popup.resize` | Changed on purpose: an `xdg_popup` from a `shell.toml` surface instead of a URL (D-10). |
| Shell state: settings, config errors, reload, dev reload | Splinter | core | `config.settings`, `config.error`, `shell.reload`, `dev.changed` | New. |
| Plugin bus: resolve a key, dropped-event notice | SPP | core | `plugins.resolve`, `bus.dropped` | New, see plugins.md. |
| Tray: items, menu, activate, menu click | zig `tray.items`, `tray.menu`, `tray.activate`, `tray.menu.open`, `tray.menu.click` | core | `tray.items`, `tray.menu`, `tray.activate`, `tray.menu.open`, `tray.menu.click` | |
| CPU load, memory, disk | zig `system.cpu`, `system.memory`, `system.disk` | core | `system.cpu`, `system.memory`, `system.disk` | Gaps: CPU model name (Open 1), only `/` as disk (Open 2). |
| GPU and temperatures | Caelestia `Gpu`, `Cpu` temperature | core | `system.gpu`, `system.temps` | New. The CPU temperature is the sensor with chip `k10temp` or `coretemp`, picked by the shell. |
| Battery, power profile | zig `power.battery`, `power.profile`, `power.profile.set` | core | `power.battery`, `power.profile`, `power.profile.set` | |
| Sleep notice and session actions | Caelestia session menu | core | `session.sleep`, `session.poweroff`, `session.reboot`, `session.suspend`, `session.hibernate`, `session.logout` | New. |
| Bluetooth adapters and devices, power, scan, connect, disconnect, remove | zig `bt.adapters`, `bt.devices`, `bt.setPowered`, `bt.scan`, `bt.connect`, `bt.disconnect`, `bt.remove` | core | `bt.adapters`, `bt.devices`, `bt.set_powered`, `bt.scan`, `bt.connect`, `bt.disconnect`, `bt.remove` | |
| Bluetooth pairing without a PIN | zig `bt.pair` | core | `bt.pair` | The command exists. A device that asks for a PIN needs the agent in the next row. |
| Bluetooth pairing agent (PIN and confirmation) | services.md | later | `bluetoothctl` | Roadmap Later. A plugin can register a BlueZ agent itself today, but it would have no way to ask the user (no `shell.*` capability), so it is not a workaround. |
| Windows list and control | zig `toplevels.list`, `toplevels.activate`, `toplevels.close`, `toplevels.setMaximized` | core | `toplevels.list`, `toplevels.activate`, `toplevels.close`, `toplevels.set_maximized` | |
| Idle state | zig `idle.state` | core | `idle.state` | |
| Screen capture | zig `screen.capture`, `screen.captured`, `screen.captureFailed` | core | `screen.capture`, `screen.captured`, `screen.capture_failed` | In zig source but missing from its reference. |
| Session lock | zig `session.state`, `session.lock`, `session.unlock` | core | `session.state`, `session.lock`, `session.unlock` | |
| PAM authentication | zig `auth.prompt`, `auth.result`, `auth.begin`, `auth.respond`, `auth.cancel` | core | `auth.prompt`, `auth.result`, `auth.begin`, `auth.respond`, `auth.cancel` | |
| Polkit agent | zig `polkit.request`, `polkit.prompt`, `polkit.info`, `polkit.error`, `polkit.completed`, `polkit.respond`, `polkit.cancel` | core | `polkit.request`, `polkit.prompt`, `polkit.info`, `polkit.error`, `polkit.completed`, `polkit.respond`, `polkit.cancel` | In zig source but missing from its reference. |
| greetd login | zig `greetd.state`, `greetd.authenticate`, `greetd.respond`, `greetd.start`, `greetd.cancel` | core | `greetd.state`, `greetd.authenticate`, `greetd.respond`, `greetd.start`, `greetd.cancel` | |
| Applications list and launch | zig `apps.list`, `apps.launch` | core | `apps.list`, `apps.launch` | |

## Decided out of the core

| Feature | Source | Class | Channels or tool | Reason or reach |
| --- | --- | --- | --- | --- |
| `hyprland.focus` | zig `hyprland.focus` | dropped | `hyprland.focus` | Never had a handler in zig. Dropped by Yago, 2026-12-24: `hyprland.dispatch` covers it. |
| `idleInhibitor.isEnabled` | zig `idleInhibitor.isEnabled` | dropped | | Services.md: the state event already says it. |
| Zig channel names in camelCase | zig reference | dropped | | Converted to snake_case (D-02): `hyprland.activeworkspace` is `hyprland.active_workspace`, `hyprland.activewindow` is `hyprland.active_window`, `media.playpause` is `media.play_pause`, `media.setActive` is `media.set_active`, `audio.setVolume` is `audio.set_volume`, `image.cachePathFor` is `image.cache_path_for`. Reference-only names are not registered. |
| Lyrics, recorder, game mode, visualizer, beat detection as core services | zig `lyrics.state`, `recorder.state`, `gameMode.state`, `audio.bars`, `audio.beat` | dropped | | Moved out by D-13, see the plugin rows above. |

## Open

Neither covered by a channel or a plugin, nor decided anywhere. Most important first. None of these
adds a channel in this task.

| # | Gap | Evidence | Recommendation |
| --- | --- | --- | --- |
| 1 | `system.cpu` has no CPU model name. | The dashboard and lock screen show `Cpu.name` (from `/proc/cpuinfo`, `model name`). The payload is frozen at `percent`. | Add a small static channel for it (`system.info` with the model name) in a follow-up task. Until then a plugin that reads `/proc/cpuinfo` works, but that is a lot of machinery for one string. |
| 2 | `system.disk` reports only `/`. | `sysstat/mod.rs`: `MOUNTPOINT = "/"`. Caelestia lists every disk and picks a primary one. | Decide: add a `system.disks` list channel, or accept one disk. Recommend the list, since the data is the same `statvfs`. |
| 3 | Hyprland payloads lack fields that `Hypr.qml` and `NotifData.qml` use. | `hyprland.monitors` has no special workspace name (special-workspace cycling reads `specialWorkspace.name`). `hyprland.clients` has no `fullscreen` state, and `toplevels.list` has a `fullscreen` flag but no workspace, so "a window is fullscreen on the focused workspace" (notification popups) can't be answered exactly. | Add `special_workspace` to `hyprland.monitors` and `fullscreen` to `hyprland.clients` (additive, services.md allows improving a shape and recording it). |
| 4 | `media.*` is thinner than `Players.qml`. | No `stop`, `play` or `pause` commands (only `media.play_pause`), no player `identity` (aliases and the default player match on it, the bus name is not the same), no capability flags, and no source URL for the YouTube art fallback. | Add `media.stop`, `media.play`, `media.pause` and an `identity` field. Leave capability flags and the art fallback to the shell. |
| 5 | `notifications.posted` lacks urgency, resident, has-action-icons and a timestamp. The server also doesn't advertise `body-markup`, `body-hyperlinks`, `body-images` or `persistence`. | `notifications/server.rs`: `CAPABILITIES = ["actions", "body", "icon-static"]`. A critical notification is sent as `expire_timeout_ms: 0`. Caelestia also saves its list to `notifs.json` so it survives a restart, and a shell has nothing to write files with. | Add `urgency` and `resident`. Keep markup unadvertised until Blitz renders it. History across restarts: a plugin that stores it, or accept the loss. Needs Yago's call. |
| 6 | `network.*` lacks what `Nmcli.qml` shows. | No access point frequency, no "saved profile" flag, no Wi-Fi radio state (`wifiEnabled`), no active connection name, no per-device address, gateway, DNS, subnet, MAC or link speed, and no IPv4 editor. | Add the read-only fields before the Later connect work, since the same NetworkManager objects are read anyway. IPv4 editing: keep as the `nmcli` plugin or drop it. Needs Yago's call. |
| 7 | Plugins have no host capability but `system.log@1`. | See the section above. A plugin can't reach the typed bus, show a toast (`shell.notify`), or ask the host to start a program. | Fine for the decided plugins, which only need the OS. Per the SPP rule that a capability needs two users, add none until a second plugin asks. Recorded in [write a plugin](guide/plugin-protocol.md#8-limits). |
| 8 | The visualizer and beat plugins can't start on demand. | Plugins.md: a demand signal needs a negotiated Splinter extension. | Until then they run for as long as they are enabled in the config, which costs idle wakeups. A shell that can't accept that leaves them off. Build the extension if it matters. |
| 9 | Nothing reads image pixels. | `Colours.qml` uses the wallpaper's luminance. `image.cache` only resizes and reports width and height. | Let the wallpaper plugin compute it and export it. No core change. |
| 10 | Raw Hyprland messages (`eval`, `keyword`, `reload`) are not available to the shell. | `hyprland/socket.rs`: `dispatch` always sends `dispatch EXPR`. Used by game mode and the layer rules. | Plugins do it with `hyprctl`. No core change unless a shell without plugins needs it. |
| 11 | Calling shell logic from outside, and global shortcuts. | Caelestia has `qs ipc call` handlers (`cycleOutput`, `brightness set +10%`, `toggleDnd`) and `CustomShortcut` bindings. The core has `splinter-shell ctl cmd` for core commands, and no channel for a shell's own actions. | Written up in [extension recipes, recipe 4](guide/extension-recipes.md#recipe-4-start-the-shells-logic-from-outside): bind keys in the compositor to `splinter-shell ctl cmd`, either a core command directly or `ui.toggle` and `ui.set` on a `ui.*` key that `shell.lua` or the shell's TypeScript reacts to. It has no answer for the caller, equal values are not events, a new subscriber gets the last value, and there are no global shortcuts, all listed there. |
