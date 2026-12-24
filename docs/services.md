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
- Ephemeral events are the exception: they aren't cached. If shells need the current notifications,
  that is a state channel of its own.
- Pure parsing and reducing lives in its own file with tests (`parse.rs`, `reducer.rs`), as in
  zig-shell. D-Bus, Wayland and PipeWire glue is not unit-tested.
- Polling services start on first subscriber and stop on last. Nothing polls at idle.
- Proxies for D-Bus are generated with `zbus-xmlgen` from live introspection.

## Window manager

| Module    | Events                                                                                | Commands                                         | Thread | Crate                          | Wave |
| --------- | ------------------------------------------------------------------------------------- | ------------------------------------------------ | ------ | ------------------------------ | ---- |
| hyprland  | `hyprland.workspaces`, `.active_workspace`, `.clients`, `.monitors`, `.active_window`, `.keyboards`, `.options` | `hyprland.dispatch`                              | S      | hand (UnixStream + serde_json) | 1, 3 |
| toplevels | `toplevels.list`                                                                      | `toplevels.activate`, `.close`, `.set_maximized` | M      | wayland-protocols-wlr          | 3    |

- Hyprland 0.55+ dispatch uses the Lua socket syntax (`hl.dsp.*`); see zig-shell
  `docs/hyprland-compat.md`. Keep `hyprland.dispatch` a raw string pass-through.
- `hyprland.focus` was in the zig schema but never had a handler. Dropped (Yago, 2026-12-24):
  `hyprland.dispatch` covers it.
- New, from Caelestia's `HyprExtras`/`HyprDevices`: `hyprland.keyboards` (layout, caps/num lock)
  and `hyprland.options`. Wave 3. Hyprland has no lock-key event, so the service
  reads `caps_lock` and `num_lock` again when it learns a lock key was used (how is W3-29's call),
  on a layout change and on config reload; a change made another way can be missed until the next
  refresh. `hyprland.options` is every option Hyprland reports (one `j/descriptions` request, read
  on connect and on config reload); vectors and `general:gaps_in` are space-separated text.
- niri later, through `niri-ipc`, behind the same `wm.*`-shaped data. Not designed yet.

## Shell runtime (main thread, owned by `splinter-ui`)

| Module   | Events                     | Commands                                                                                                                 | Wave |
| -------- | -------------------------- | ------------------------------------------------------------------------------------------------------------------------ | ---- |
| outputs  | `shell.monitors`           |                                                                                                                          | 0    |
| surfaces |                            | `shell.surface.set_exclusive_zone`, `.set_input_region`, `.claim_edge`, `.set_keyboard_mode` (new), `.set_visible` (new) | 0–2  |
| popups   | `shell.popup` (new)        | `shell.popup.open`, `.close`, `.toggle`, `.resize` → an `xdg_popup` next to an anchor (D-10)                                          | 2    |
| ui state | `ui.<key>` (shell-defined) | `ui.set`, `ui.toggle` (new)                                                                                              | 0    |

### Popups

A popup is a surface from `shell.toml` that opens next to something on another surface: a tray menu,
a bar popout. (In zig-shell, `shell.popup.*` opened a separate WebView by URL.) Its table sets
`visible = false`; its page starts on open and is dropped on close. One popup is open at a time.

`shell.popup.open` and `shell.popup.toggle` take:

| Argument          | Default                        | Meaning                                                                       |
| ----------------- | ------------------------------ | ----------------------------------------------------------------------------- |
| `name`            | required                       | The popup's surface name                                                      |
| `parent`          | required                       | The surface it opens from. It has to be on screen, and not be a popup         |
| `monitor`         | see below                      | Which instance of the parent                                                  |
| `anchor`          | required                       | `{x, y, w, h}` in the parent's coordinates, whole pixels. Cut to the parent    |
| `edge`            | `"bottom"`                     | Side of the anchor. Flips when only the other side has room, then slides      |
| `gap`             | 0                              | Pixels between the anchor and the popup                                       |
| `width`, `height` | the size in `shell.toml`       | Pixels, 1 to 16384                                                            |
| `dismiss`         | `true`                         | A press outside closes it                                                     |
| `data`            | `null`                         | Any JSON for the popup's page, such as what to show. Splinter only passes it on |

Without `monitor` it is the parent the popup is already open on, or else the parent's first instance
on screen.

- **`open`** replies `{ "ok": true }`. If the popup is open on the same parent it moves, and its page
  stays. On another parent, or with another `name` or `dismiss`, the old one closes and a new page
  starts.
- **`toggle`** replies `{ "open": bool }`. It closes the popup if `name`, `parent`, `monitor`,
  `anchor` and `data` are those of the open one. Otherwise it does what `open` does.
- **`close`** takes an optional `name` and replies `{ "ok": bool }`, `false` when that popup wasn't
  open.
- **`resize`** takes `name`, `width` and `height` and replies `{ "ok": bool }`: `true` when it
  resized that popup, `false` when it isn't open. Everything else about it stays, `data` included.
  A page that has measured its content uses this rather than sending the state back with
  `open`: a request that arrives after the popup closed or its content changed can't reopen it or
  change its content.
- **Errors.** A surface that doesn't exist or isn't on screen, a size out of range and a compositor
  without `xdg_wm_base` are command errors. A popup that was open stays open when the arguments are
  wrong.
- **`shell.popup`** is `{ "open": null }` or `{ "open": { …every argument, filled in } }`. It changes
  whenever a popup opens, moves or closes, whoever caused it, and before the command's reply. A page
  that has measured its content asks for a new size with `resize`. (Sending the state back with
  `open({ ...state.open, width, height })` also works, but see the note on `resize`.)

It closes on its own when the user presses outside, when its parent is hidden, removed, recreated by
a config reload, stopped after too many crashes or loses its output, and when the compositor
dismisses it. A dev reload rebuilds both pages and leaves it open.

- **A press on one of the shell's own surfaces doesn't close it**: the shell gets that press and
  decides. So a press on the icon it opened from can toggle it, and one on another icon moves it.
  This needs a parent that reserves space (`exclusive_zone`). Otherwise the surface that catches
  presses covers the parent too, and any press there only closes the popup.
- **Keyboard**: the popup table's `keyboard`, see [config.md](config.md#popups).
- **Submenus**: draw them in the same popup and ask for a larger size. A popup can't be the parent of
  another.

## Audio and media

| Module              | Events                                                 | Commands                                                         | Thread | Crate       | Wave |
| ------------------- | ------------------------------------------------------ | ---------------------------------------------------------------- | ------ | ----------- | ---- |
| audio               | `audio.sinks`, `.sources`, `.default`, `.sink.default` | `audio.set_volume`, `.set_mute`, `.set_default`                  | P      | pipewire    | 1    |
| audio streams (new) | `audio.streams`                                        | `audio.stream.set_volume`, `.set_mute`                           | P      | pipewire    | 3    |
| mpris               | `media.players`, `.active`                             | `media.play_pause`, `.next`, `.previous`, `.seek`, `.set_active` | S      | hand (zbus) | 1    |

- Per-app streams are new: Caelestia's `Audio.qml` exposes them, zig-shell never did.
- `audio.streams` lists playback and capture streams with a `kind`, keyed by PipeWire node id;
  `target_id` points at the node in `audio.sinks` or `audio.sources`.
- `audio.sink.default` duplicates data in `audio.sinks` + `audio.default`. Keep for v1; candidate
  to drop.

## Hardware and power

| Module         | Events                                           | Commands                                                           | Thread | Crate                                         | Wave |
| -------------- | ------------------------------------------------ | ------------------------------------------------------------------ | ------ | --------------------------------------------- | ---- |
| brightness     | `brightness.screen`, `.keyboard`                 | `brightness.set`                                                   | S      | sysfs + zbus_systemd (login1 `SetBrightness`) | 1    |
| power          | `power.battery`, `.profile`                      | `power.profile.set`                                                | S      | hand (UPower, power-profiles-daemon)          | 1    |
| sysstat        | `system.cpu`, `.memory`, `.disk`                 |                                                                    | S      | procfs                                        | 1    |
| sysstat-gpu, -temps, -net (new) | `system.gpu`, `system.temps`, `system.net_usage` |                                                                    | S      | procfs, sysfs hwmon/drm/class/net             | 3    |
| session (new)  | `session.sleep` (about to sleep / resumed)       | `session.poweroff`, `.reboot`, `.suspend`, `.hibernate`, `.logout` | S      | zbus_systemd login1                           | 2    |
| idle           | `idle.state`                                     |                                                                    | M      | wayland-protocols (ext-idle-notify)           | 3    |
| idle_inhibitor | `idle_inhibitor.state`                           | `idle_inhibitor.enable`, `.disable`, `.toggle`                     | M      | wayland-protocols (idle-inhibit)              | 3    |

- `sysstat` (CPU, memory, disk) and the three new channels are four services. A service watches
  all its channels together, so one service for all would sample GPUs and sensors for a shell that
  only draws a CPU graph (and the reverse), and a read that stalls on a sleeping GPU or drive
  would hold up the rest. Each of `sysstat-gpu`, `sysstat-temps` and `sysstat-net` samples only
  while its own channel is watched.
- `system.gpu` lists every GPU with a `primary` flag; figures a driver lacks are null. `system.temps`
  lists hwmon sensors (chip, label, index, celsius, critical_celsius); both carry the parent
  `device` name to link a GPU to its sensors. `system.net_usage` carries rates (averaged since the
  previous sample) plus kernel counters as totals (no persistence). Only interfaces with a sysfs
  `device` link are listed, which leaves out loopback and every software interface (bridges,
  veth, tun/tap, WireGuard, bonds), so VPN traffic isn't counted twice; USB tethering is
  included. The first snapshot comes after the second sample.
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

- `screen.*` was registered in zig but missing from its schema. Added, with two things zig didn't
  have: an optional `region` for `screen.capture`, and a `reason` on `screen.capture_failed`.
- `screen.capture` details. Without `path` the file goes to
  `$XDG_RUNTIME_DIR/splinter/captures/capture-<ms>-<id>.png`, which is RAM: the caller deletes it.
  A given `path` is absolute or starts with `~/`. An existing file is never overwritten (the capture
  fails). Files are 0600, written whole or not at all. At most two captures run at once; a third
  gets `ok: false`. A capture that gets no frame within 15 s (output off, compositor stuck)
  ends with `screen.capture_failed`; its thread is left to end by itself and, with two such stuck,
  new captures are refused until they do.
- Notifications: image hints arrive as raw pixmaps; hand them to the image cache and publish a
  file path, so payloads stay small.
- `apps.list` sort order: favourites (patterns from the shell), then launch frequency, then name.
  Favourite patterns come from the shell, not framework config.
- Icons: resolve names to file paths in the service, so the UI only sees paths.

## Auth and session

| Module       | Events                                                       | Commands                                               | Thread           | Crate                                 | Wave |
| ------------ | ------------------------------------------------------------ | ------------------------------------------------------ | ---------------- | ------------------------------------- | ---- |
| session lock | `session.state`                                              | `session.lock`, `.unlock`                              | M                | SCTK session_lock                     | 3    |
| auth (PAM)   | `auth.prompt`, `.result`                                     | `auth.begin`, `.respond`, `.cancel`                    | S + helper process | pam-sys                             | 3    |
| polkit agent | `polkit.request`, `.prompt`, `.info`, `.error`, `.completed` | `polkit.respond`, `.cancel`                            | S                | zbus_polkit + own AuthenticationAgent | 3    |
| greetd       | `greetd.state`                                               | `greetd.authenticate`, `.respond`, `.start`, `.cancel` | S                | greetd_ipc                            | 3    |

- `polkit.*` was published in zig but missing from its schema. Add it.
- The shell is the session's polkit agent only while `polkit.request` and `polkit.prompt` both have a
  subscriber, so a shell without a dialog leaves the place to another agent. If another agent is
  registered, it tries again when polkitd reports a change. Not every agent does: noctalia, once
  refused, registers again only when its config reloads or it restarts. If it was refused while the
  shell was the agent, the session has **no agent** after the shell has left.
- `identities[0]` of `polkit.request` is whose password is asked: the current user if they may
  approve, otherwise the first user polkit names (often root). A dialog should show it.
- **Ending an open prompt counts as a wrong password** where polkit starts its helper through the
  socket (as polkit 128 does if the distribution enables it) and PAM uses `pam_faillock`. That goes
  for `polkit.cancel`, for polkitd's own cancellation (Ctrl+C on `pkexec`), for ten seconds without a
  subscriber, and for stopping the shell. **Three within 15 minutes lock the account by default,
  `sudo` and the login included.** Every agent built on libpolkit-agent has the same problem. A dialog should
  therefore send `polkit.cancel` only when the user asks for it, never on its own, on a timer or when
  it unloads, and may warn that cancelling counts as an attempt.
- An open prompt has no time limit. polkitd cancels it when the program that asked goes away. Only a
  helper that isn't waiting for the user, before its first question or after an answer, is
  given up after five minutes, and all open requests with it.
- After a page reload the service publishes open `polkit.request`s and the open `polkit.prompt` again:
  a page must treat a `request_id` it knows as the same request. It does so only if the channels had
  no subscriber for a moment, so only one page should subscribe to them. Without a subscriber for ten
  seconds, requests are cancelled; those that wait behind another one cost no attempt.
- `polkit.completed { ok }` is for showing. polkitd decides by what its own helper reports.
- The session unlocks by itself when PAM accepts the user. The UI can't unlock on its own; see
  [Session lock](#session-lock).
- `auth.*` always asks about the user the shell runs as, with the PAM service `login`; `auth.begin`
  refuses any other `service` or `user`. A page should begin when the user starts typing: a
  conversation in which nothing happens for five minutes ends with `timed out`. The lock takes its
  proof from `auth::service_reporting`, not from the bus.
- Lock surfaces render with the same Blitz path as layer surfaces; text input (PORT-01) is a
  hard prerequisite.

### Session lock

The shell declares its lock screen as a [surface with `kind = "lock"`](config.md#lock-surface).

- `session.lock` replies once the compositor has answered: `ok: true` when the session is locked,
  `ok: false` when it refused, for example because another program holds the lock, or when the shell
  has no lock surface. If we hold the lock already, it replies `ok: true` at once. Hyprland confirms
  once every output shows a lock frame, or after 5 s at the latest. It takes those 5 s when another
  TTY is in front. `ctl` waits 10 s for this command, but an SDK command times out after 5 s although
  the session gets locked. To act on the lock, for example before a suspend, wait for `session.state`.
- With `misc.allow_session_lock_restore` on, Hyprland answers neither way if another program's lock is
  itself still unconfirmed. Then `session.lock` gets no reply, now or later, until the shell restarts.
- `session.state` says `locked: true` only after the compositor confirmed it. After a restart it says
  `false` even if the compositor is still locked by the process before, since the protocol has no way
  to ask. It can also stay `true` after another program took the lock over; see the warning below.
- **What unlocks:** a conversation that PAM accepted and that began after `session.state` said
  `locked: true`. The proof goes straight from the auth service to the lock, which acts on it at once or
  drops it. There is no other way: no command, setting, variable or timeout.
- `session.unlock` is always refused with `not authenticated` while the session is locked. When it isn't,
  the reply is `ok: true`, so a page may send it after `auth.result`.
- So a lock page calls `auth.begin` when the user starts typing, not when it starts. Its surface is gone
  as soon as the session unlocks, usually before it sees `auth.result { ok: true }`.
- A lock page that crashes is rebuilt like any other. One that closes itself counts as crashed. After 3
  crashes in 60 s the core shows its error page on that output, which takes no keys. The session stays
  locked; follow the steps below.
- The bus works as usual while locked. Any program of the same user can still read channels and send
  commands: media, notifications, windows, `session.suspend`, `session.logout`. The lock keeps
  out the person at the screen, not programs that already run.

**Getting back in.** If the shell stops while the session is locked, for whatever reason, the compositor
keeps it locked. Switch to another TTY (Ctrl+Alt+F3) and log in as the same user. Tested with Hyprland
0.57.2. Try these in order:

1. If the shell still runs and only its lock page is broken, start the page again:

   ```sh
   splinter-shell ctl --app-id APP_ID reload
   ```

   This helps only a page that stopped after crashing, and it runs the same script again. If the page
   doesn't come back, `kill -9` the shell and go on with step 2.

2. If the shell is gone, start it again and let it take over the lock. Hyprland allows that only with
   `misc.allow_session_lock_restore`, which is off by default:

   ```sh
   hyprctl -i 0 locked           # true; `hyprctl instances` lists them if there are several
   hyprctl -i 0 eval 'hl.config({ misc = { allow_session_lock_restore = true } })'
   hyprctl -i 0 eval 'hl.exec_cmd("splinter-shell /path/to/shell")'
   splinter-shell ctl --app-id APP_ID cmd session.lock
   hyprctl -i 0 eval 'hl.config({ misc = { allow_session_lock_restore = false } })'
   hyprctl -i 0 getoption misc:allow_session_lock_restore    # bool: false
   ```

   `session.lock` replies `ok: true` once the lock screen is back. Go back to the session's TTY and unlock
   as usual. With a hyprlang config, set the option with
   `hyprctl -i 0 keyword misc:allow_session_lock_restore 1`, and `0` afterwards.

   **Turn the option off again right away, and don't keep it in the config.** While it is on, any program
   of the user can replace a lock that works, and then unlock without a password. Hyprland doesn't tell
   the shell. Its `session.state` stays `locked: true`, and `session.lock` replies `ok: true` without
   locking anything. If that happened, restart the shell.

3. If no lock screen works, let Hyprland drop the lock. The shell that held it has to be gone:

   ```sh
   hyprctl -i 0 eval 'hl.clear_crashed_lockscreen()'
   ```

   **This unlocks the session without a password.** Hyprland refuses it while a program holds a confirmed
   lock. But any program of the user can kill the shell first, so the lock doesn't protect against those.
   It needs a Lua config.

4. As a last resort, end the session with `loginctl terminate-session ID` (`loginctl list-sessions` shows
   the id). Unsaved work is lost.

## Out of the framework (shell-side)

From Caelestia's service map. These stay in the shell's TS, or become plugins:

- weather, wallpaper picking, colour scheme generation (Caelestia's `caelestia` CLI), toasts,
  calculator (qalculate as a plugin if wanted), time formatting, search/fuzzy matching.
- Shell TS has no network access: no `fetch`, no `http.get` (decided 2026-12-17, D-09). A plugin
  fetches and exports public state through `ext.<alias>.*`, and the UI subscribes or sends it commands. A shell can
  ship its plugins and declare them in `shell.toml`.

**Core or plugin?** The core takes what needs privileged or native access (Wayland, PipeWire, PAM,
D-Bus) and most shells want. Everything else, such as weather, status checks or web APIs, is a
plugin in any language. When in doubt, it's a plugin.

Moved out of the core by D-13 (2026-12-17): lyrics, screen recorder, game mode, visualizer and beat
detection. The message rate isn't a reason to keep one in: parsing 60 messages a second costs well
under 1% of a core. If measurements ever show a plugin is too slow, make it a normal service
module on the same bus; don't invent a second kind of plugin.

## Plugins

Wave 2 uses the [SPP adapter](plugins.md) for supervised executables. Package manifests
declare capabilities. The host authorizes exports and translates public state and commands
to the typed bus. Transient events bypass replay. Keep first and last subscriber hooks
for demand-driven services. The Unix socket remains a native client transport.
