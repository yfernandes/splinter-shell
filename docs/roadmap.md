# Roadmap

Waves are ordered; items inside a wave can run in parallel. Each wave ends with a check that
svelte-shell still runs and the memory gate still holds.

**Memory gate (every wave):** ≤ 230 MB PSS with 2 monitors on Vello CPU, measured with
`metrics/scripts` on a release build, 20-minute run, median of the last 10 minutes. Idle CPU
wakeups stay near zero.

## Gate G1: text input and IME (PORT-01), passed 2026-12-17

Typing, cursor, selection, dead keys and Japanese input through fcitx5 work in blitz-spike's
launcher. GPUI is not needed.

- Undo is the only gap over a day. Decided by Yago: do without it and wait for upstream.
- The other gaps are a day or less each and none blocks the launcher. Sizes and workarounds:
  `../blitz-spike/docs/results.md` → Text input.
- The lock screen has to hide its input and draw dots, because Blitz shows password text.

## Wave 0: runtime

Exit: svelte-shell's bar and OSD run from a `shell.toml`, on every monitor, with live
`shell.monitors` and fixtures for everything else.

- Move blitz-spike's host into `splinter-ui`; split `main.rs`.
- `shell.toml` loading, layering, paths (`splinter` crate).
- Surfaces from config; hotplug; `shell.surface.*` commands (exclusive zone, input region,
  keyboard mode, visibility).
- `splinter-ipc`: envelope, channel validation, broker (cache, prefix subscriptions, command
  routing, subscriber counts); port zig-shell's broker and envelope tests.
- Schema in Rust + generated `ipc-types.ts`.
- `packages/`: bus client on `__busSend`, DOM host env, Svelte renderer and Vite preset.
- Socket server and `splinter-shell ctl`.
- Dev reload (`SPLINTER_DEV=1`), tracing logs.
- `examples/minimal`: smallest shell that loads, used by tests.

## Wave 1: bar services

Exit: Caelestia bar and dashboard on live data; memory gate re-measured with live services (the
spike's numbers used fixtures).

hyprland, audio (PipeWire), mpris, power, brightness, sysstat, network (read-only + scan),
bluetooth, notifications, tray.

## Wave 2: surfaces and extension

Exit: bar popouts and tray menus work; a Python SPP service exchanges state and commands through the live adapter.

- PORT-02: bar popouts, stacking, clipping; decide popup protocol.
- Merged shape element, for panels that melt together (D-12).
- Session actions (logind), notifications DND.
- [SPP hosting](plugins.md#docket-delivery-order) with package config, exec supervision,
  capability checks and an authorized frontend bridge. The native IPC socket stays separate.

## Wave 3: the rest of the core

Exit: every Caelestia feature is covered by the core or possible as a plugin; zig-shell gets archived.

- Wayland: toplevels, idle, idle inhibitor, screencopy, session lock.
- Auth: PAM, polkit agent, greetd. Lock screen in svelte-shell.
- apps, fs, image cache, per-app audio streams.
- Hyprland keyboards/options, GPU, temperatures, network usage.

## Wave 4: release

- First, Lua on its own thread (mlua): config, `state.get`, `subscribe`, `command`, `toml()`.
  Tasks W2-06 to W2-08, moved here by D-07. Exit: a Lua config runs against the live bus.
- AUR package (daemon), npm packages (`packages/*`), shell template, author docs (port zig-shell's
  `first-bar.md`, `extension-recipes.md`).
- Version policy: daemon and SDK version together until authors need otherwise.

## Later

More framework packages (`@splinter-shell/solid`, `/preact`, ...), each with its own renderer.

Wi-Fi connect and VPN (re-check nmrs), Bluetooth pairing agent, per-monitor DDC brightness, niri,
Luau and Noctalia compatibility, broader SPP capabilities, Vello GPU memory fix.

## Open decisions

Recommendations first. Nothing below blocks the scaffold.

| #   | Decision                      | Recommendation                                                                                                                                                                                   |
| --- | ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 1   | Manifest format               | **Decided 2026-12-17:** TOML for the manifest and the user config. Lua covers anything more complex                                                                                              |
| 2   | Payload field casing          | **Decided 2026-12-17:** snake_case for everything on the bus: channels, commands, fields, fixed values. It marks where shell code ends and the core begins                                       |
| 3   | TS type generation            | **Decided 2026-12-17:** `ts-rs`, run by `cargo xtask ipc-types`; the output is committed, a test fails when it is stale, and the release build always regenerates it                             |
| 4   | SDK package name              | **Decided 2026-12-17:** `@splinter-shell/sdk` (no UI framework) plus one package per framework, starting with `@splinter-shell/svelte`                                                           |
| 5   | GitHub repo and install names | **Decided 2026-12-17:** `yfernandes/splinter-shell` (the `splinter-shell` org is reserved for later); command and AUR package `splinter-shell`                                                   |
| 6   | User override of surfaces     | **Decided 2026-12-17:** named tables (`[surfaces.bar]`, `[plugins.x]`) merged by key, with `enabled` and `order`                                                                                 |
| 7   | Lua `command()`               | **Decided 2026-12-17:** Lua gets its own thread; `command()` waits for the reply, 5 s limit. Lua moves to after wave 3                                                                           |
| 8   | Cross-surface UI state        | **Decided 2026-12-17:** `ui.*` values on the bus with `ui.set` and `ui.toggle` (W0-35); no shared JS heap. One full-screen surface stays possible                                                |
| 9   | HTTP for shell TS (weather)   | **Decided 2026-12-17:** none in the core: no `fetch`, no `http.get`. The plugin fetches. SPP uses stdio and projects public state under `ext.<alias>.*`                               |
| 10  | Popups                        | **Decided 2026-12-24:** `xdg_popup` on the layer surface, without a grab, plus a transparent layer surface per output that catches presses outside (W2-01) |
| 11  | Vello GPU                     | **Decided 2026-12-17:** CPU by default; `renderer = "gpu"` stays as an experimental setting. Reopen if W0-33 finds large surfaces too slow on the CPU. W0-33 also measures the newer `vello-gpu`. **2026-12-24:** the merged shape at about 11 ms a frame (W2-14) is fine for now. Optimisation, the GPU renderer and its memory wait until late Wave 3 or Wave 4 |
| 12  | Metaball blob                 | **Decided 2026-12-17:** must be possible. The core gets an opt-in merged shape element (W2-14), drawn as an outline on Vello CPU; if that is too slow, shells that want it opt in to the GPU     |
| 13  | What leaves the core          | **Decided 2026-12-17:** lyrics, screen recorder, game mode, visualizer and beat detection become plugins; no official plugins for now                                                            |
| 14  | User `lua` in `config.toml`   | **Decided 2026-12-18 (for now):** not allowed, like `ui`; the shell's Lua is part of the shell. **Settled by W2-06:** both files run, the shell's first and the user's last, each in its own VM ([config.md](config.md#lua-layers)) |
| 15  | Licence                       | **Decided 2026-12-26:** the host (Rust crates) is GPL-3.0-only, because `greetd_ipc` is and `outline.rs` derives from Caelestia's shader. What authors bundle or copy (npm packages, template, examples, guide) is MIT |

## Risks

1. Text input and IME: G1 passed. Left: no undo, no clipboard, and password fields show their text.
2. Blitz is a 0.3 beta: pin exact versions, one-day patch limit, send patches upstream.
3. Large or HiDPI surfaces on Vello CPU: only small surfaces at scale 1 were measured. Check a
   full-screen drawer at scale 1.5–2 in wave 0. The metaball blob
   may need one full-screen surface per monitor, so this check matters for D-12 too.
4. Live services add wakeups and memory the spike didn't have. Re-measure in wave 1.
5. QuickJS: no JIT, no `Intl`. Heavy reactive pages could miss frames; move hot paths to Rust.
6. system-tray pulls a second zbus (v5) until it moves to 6.
