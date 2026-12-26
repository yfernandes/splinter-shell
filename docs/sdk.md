# Author-facing API

Everything a shell author touches: the TS SDK, the DOM the UI runs on, the Lua API, the CLI.
Plugin protocol: [SPP integration](plugins.md) and [Write a plugin](guide/plugin-protocol.md). Manifest and
config: [config.md](config.md). Lua, plugins and `ctl` at work: [Extension recipes](guide/extension-recipes.md).

## TypeScript SDK

Packages live in `packages/`, under the `@splinter-shell` npm scope (decided 2026-12-17, D-04):
`sdk` holds what every shell needs and depends on no UI framework. Each framework gets its own
package with `sdk` and the framework as peer dependencies, so installing one never pulls in
another. Svelte is first; Solid, Preact and others can follow. All packages share the daemon's
version. Don't split further without a reason like that.

| Import                         | Contents                                                                                         | Source today                                       |
| ------------------------------ | ------------------------------------------------------------------------------------------------ | -------------------------------------------------- |
| `@splinter-shell/sdk`          | `IpcClient`, `Store`, `store()`, `plugin()`, generated channel types                             | zig-shell `sdk/lib/`                               |
| `@splinter-shell/sdk/fixtures` | typed fixture payloads for mock mode                                                             | zig-shell `sdk/fixtures/`                          |
| `@splinter-shell/sdk/dom`      | host env: timers, `requestAnimationFrame`, `performance.now`, `window` listeners, element facade | blitz-spike `js/src/host-env.ts`, `host.d.ts`      |
| `@splinter-shell/svelte`       | Svelte custom renderer; the Vite preset is at `/vite`                                            | blitz-spike `js/src/renderer.ts`, `vite.config.ts` |

### Sources in the workspace, built output when installed

Each package's `exports` list a `splinter-source` condition first (the TypeScript under `src/`),
then `types` and `default` pointing at `dist/`, which `bun run build` writes and `npm pack` ships.
The workspace's own tools take the sources: `tsconfig.json` sets `customConditions`, `bun test`
gets `--conditions splinter-source`, and the Vite preset adds the condition when it runs from
`src/`. Anything else, such as `../svelte-shell` linking the packages by path, gets `dist/`, so run
`bun run build` after changing a package. `bun run test:pack` packs both packages, installs them
into projects outside the workspace and checks the result.

### Bus client (unchanged API)

Keep zig-shell's public API so svelte-shell's `ShellIpcState` ports with import changes only:

```ts
const ipc = IpcClient.create();            // live inside Splinter, mock in a browser
await ipc.ready;
const off = ipc.subscribe('hyprland.*', (p) => { /* typed union */ });
const reply = await ipc.command('audio.set_volume', { id: 42, volume: 0.5 }); // 5 s timeout
const ws = store(ipc, 'hyprland.workspaces'); ws.on(v => ...); ws.get(); ws.dispose();
```

- **Live detection:** `typeof globalThis.__busSend === 'function'` (was
  `window.webkit.messageHandlers.core`).
- **Transport:** `__busSend(envelopeJson)` into Rust; Rust calls the bundle's exported
  `busReceive(envelopeJson)`. Same envelope as the socket.
- **Mock mode:** unchanged. Fixtures are typed against the generated schema, so they can't drift.
  This keeps the browser dev loop (svelte-shell showcase) working with no compositor.
- **Types:** `ipc-types.ts` is generated from the Rust schema with `ts-rs` (decided 2026-12-17,
  D-03). Never hand-edited.
  - The payload types are in `ipc-types/`, one file per module of `crates/splinter-ipc/src/schema/`
    (`ipc-types/audio.ts`). `ipc-types.ts` re-exports them and holds the channel maps and
    envelopes, so type names are unique across the whole schema.
  - `cargo xtask ipc-types` regenerates them and deletes files it no longer generates. Run it after
    changing a payload type and commit the result; a test fails when a committed file is stale.
  - It formats them with the Prettier version pinned in `package.json`, so run `bun install` once
    first. `cargo test` ignores the layout and needs no Node; `bun run test` checks it.
  - `cargo xtask build-release` regenerates them, then runs `cargo build --release`. Releases are
    built this way. It is an xtask and not a `build.rs`, so a plain `cargo build` (including a
    distro package build) never writes to the source tree.
  - Set the `ts-rs` large integer type to `number`: the default is `bigint`, but payloads arrive
    through `JSON.parse`.

### Plugin clients

`plugin(ipc, alias)` reaches the public exports of the plugin configured under `alias`:

```ts
const hello = plugin(ipc, 'hello');
hello.watch<string>('greeting', (v) => { /* undefined: no value; null: the value is null */ });
const status = hello.state<Status>('status'); status.on(v => ...); status.get(); status.dispose();
hello.on<{ path: string }>('saved', (e) => { /* only events from now on */ });
hello.status((s) => { /* s?.state: 'running', 'crashed', ... */ });
const reply = await hello.call<Reply>('greet', { name: 'Ana' }, { timeoutMs: 10_000 });
hello.dispose();
```

- **State** is retained: a watch gets the current value at once and goes on across restarts of the
  service. `undefined` means absent, so unknown: don't render it as off, zero or empty.
- **Events** are never replayed. If a surface falls more than 1024 events behind, the oldest are
  dropped and it gets `bus.dropped` with the `count`. Listen with
  `ipc.subscribe('bus.dropped', ({ count }) => ...)`. State and commands are never dropped.
- **Calls** reject with a `PluginError`. `code` is the plugin protocol's (`denied`, `conflict`,
  `timeout`, ...). The plugin's own text is in `detail` and not in `message`, because it can be
  sensitive and an uncaught error ends up in the log. `unavailable` covers a command that isn't
  running, declared or public. The default timeout is 5 s; the host's own limit is 30 s.
- **Access** is to public exports only. There is no API to write state, emit events or handle
  commands, and the host refuses it too.
- **Keys** in any case work. One that isn't a valid channel, such as `Timer.State`, costs one
  request (`plugins.resolve`) the first time.
- A refused subscription is a warning in the log, without the key. It isn't retried.
- Everything stops with the surface, or earlier with `dispose()` or the returned function.
- Payload types are what the author says they are (`watch<T>`): plugins don't describe them yet.
- In mock mode state never arrives and calls fail as `unavailable`.

`command()` rejects with an `IpcError`, whose `code` is the bus's error code, `timeout`, `disposed`
or `mock`. Its message is the same as before.

The channels underneath, for `ctl` and Lua, are in
[Mapping to the typed bus](plugins.md#mapping-to-the-typed-bus). `ext.*` and `bus.service.*` payloads
arrive there as `{"present":true,"value":...}` or `{"present":false}`.

### Shell entry contract

The bundle is an ES module evaluated once per surface. It exports:

```ts
export function start(ctx: {
  root: NodeId;
  surface: string;
  output: string | null;
}): void;
export {
  dispatch,
  runTimers,
  runFrame,
  busReceive,
} from "@splinter-shell/sdk/..."; // host hooks
```

`surface` is the surface name from `shell.toml`; the shell switches on it to mount the right
component. One bundle serves every surface (as in the spike). A surface may name its own bundle
for large shells.

### DOM host API

Framework-neutral. Any UI library with a custom-renderer hook can sit on it; Svelte is the one
shipped. The full list is blitz-spike `js/src/host.d.ts`; in short:

- tree: `__el`, `__text`, `__comment`, `__frag`, `__insert`, `__remove`, `__parent`,
  `__children`, `__first`, `__last`, `__next`, `__type`
- content: `__setText`, `__getText`, `__attr`, `__rmAttr`, `__getAttr`, `__style`, `__rmStyle`
- layout: `__rect` (border box, transforms applied)
- time: `__now`, `__wake(deadline)`, `__frame(wanted)`, `__flush()`
- events: `__listen(type, delta)`; Rust replays Blitz events into `dispatch`
- `__log`

Rust owns the tree; JS holds node ids. Mutations call straight into Rust; batch into one call
per frame only if profiling asks for it.

### Elements Splinter adds

`<merged-shape>` fills the merged outline of a set of panels and follows them (D-12). Attributes and
rules: [`docs/dom-elements-and-gaps.md`](dom-elements-and-gaps.md#merged-shape).

### What authors give up (Blitz + custom renderer)

Svelte features the custom renderer can't compile:

- `transition:`, `in:`, `out:` → CSS `transition` / `@keyframes` (both work)
- `bind:` on elements except `bind:this` → explicit `oninput`
- `svelte:window`, `svelte:document` → `@splinter-shell/sdk/dom` window listeners
- `{@html}`

Blitz gaps found so far (workarounds in `blitz-spike/docs/results.md`): `writing-mode`, CSS
`filter`, CSS variables in SVG fills, hover media queries, `transitionend`/`animationend`,
`preventDefault()` on default actions, capture phase, `Intl`. No `fetch`, no WebGL, no canvas.

Keep a list of these in `docs/dom-elements-and-gaps.md` and update it as Blitz moves. Text input and IME
work, with the gaps listed in `blitz-spike/docs/results.md` → Text input.

## Lua (`shell.lua`)

mlua, Lua 5.4, vendored. Same API as zig-shell, with `yaml()` replaced:

| Global                            | Does                                                                |
| --------------------------------- | ------------------------------------------------------------------- |
| `return {...}` or `config({...})` | provide config (last `config()` wins; both in one file is an error) |
| `toml(path)`                      | load a TOML fragment through the daemon's loader (was `yaml(path)`) |
| `state.get(channel)`              | last cached value, or `nil`                                         |
| `subscribe(channel, fn)`          | calls `fn(value, channel)` with the cached value and on each event; prefixes allowed |
| `command(channel, args)`          | synchronous command; returns the reply or raises                    |

Two files can run: the shell's (manifest `lua`) first, then the user's
`$XDG_CONFIG_HOME/<app_id>/shell.lua`, each in its own VM. See
[config.md](config.md#lua-layers) for how their config merges and what a value may be.
`null` is JSON's `null` in a command's arguments, where `nil` would leave the field out.

```lua
-- ~/.config/<app_id>/shell.lua: opens a drawer, once, when the battery runs low.
local warned = false

subscribe("power.battery", function(battery)
  local low = battery.state == "discharging" and (battery.percent or 1) < 0.15
  if low and not warned then
    command("ui.set", { key = "drawer", value = "battery" })
  end
  warned = low
end)

return { settings = { bar_count = 12 } }
```

- The standard library is `base`, `coroutine`, `table`, `string`, `utf8` and `math`. `os`, `io`,
  `package`, `require` and `debug` are gone, so `os.time` and `os.date` are too. `dofile` and
  `loadfile` are gone, `load` takes text only (never precompiled chunks), and `print` goes to the
  log. A metatable can't have `__gc`. The only way to a file is `toml(path)`.
- Errors carry file and line. Reload on `SIGHUP` or `splinter-shell ctl reload`.
- Lua runs on its own thread (decided 2026-12-17, D-07), so a slow script never delays a frame.
- `command()` waits for the reply and raises after 5 s. Events that arrive meanwhile wait, as behind
  [any slow callback](#lua-and-the-bus). A callback form can be added later if needed.
- At startup and reload the daemon waits for the script's config, with a time limit of 2 s for all
  files together and 64 MiB per VM. On timeout it logs the error with the file name and continues
  without that Lua file, or keeps the running config on reload. The reload itself never blocks the
  main thread. A hook stops every script that runs Lua code. A native function such as a
  pathological `string.find` can't be stopped: see [config.md](config.md#lua-layers).

### Lua and the bus

**When what works.**

|               | While the file runs, at startup | While the file runs, on reload | In a callback |
| ------------- | ------------------------------- | ------------------------------ | ------------- |
| `state.get`   | `nil`: nothing is published yet | the cached value               | the cached value |
| `subscribe`   | takes effect once the config is adopted | the same; never, if the reload fails | at once |
| `command`     | an error at once                | an error at once               | the reply, or an error |

**Subscriptions**

- Channels and prefixes are those of the bus. A misspelt channel is an error with file and line.
  Plugin channels (`ext.*`, `bus.service.*`) appear when the plugin starts, so any name under them is
  accepted and the subscription begins once the channel exists.
- A callback that raises an error is logged with file and line. It stays subscribed, and the others
  aren't affected.
- A callback may run for 1 s. Past that it is stopped and logged, and stays subscribed. Waiting for the
  bus doesn't count, up to 10 s in one callback.
- Behind a slow callback, each callback gets only the latest value of a state channel. Ephemeral
  events all arrive, as long as no more than 1024 wait. Past that the oldest are dropped, the log says
  how many, and callbacks on `bus.dropped` get `{ count = n }`.
- There is no unsubscribe. One file can hold 256 subscriptions. A reload ends all of the old file's
  when its config is adopted, after the new ones began, so a service that both watch keeps running. A
  failed reload leaves the old ones as they are.

**Commands**

- An error names the command, the file and the line, and `pcall` catches it. After 5 s without a reply
  the error is `no reply within 5s`, and a reply that comes later is dropped. The command may still have
  had its effect, as with `session.lock`, whose reply can take longer.
- When a config reload begins, a waiting `command` raises at once, and so does every further one until
  the reload is over. The reload needs the Lua thread and doesn't wait for replies.

**Rights.** The bus has no rules per client, so Lua has its own. It may use what `ctl` may, except:

- `auth.*`, `polkit.*`, `greetd.*` and any command that takes a secret. A password can't be wiped from a VM,
  and watching `polkit.*` would make the shell the session's polkit agent.
- `session.unlock`. It never unlocks, whoever sends it; only PAM's answer does
  ([Session lock](services.md#session-lock)), and Lua can't start that conversation.
- `shell.reload`: the reload and the script would wait for each other.

Using one is an error. Errors and the log never contain a command's arguments, except where the bus
says what it didn't expect in them.

**Values.** JSON `null` is `nil`, so such a field is absent and a list may have holes. Integers beyond
64 bits become floats. An empty list and an empty object are both `{}`. In arguments:

- `{}` is an object, or a list if the command takes only that there (`rects = {}`).
- The [rules for config values](config.md#lua-layers) apply. All strings together may have 1 MiB.
- Without `args` the command gets `{}`.

## CLI

One binary, `splinter-shell` (decided 2026-12-17, D-05). An FTP client on the AUR already installs a
`splinter` command. The Cargo package is still `splinter`. Docs may suggest a `splinter` alias where
that name is free; the installer never creates it.

```sh
splinter-shell [SHELL]                 # run: a dir with shell.toml, a manifest path, or an installed app_id
splinter-shell ctl [--app-id ID] get CHANNEL
splinter-shell ctl [--app-id ID] sub CHANNEL           # prefix allowed; one JSON line per event
splinter-shell ctl [--app-id ID] cmd CHANNEL [JSON]    # prints the reply
splinter-shell ctl [--app-id ID] reload
```

- `SHELL` resolution as zig-shell: a path with `/` or a leading `.` is a path (dir gets
  `shell.toml` appended); a bare name is an `app_id` looked up in
  `$XDG_DATA_DIRS/splinter/shells/<app_id>/shell.toml`.
- `ctl` finds the socket by `--app-id`, else `$SPLINTER_SOCKET`, else the only socket under
  `$XDG_RUNTIME_DIR`.
- `--json` for compact output; pretty by default on a TTY.
- zig-shell's `shell-ctl dispatch` becomes `ctl cmd hyprland.dispatch '{"cmd": "..."}'`.
