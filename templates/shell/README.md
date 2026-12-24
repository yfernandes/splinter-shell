# My shell

A starting point for a [Splinter](https://github.com/yfernandes/splinter-shell) shell: one bar per
monitor with a clock, Hyprland workspaces (click to switch) and the volume (scroll or click to change
it), written in Svelte. Copy this folder out of the repository and make it yours.

```text
shell.toml               what Splinter reads: the app_id, the bundle, the bar's surface, [settings]
src/main.ts              the entry Splinter runs for every surface
src/Bar.svelte           the bar, made of Clock, Workspaces and Volume
src/channel.svelte.ts    two small helpers: a bus channel as reactive state, and a command that may fail
src/dev.ts, index.html   the entry of the browser preview
vite.shell.config.ts     the build Splinter runs (the renderer is the one Splinter ships)
vite.config.ts           the build for the browser preview (plain Svelte)
scripts/dev-shell.mjs    the live loop: rebuild on change, and reload the running shell
```

## Requirements

- Bun, or Node 20.19 or newer with npm. Commands below use `bun`; `npm install` and `npm run` do the
  same.
- `splinter-shell` on your `PATH`, to run the shell. You don't need it for the browser preview.
- Hyprland 0.55 or newer for the workspaces and PipeWire for the volume. Without either, the bar
  still starts and shows the clock.

## Copy it and install

```sh
cp -r templates/shell ~/my-shell
cd ~/my-shell
bun install
```

Then change `app_id` in `shell.toml` (and the folder name below, if you like). It names your config
folder, the shell's socket and its layer-shell namespace.

## Develop in the browser

```sh
bun run dev
```

Open the address it prints. The same `Bar` component runs in a tab, one bar for each of two
monitors, with the SDK's fixture data and no compositor. Nothing answers commands there, so a click
on a workspace or the volume only logs a warning in the console.

## Develop on the real shell

```sh
bun run dev:shell
```

It builds the bundle, starts `splinter-shell` in dev mode (`SPLINTER_DEV=1`) and keeps rebuilding
while you edit. Each time the bundle changes, the running shell rebuilds its surfaces from it, with
no restart. The bar appears on your monitors for as long as this runs; Ctrl-C stops both.

To run the two parts yourself: `bun run build`, then `SPLINTER_DEV=1 splinter-shell .` in this folder,
and `bunx vite build --watch --config vite.shell.config.ts` in another terminal.

## Type-check and build

```sh
bun run typecheck    # svelte-check: the TypeScript and the .svelte files
bun run build        # writes dist/app.js and dist/app.css
```

## Settings

`[settings]` in `shell.toml` holds the defaults for values you want users to change. Your code reads
them from the `config.settings` channel, as `Clock.svelte` does with `clock_format`. A user overrides
one in `~/.config/<app_id>/config.toml`, without touching the shell:

```toml
# ~/.config/my-shell/config.toml
[settings]
clock_format = "12h"
```

`splinter-shell ctl --app-id my-shell reload` applies a change to a running shell.

## Install the shell

Splinter looks for an installed shell in `splinter/shells/<app_id>/` inside each directory of
`$XDG_DATA_DIRS`, which is `/usr/local/share:/usr/share` unless you set it. Copy the manifest and the
build there:

```sh
bun run build
sudo install -d /usr/local/share/splinter/shells/my-shell
sudo cp -r shell.toml dist /usr/local/share/splinter/shells/my-shell/
```

Without root, use a directory of your own, such as `~/.local/share`, and add it to `XDG_DATA_DIRS` in
the environment Hyprland starts with (`~/.local/share` isn't searched unless it is listed there).
`splinter-shell my-shell` then finds it by name. You can also skip installing and start it by path,
`splinter-shell ~/my-shell`.

## Start it with Hyprland

In `hyprland.lua`:

```lua
hl.on("hyprland.start", function()
    hl.exec_cmd("splinter-shell my-shell")
end)
```

With a `hyprland.conf` (before 0.55), `exec-once = splinter-shell my-shell` does the same.

## Read on

- [TypeScript SDK](https://github.com/yfernandes/splinter-shell/blob/master/docs/sdk.md): the bus,
  channels, commands, and what Svelte features the renderer can't compile
- [Shell DOM: elements Splinter adds and Blitz gaps](https://github.com/yfernandes/splinter-shell/blob/master/docs/dom-elements-and-gaps.md):
  the CSS and DOM that differ from a browser
- [Manifest and config](https://github.com/yfernandes/splinter-shell/blob/master/docs/config.md):
  every `shell.toml` key, surfaces, plugins, reload
- [Services](https://github.com/yfernandes/splinter-shell/blob/master/docs/services.md): the
  channels a shell can use
