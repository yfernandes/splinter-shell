# Architecture

Status: draft, 2026-12-17. Decisions marked **(open)** are listed in [roadmap.md](roadmap.md#open-decisions).

## What Splinter is

A framework for writing Wayland shells (bars, drawers, OSDs, launchers, lock screens, greeters)
in TypeScript. Splinter loads a _shell_ (a directory with `shell.toml`), runs its UI on native
layer-shell surfaces, and exposes system state and actions over one typed bus.

Splinter is not a shell. svelte-shell (the Caelestia port) is the first consumer, not the API
spec. Services are judged by what shell authors may need, not by what one shell uses.

## Stack

```text
shell UI (TS, Svelte 5 custom renderer)
  │  DOM host API (__el, __attr, __insert, ...)          bus host API (__busSend / receive)
  ▼                                                       ▼
rquickjs (QuickJS-ng), one context per surface          broker (main thread)
  ▼                                                       ▲ calloop channels
blitz-dom (Stylo, Taffy, Parley)                        services thread (tokio) + PipeWire thread
  ▼                                                       ▲
blitz-paint → Vello CPU (default) | Vello GPU           D-Bus, Hyprland, sysfs, procfs, PAM, ...
  ▼
SCTK layer-shell / session-lock surfaces
```

Proven by blitz-spike (2026-12-15): 2 monitors at 57 MiB PSS on Vello CPU, 126–166 MiB on
Vello GPU, against 641–807 MiB for the WebKit build. See `../blitz-spike/docs/results.md`.

## Process and threads

One process, `splinter`. No browser, no helper processes (except PAM child, plugins, and
commands a service runs).

| Thread   | Owns                                                                                       | Loop                   |
| -------- | ------------------------------------------------------------------------------------------ | ---------------------- |
| main     | SCTK (outputs, seat, surfaces), Blitz documents, rquickjs contexts, broker                 | calloop                |
| services | zbus 6, Hyprland sockets, IPC socket server, plugin supervisor, inotify, processes, timers | tokio current-thread   |
| pipewire | nodes, volume, defaults, per-app streams                                                   | `pipewire::MainLoop`   |
| lua      | mlua VMs, one per Lua file; their callbacks; started only when the shell or the user has a `shell.lua` | blocking channel       |
| blocking | sqlite, image resize, PAM child I/O                                                        | tokio `spawn_blocking` |

- Services → main: `calloop::channel` carrying events and command replies.
- Main → services: `tokio::sync::mpsc` carrying commands. PipeWire gets its own `pipewire::channel`.
- The broker lives on the main thread. JS reads its cache synchronously; Lua and socket clients
  pay one hop.
- **Message passing is the default.** A component gets its own thread or process and talks over the
  bus unless it has a reason not to. JS has one: it creates and measures Blitz nodes
  synchronously. Lua doesn't, so a slow or stuck script can't freeze the shell (D-07).
- **Lua and reload.** The Lua thread owns its VMs and takes requests from a channel. A reload reads
  the TOML layers on the main thread, sends the Lua files over and goes on with the loop; the
  thread's answer wakes it and the reload finishes then, so the main thread never waits for a
  script. Only startup waits, for at most 3 s and before there is a window. A reload that works
  hands the new VMs over and the old ones are dropped on the Lua thread; a failed one drops the new.
- **Lua and the bus.** Scripts ask through a `calloop::channel`, which wakes the main loop, and only the
  script waits for the answer. Events go into a mailbox that keeps the latest value per callback
  and state channel; the main thread adds to it and never waits for a callback. Each subscription is a
  broker client, so interest counts it like any other. A `command` that is waiting ends with an error
  when a reload begins, so the two can't wait for each other. With nothing to do both threads sleep
  ([sdk.md](sdk.md#lua-and-the-bus)).
- **No wakeups at idle.** Everything is event-driven. Polling services (sysstat, network usage)
  run only while something subscribes to them: the broker tells a service when its first
  subscriber arrives and its last one leaves (Caelestia's `ref`/`unref`, made automatic).

## Surfaces

A _surface_ is one Wayland surface plus one Blitz document plus one JS context. The spike priced
an extra surface at 8–11 MiB on Vello CPU, so contexts are not shared.

| Kind  | Protocol                                           | Used for                                           |
| ----- | -------------------------------------------------- | -------------------------------------------------- |
| layer | `zwlr_layer_shell_v1`                              | bar, border, drawers, OSD, launcher, notifications |
| popup | `xdg_popup` on a layer surface, no grab, over a layer surface that catches presses outside (D-10) | tray menus, bar popouts                            |
| lock  | `ext_session_lock_v1`                              | lock screen, one per output                        |

- Surfaces are declared in `shell.toml` (see [config.md](config.md)); one instance per matching
  output unless `singleton`.
- Runtime control goes through `shell.surface.*` commands: exclusive zone, input region,
  keyboard mode, visibility.
- **Popups** open with `shell.popup.*` ([services.md](services.md#popups)). The `xdg_popup` never
  grabs. While it is open, a transparent one-pixel surface stretched over each output, the
  _catcher_, takes the press outside and closes it; the window below doesn't get that press. What is
  open is retained state on `shell.popup`. `xdg_wm_base`, the catchers and the popup's page exist
  only from the first popup or while one is open.
- A popup without a grab gets no keyboard from the protocol. If its table asks for one, its parent
  asks the compositor for it while the popup is open, and key and input method events that arrive for the
  parent go to the popup's page.
- Input region: the UI sends rects; the host applies CSS transforms (Blitz's
  `get_client_bounding_rect` ignores them).
- Frame loop: Wayland frame callback → JS `requestAnimationFrame` queue → `resolve` → paint.
  Frames are requested only while something changes or animates. JS timers report their next
  deadline (`__wake`) and become a calloop timer.
- Cross-surface state (which drawer is open) lives on the bus as `ui.<key>` values, set with
  `ui.set` and `ui.toggle` (decided 2026-12-17, D-08). The shell defines the keys.
- **JS contexts are disposable.** State that must outlive one goes on the bus, so a rebuilt
  context picks up from the cached values.
- **Don't assume many small surfaces.** A shell may draw everything in one full-screen surface per
  monitor, with an input region. Effects that join panels, such as the metaball blob, may need it.
  W0-33 measures what it costs.
- **Merged shape element (W2-14).** The shell names the member panels, the blend radius and the
  colour; Rust computes the merged outline each frame and Vello fills it. It is in the core because
  a plugin can't draw and QuickJS is about 25 times too slow
  ([prototype](reference/merged-shape-prototype/README.md)). Shells that don't use it pay nothing.
  Blitz's `<canvas>` isn't an option here: it shows a GPU texture, which Vello CPU can't read.

### Renderer backends

- **Vello CPU, default.** Paints into an `Argb8888` `wl_shm` buffer (softbuffer can't do alpha).
- **Vello GPU, experimental and opt-in** (`renderer = "gpu"`, D-11). Known issue: ~200 MiB per surface, from vello's
  fixed scratch buffers and one wgpu device per surface. Fix (shared device/renderer or smaller
  buffers) before recommending it.

## The bus

Same model as zig-shell (M01). The bus is the only way UI, Lua, plugins and `splinter-shell ctl` reach
services.

- **Envelope v1**, newline-delimited JSON on the socket: `{v, type, id?, channel?, payload?}`.
  Types: `subscribe`, `unsubscribe`, `event`, `command`, `reply`, `error`, `identify`.
- **Channels** are dotted, service-first (`hyprland.workspaces`). A trailing `.*` subscribes to a
  prefix. The SPP adapter controls the public plugin channels, `ext.<alias>.*` for state and commands
  and `ext-event.<alias>.*` for events ([scheme](plugins.md#mapping-to-the-typed-bus)).
- **Native state events** are last-value cached; a new subscriber gets the cached value at once.
- **Ephemeral events** report something that happened: `notifications.posted`,
  `notifications.closed`, `image.ready`, `fs.changed`, `dev.changed`, `bus.dropped`,
  `screen.captured`, `screen.capture_failed`, and every `auth.*` and `polkit.*` event. The schema
  marks them. Only current subscribers get them, and nothing is published on them when their
  service fails (decided 2026-12-21).
- **Commands** are request/reply with a correlation id; the SDK times out after 5 s.
- **Native schema.** Rust types (serde) are the source of truth. TypeScript types are generated
  from them (`ts-rs`), so a wrong channel or payload fails to compile in the UI and is
  rejected by the broker. Dynamic plugin payloads follow the [adapter rules](plugins.md#mapping-to-the-typed-bus).
- **In process**, the JS SDK talks to the broker through two host functions, not a socket.
  Envelopes cross as JSON strings first; switch to structured values only if profiling says so.

**One bus, many adapters.** Native clients use Envelope v1. The [SPP adapter](plugins.md)
checks grants and translates a separate plugin protocol. It keeps private state scoped and
transient events out of the replay cache. The native `identify` tag confers no authority.

| Adapter                   | Carries envelopes over |
| ------------------------- | ---------------------- |
| TypeScript SDK            | host functions         |
| Lua                       | in-process channels    |
| Supervised SPP services   | SPP over stdin/stdout  |
| `splinter-shell ctl`      | Unix socket            |

Public bus operations also work from bash within the caller’s grants.
`splinter-shell ctl cmd audio.set_volume '{"id": 42, "volume": 0.5}'`. Never add a feature to one
adapter only; add a channel or command.

## Services

One module per subsystem in `splinter-services`. A service:

1. declares its channels and commands (typed),
2. owns its own I/O on the services thread (or PipeWire thread),
3. publishes events and answers commands through a `ServiceCtx` handle,
4. publishes `available: false` and keeps the process alive when its backend is missing or dies.

Specs per module: [services.md](services.md). Crate picks: [dependencies.md](dependencies.md).

## Scripting and extension

| Surface              | Language             | Can do                                                                   |
| -------------------- | -------------------- | ------------------------------------------------------------------------ |
| Shell UI             | TypeScript (primary) | authorized bus access and the DOM                                      |
| `shell.lua`          | Lua 5.4 (mlua)       | return config (the shell's, then the user's); `state.get`, `subscribe`, `command` on the bus, without the password channels |
| Plugins              | any, out of process  | SPP state, commands, transient events and granted capabilities |
| `splinter-shell ctl` | shell                | get, subscribe, send commands; for keybinds and scripts                  |

QuickJS and Lua bind the same broker API, so neither is second-class. Lua is config and ricing,
not the plugin runtime (zig-shell M10 decision, kept).

## Shell identity

The framework owns no config namespace (zig-shell M17, kept). `app_id` from `shell.toml` keys:

- user config: `$XDG_CONFIG_HOME/<app_id>/config.toml` and `shell.lua`
- socket: `$XDG_RUNTIME_DIR/<app_id>/ipc.sock` (fallback `/tmp/<app_id>/ipc.sock`)
- cache and state: `$XDG_CACHE_HOME/<app_id>/`, `$XDG_STATE_HOME/<app_id>/`
- layer-shell namespace and log prefix

## Failure handling

- A service panic or backend loss marks its state channels unavailable; it does not take down the
  process. Services restart with backoff where that makes sense (Hyprland socket, D-Bus names).
- A JS exception in a handler or timer is logged with the surface name; the surface keeps its last
  frame. If its script can't start, hangs or runs out of memory, the surface is rebuilt and picks
  its state up from the bus. After 3 crashes in 60 s it stays stopped and the core draws an error
  in its place (W0-36).
- If the process ends while the session is locked, however it ends, the session stays locked. See
  [Session lock](services.md#session-lock) for the way back in.
- Unexpected plugin exits use backoff when `restart_on_exit`. See [lifecycle](plugins.md#lifecycle).
- Dev mode (`SPLINTER_DEV=1`): watch the bundle, rebuild each surface's document and JS context on
  change (300 ms debounce, as zig-shell). The `dev` service publishes one `dev.changed` per burst of
  changes to the bundle files; it watches their parent directories, so atomic replaces and a
  rebuilt `dist/` are seen.

## Settled directions carried from zig-shell

- Framework, not a shell. Reference bundles are test harnesses.
- Bus, not FFI, between UI and services; shells can run in a browser against fixtures.
- The TS SDK is a public API; breaking it is a versioned event.
- Wayland only. wlroots-style compositors, Hyprland first. No X11.
- Use good libraries; hand-roll only where none fits (see dependencies.md).
- Test pure logic (parsers, reducers, codecs, config merge), not Wayland/D-Bus glue.

## Repository layout

```text
splinter/
  Cargo.toml              workspace
  crates/
    splinter/             binary: CLI, config + Lua, plugin supervisor, wiring
    splinter-ipc/         envelope, channel names, schema types, broker (pure, no I/O)
    splinter-ui/          SCTK, Blitz, rquickjs host, surfaces, renderers (from blitz-spike)
    splinter-services/    one module per subsystem, services and PipeWire threads
  packages/sdk/           TS: bus client, DOM host env, fixtures, generated types
  packages/svelte/        TS: Svelte renderer and Vite preset
  docs/                   these specs
  tasks/                  Docket worktree
```

Why four crates: Blitz and wgpu dominate compile time, so UI and services rebuild apart;
`splinter-ipc` stays pure and testable and can back a Rust plugin SDK later. Config and Lua
stay in the binary until they need their own crate.
