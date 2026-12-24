# AGENTS.md

Guidance for Claude Code, Codex and other coding agents in this repository.

## Start here

Splinter is a **framework** for Wayland shells, not a shell. Shell authors write TypeScript;
svelte-shell (`../svelte-shell`) is the first consumer, not the API spec. It and Caelestia, which it
ports, are demanding use cases and benchmarks: Splinter must make everything they do possible, not
build it into the core. Don't drop or shape a
service around what one shell uses.

`docs/` is the design authority. Read `docs/architecture.md`, then the doc for your area. Open
decisions are listed in `docs/roadmap.md`: follow the recommendation or ask, don't pick silently.

zig-shell is **prior art, not a spec**. It was an experiment to learn how a WebKit shell feels, and
many of its choices (config above all) were just whatever worked at the time. Reuse its ideas,
parsers and tests where they're good. Don't copy quirks, naming or shapes that come from Zig,
WebKit or haste. When `docs/` and zig-shell disagree, `docs/` wins; when `docs/` is silent, choose
what's best for Splinter and note the difference on the issue.

## Always keep close

- **Look up APIs before coding against them.** docs.rs for the pinned version, or the crate
  source in `~/.cargo/registry`. Blitz, anyrender, SCTK, wgpu, rquickjs and zbus all move
  between minor versions.
- **Pin exact versions** (`=x.y.z`) for Blitz, its renderers and wgpu. Toolchain in `mise.toml`.
- **The bus is the only boundary.** UI, Lua, plugins and `splinter-shell ctl` reach services through
  typed channels. Adding a feature means a service module plus channels.
- **Keep the core small.** If a feature doesn't need native access or only some users want it, it's
  an SPP plugin. See `docs/services.md` for placement and `docs/plugins.md` for the adapter.
- **Message passing by default.** Components talk over the bus, not through shared state or direct
  calls. Only JS, drawing and input have to share the main thread.
- **Rust types are the schema.** TS types are generated; never hand-edit them.
- **No wakeups at idle.** Event-driven; polling services run only while subscribed.
- **Test pure logic** (parsers, reducers, codecs, config merge, broker), not Wayland, D-Bus or
  PipeWire glue.
- **Measure, don't guess.** Memory numbers come from the metrics scripts on a release build.
- **Blitz patches:** about one day each, sent upstream. Bigger needs Yago's call.

## Layout

```text
crates/splinter/           binary: CLI, config + Lua, plugin supervisor, wiring
crates/splinter-ipc/       envelope, schema, broker (pure)
crates/splinter-ui/        SCTK, Blitz, rquickjs host, renderers
crates/splinter-services/  one module per subsystem
packages/                  npm packages for shell authors: sdk, svelte
templates/shell/           starter shell for authors to copy
docs/                      specs
tasks/                     Docket worktree
```

Sibling folders for reference: `../zig-shell` (previous framework, frozen), `../blitz-spike`
(renderer spike, source of `splinter-ui`), `../svelte-shell` (Caelestia port).

## Commands

```sh
cargo build        # routine check
cargo test
cargo build --release   # the only build used for measurements
```

Don't run the binary for routine checks once it opens surfaces: it needs a live compositor
and interactive teardown.

## Task system

Use Docket through `./task`. Never hand-edit Docket assignment state, rendered flow sections or
issue frontmatter. For plugin work, read `docs/plugins.md` and `./task notes --kind spp-scope`.
Those notes supersede conflicting zig-shell criteria in the original issues.
Claude Code workflow: `tasks/skills/agents/claude-code.md`.

## Commits

Conventional Commits, `type(scope): summary`. Use the task key as the scope when there is one.
