# Migration from zig-shell and blitz-spike

zig-shell is prior art, not a spec: it was an experiment. "Port" below means reuse what's good, not
reproduce its behaviour exactly.

## Where things come from

| Splinter                         | Source                                                                              | How                                                                                |
| -------------------------------- | ----------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------- |
| `crates/splinter-ui`             | `blitz-spike/src/` (`main.rs`, `js.rs`, `input.rs`, `frames.rs`, `shm.rs`)          | Move, then split `main.rs` (SCTK handlers, surface, backend) into modules          |
| `packages/` DOM + Svelte         | `blitz-spike/js/src/` (`renderer.ts`, `host-env.ts`, `host.d.ts`, `vite.config.ts`) | Move; strip fixture/demo code                                                      |
| `packages/sdk` bus client        | `zig-shell/sdk/lib/ipc-client.ts`, `sdk/fixtures/`                                  | Move; swap the WebKit transport for `__busSend`                                    |
| `crates/splinter-ipc`            | `zig-shell/src/core/ipc/` (envelope, schema, broker)                                | Rewrite; port broker tests                                                         |
| `crates/splinter-services`       | `zig-shell/src/services/*`                                                          | Rewrite per module; port `parse.zig`/`reducer.zig`-style pure code and tests first |
| config + Lua                     | `zig-shell/src/core/config/`, `core/lua/`                                           | Rewrite on serde + toml + mlua                                                     |
| plugin supervisor, socket, `ctl` | `zig-shell/src/core/plugins/`, `core/ipc/socket_server.zig`, `src/cli/`             | Rewrite                                                                            |
| metrics scripts                  | `blitz-spike/metrics/scripts/`                                                      | Copy; the memory gate stays                                                        |
| Docket tasks                     | `blitz-spike/tasks/issues/port/` (PORT-01, PORT-02)                                 | Recreate in `splinter/tasks`                                                       |

The [Wave 2 plugin adapter](plugins.md) replaces zig-shell plugin registration. Port
supervision lessons and tests. Retire socket `identify` and stdout-only event scripts
from the plugin plan. The native socket and ctl keep Envelope v1.

## Dropped

- GTK4, gtk4-layer-shell, WebKitGTK, GLib main loop, all C helpers (`src/shell/*.c`, `*_c` glue).
- libcava, fftw, aubio, gdk-pixbuf, libsqlite C glue, GIO D-Bus.
- `app://` asset scheme and WebKit transport.
- `zig-yaml` vendored parser; YAML config.
- zig-shell `shell/` reference bundle (HTML). Replaced by a small `examples/minimal` shell when
  the runtime can load one (wave 0).

## Changed on purpose

- Manifest: `shell.yaml` → `shell.toml`, `entry` HTML → `ui` JS module (see config.md).
- Socket env var `ZIG_SHELL_SOCKET` → `SPLINTER_SOCKET`; install dir `zig-shell/shells` →
  `splinter/shells`.
- `shell-ctl` → `splinter-shell ctl`.
- Polling services start and stop with their subscribers.
- Schema drift fixed: `idle_inhibitor.*`, `polkit.*`, `screen.*` get schema entries;
  `hyprland.focus` is dropped or implemented.

## Kept unless there is a better option

Native Envelope v1, channel names and payload shapes (both become
snake_case, D-02: `audio.setVolume` → `audio.set_volume`),
SDK `IpcClient`/`Store` API, config layering and `app_id` identity, Lua globals except
`yaml()` → `toml()`.

## svelte-shell

It is the main consumer and the parity test.

1. Replace the copied `$lib/sdk` with `@splinter-shell/sdk` (workspace link while both move).
2. Build with the `@splinter-shell/svelte/vite` preset. Fold the spike's patches
   (`blitz-spike/js/patches`, logged in `port-log.md`) into the source instead of patching at
   build time.
3. Remove what the renderer can't compile (see sdk.md) module by module, starting with the bar
   and OSD (already done in the spike), then launcher (PORT-01), popouts (PORT-02), the rest.
4. Keep the browser showcase in mock mode as the fast dev loop.
5. Metaball blob: replace the WebGL canvas (`src/lib/blob/`) with the core's merged shape element
   (W2-14).

## zig-shell and blitz-spike

- **zig-shell:** frozen now. Bug fixes only if Yago still runs it daily. Archive (README note,
  GitHub archive) once Splinter reaches wave 3 parity. Its GitHub
  repo was renamed from `yfernandes/Splinter` to `yfernandes/zig-shell` on 2026-12-17. This
  repo goes to `yfernandes/splinter-shell` (D-05); don't reuse the old name, or its redirect breaks.
- **blitz-spike:** archive after its code moves. Keep its `docs/results.md` and metrics; link
  them from here.
