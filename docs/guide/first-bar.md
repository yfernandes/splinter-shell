# Build your first bar

You start with an empty directory and end with a bar on every monitor that shows that monitor's
Hyprland workspaces, lights the active one and switches to a workspace when you click it. It is
written in Svelte and takes six small steps. After each one you can build and look at the result.

The finished code is in [`first-bar/`](first-bar/). A test checks that every snippet below comes
from it, so what you type is what builds. When you are done, [`templates/shell`](../../templates/shell)
is the same bar with a clock, a volume control, settings and a browser preview.

## What you need

- [Bun](https://bun.sh), or Node 20.19 or newer with npm (`npm install` and `npm run` do the same).
- `splinter-shell` to run the bar. From a repository checkout, `cargo build --release` writes
  `target/release/splinter-shell`; use its full path below if it isn't on your `PATH`.
- Hyprland 0.55 or newer, with the bar running in that session.

## 1. An empty bar

```sh
mkdir my-first-bar
cd my-first-bar
mkdir src
```

`package.json` asks for the two Splinter packages and the tools that build them:

```json package.json
{
  "name": "my-first-bar",
  "version": "0.1.0",
  "private": true,
  "type": "module",
  "scripts": {
    "build": "vite build --config vite.shell.config.ts",
    "typecheck": "svelte-check --tsconfig ./tsconfig.json"
  },
  "dependencies": {
    "@splinter-shell/sdk": "^0.1.0",
    "@splinter-shell/svelte": "^0.1.0"
  },
  "devDependencies": {
    "svelte": "^5.56.1",
    "svelte-check": "^4.6.0",
    "typescript": "^6.0.3",
    "vite": "^8.0.16"
  }
}
```

> **Until the packages are on npm, `bun install` fails** with a 404 for `@splinter-shell/sdk`. From a
> repository checkout, pack them and point `package.json` at the tarballs. In the checkout:
> `bun install --frozen-lockfile && bun run build && mkdir -p ~/splinter-packages && npm pack --pack-destination ~/splinter-packages -w packages/sdk -w packages/svelte`.
> Here, in `my-first-bar`:
> `npm pkg set "dependencies.@splinter-shell/sdk=file:$HOME/splinter-packages/splinter-shell-sdk-0.1.0.tgz" "dependencies.@splinter-shell/svelte=file:$HOME/splinter-packages/splinter-shell-svelte-0.1.0.tgz"`.

```sh
bun install
```

`tsconfig.json` is strict TypeScript. `svelte-check` reads it for the `.svelte` files too:

```json tsconfig.json
{
  "compilerOptions": {
    "target": "ES2022",
    "module": "ESNext",
    "moduleResolution": "bundler",
    "lib": ["ES2022", "DOM"],
    "types": [],
    "strict": true,
    "verbatimModuleSyntax": true,
    "isolatedModules": true,
    "skipLibCheck": true,
    "noEmit": true
  },
  "include": ["src/**/*.ts", "src/**/*.svelte", "vite.config.ts", "vite.shell.config.ts"]
}
```

Splinter runs one JavaScript file, not a dev server. The Vite preset from `@splinter-shell/svelte`
compiles your components with Splinter's own Svelte renderer into `dist/app.js`, and their styles
into `dist/app.css`:

```ts vite.shell.config.ts
// The build Splinter runs: one ES module, dist/app.js, and the components' CSS, dist/app.css.
// `shell.toml` points at both. The preset compiles Svelte with Splinter's own renderer.
import { splinter } from "@splinter-shell/svelte/vite";

export default { plugins: [splinter({ entry: "src/main.ts" })] };
```

`shell.toml` is the manifest. It names the bundle, and declares one surface, `bar`: a strip along
the top edge of every monitor that keeps windows out of its 32 pixels.

```toml shell.toml
# The manifest Splinter reads: `splinter-shell .` in this folder runs it.
# app_id names the folder users put their config in (~/.config/<app_id>/config.toml), the shell's
# socket and the layer-shell namespace.
app_id = "my-first-bar"    # lowercase letters, digits and dashes
name = "My first bar"
version = "0.1.0"

# What `bun run build` writes. Each surface below runs the same bundle; src/main.ts decides
# what to draw on it.
ui = "dist/app.js"
css = ["dist/app.css"]

# One surface is created for every monitor, unless `monitors` lists some.
[surfaces.bar]
layer = "top"
anchor = ["left", "right", "top"]
height = 32
exclusive_zone = 32        # windows keep out of this many pixels
```

`src/main.ts` is the entry. Splinter evaluates the bundle once per surface and calls `start`, with
the monitor the surface is on. The four re-exports are how the host delivers bus events, timers and
frames to your code; a bundle without them doesn't build.

```ts src/main.ts
// The entry Splinter runs once for every surface in shell.toml.
import { mountRoot } from "@splinter-shell/svelte";
import Bar from "./Bar.svelte";

// The host calls these to deliver events, timers and frames. A bundle without them fails to build.
export { busReceive, dispatch, runFrame, runTimers } from "@splinter-shell/svelte";

// `output` is the connector of the monitor this surface is on, such as "DP-1".
export function start(ctx: { root: number; surface: string; output: string | null }): void {
	mountRoot(Bar, ctx.root, { output: ctx.output });
}
```

`src/Bar.svelte` is the bar itself. For now it is an empty coloured strip. Its CSS is ordinary
flexbox, and Svelte scopes it to the component:

```svelte src/Bar.svelte
<script lang="ts">
	// There is one bar per monitor, and Splinter tells each which monitor it is on.
	let { output }: { output: string | null } = $props();
</script>

<div class="bar">
</div>

<style>
	.bar {
		display: flex;
		align-items: center;
		height: 100%;
		padding: 0 12px;
		background: #1e1e2e;
		color: #cdd6f4;
		font-size: 14px;
	}
</style>
```

Build it, then run it in a second terminal. `SPLINTER_DEV=1` makes the running shell reload
`dist/app.js` whenever it changes, so from here on you only run `bun run build` after each step:

```sh
bun run typecheck
bun run build
SPLINTER_DEV=1 splinter-shell .
```

A dark strip appears along the top of each monitor. Stop it with Ctrl-C when you are done.

## 2. Show the workspaces

Splinter publishes what Hyprland reports on **channels**, such as `hyprland.workspaces`. A channel
carries the latest snapshot, so a subscriber gets the current value at once and every change after
it. The SDK types each channel from the Rust schema: `channel("hyprland.wrokspaces")` doesn't
compile.

A component has to unsubscribe when it goes away. This small helper does that, and hands you the
latest payload as Svelte state. Put it in `src/channel.svelte.ts`; the `.svelte` in its name is what
lets it use `$state` and `$effect`:

```ts src/channel.svelte.ts
import { ipc } from "@splinter-shell/sdk";
import type { EventChannel, PayloadOf } from "@splinter-shell/sdk";

/**
 * The latest value on a bus channel, as reactive state. Call it while a component initialises:
 * it subscribes then and unsubscribes when the component goes. `value` is undefined until the
 * first one arrives, and stays so if nothing publishes on the channel (no Hyprland, say).
 */
export function channel<C extends EventChannel>(name: C): { readonly value: PayloadOf<C> | undefined } {
	let value = $state<PayloadOf<C>>();
	$effect(() => ipc.subscribe(name, (payload: PayloadOf<C>) => (value = payload)));
	return {
		get value() {
			return value;
		},
	};
}
```

Now `src/Workspaces.svelte`, first as plain text, one name per workspace:

```svelte src/Workspaces.svelte
<script lang="ts">
	import {
		channel,
	} from "./channel.svelte";

	let { output }: { output: string | null } = $props();

	const workspaces = channel("hyprland.workspaces");

	const mine = $derived(
		(workspaces.value?.workspaces ?? [])
	);
</script>

{#each mine as workspace (workspace.id)}
	{workspace.name}
{/each}
```

`value` is `undefined` until the first payload, hence the `?? []`. The `(workspace.id)` after
`{#each}` is a key: Svelte keeps a workspace's element when the list changes.

Show it in the bar. Add the import to `src/Bar.svelte`, and the component inside `.bar`:

```svelte src/Bar.svelte
	import Workspaces from "./Workspaces.svelte";
```

```svelte src/Bar.svelte
	<Workspaces {output} />
```

Run `bun run typecheck && bun run build`. The running shell reloads, and the strip shows the names of
all your workspaces, such as `1 2 3`. With two monitors, both bars show all of them, and a
scratchpad, a special workspace, shows too. The next step fixes both.

## 3. One bar per monitor

Each workspace says which monitor it is on, and `output` says which monitor this bar is on. Replace
`mine` with the workspaces of this monitor, in order, and without the named and special ones, whose ids are
negative:

```svelte src/Workspaces.svelte
	// Named and special workspaces (the scratchpad) have negative ids. `output` is null when Splinter
	// doesn't know the monitor: show everything then.
	const mine = $derived(
		(workspaces.value?.workspaces ?? [])
			.filter((workspace) => workspace.id > 0 && (output === null || workspace.monitor === output))
			.sort((a, b) => a.id - b.id),
	);
```

Build again: each bar lists only its own monitor's workspaces.

## 4. Buttons and the active workspace

Make each name a button, and style it. This is the markup and CSS of the finished component:

```svelte src/Workspaces.svelte
{#each mine as workspace (workspace.id)}
	<button
		class={look(workspace)}
	>
		{workspace.name}
	</button>
{/each}

<style>
	button {
		min-width: 24px;
		margin-right: 4px;
		padding: 2px 6px;
		border: none;
		border-radius: 6px;
		background: transparent;
		color: inherit;
		font: inherit;
	}
	.empty {
		opacity: 0.5;
	}
	.active {
		background: #89b4fa;
		color: #1e1e2e;
		opacity: 1;
	}
</style>
```

`look` returns the class of a button: `active`, `empty` (no windows) or none. Which workspace is
active needs care with several monitors. The `active` flag on a workspace is true only on the
*focused* monitor, so the other monitor's bar would show no active workspace. Each monitor has its
own active workspace on the `hyprland.monitors` channel, so each bar asks for that. Add the channel
and the two functions above the markup in the `<script>`, and the type import at the top:

```svelte src/Workspaces.svelte
	import type { HyprlandWorkspace } from "@splinter-shell/sdk";
```

```svelte src/Workspaces.svelte
	// `active` on a workspace is true only on the focused monitor, so each bar asks for its own.
	const monitors = channel("hyprland.monitors");
```

```svelte src/Workspaces.svelte
	const activeId = $derived(monitors.value?.monitors.find((monitor) => monitor.name === output)?.active_workspace_id);

	const look = (workspace: HyprlandWorkspace) =>
		workspace.id === activeId || (activeId === undefined && workspace.active)
			? "active"
			: workspace.windows === 0
				? "empty"
				: "";
```

After a build, the active workspace of each bar is highlighted, and workspaces without windows are
dimmed.

## 5. Click to switch

A **command** asks a service to do something and returns a promise. `hyprland.dispatch` runs a
Hyprland dispatcher. Since Hyprland 0.55 a dispatch is a Lua expression and not `workspace 3`.
Commands can fail (Hyprland may not be running), and a bar shouldn't break when one does, so
`channel.svelte.ts` gets a second helper that logs the failure:

```ts src/channel.svelte.ts
/** Sends a command and logs a failure. A bar must not break because Hyprland or PipeWire is missing. */
export function send(request: Promise<unknown>): void {
	request.catch((error: unknown) => console.warn(error instanceof Error ? error.message : error));
}
```

In `src/Workspaces.svelte`, import it and `ipc`, add `show`, and give the button an `onclick`. This
is the file as it ends, the one `first-bar/` holds:

```svelte src/Workspaces.svelte
<script lang="ts">
	import { ipc } from "@splinter-shell/sdk";
	import type { HyprlandWorkspace } from "@splinter-shell/sdk";
	import {
		channel,
		send,
	} from "./channel.svelte";

	let { output }: { output: string | null } = $props();

	const workspaces = channel("hyprland.workspaces");
	// `active` on a workspace is true only on the focused monitor, so each bar asks for its own.
	const monitors = channel("hyprland.monitors");

	// Named and special workspaces (the scratchpad) have negative ids. `output` is null when Splinter
	// doesn't know the monitor: show everything then.
	const mine = $derived(
		(workspaces.value?.workspaces ?? [])
			.filter((workspace) => workspace.id > 0 && (output === null || workspace.monitor === output))
			.sort((a, b) => a.id - b.id),
	);
	const activeId = $derived(monitors.value?.monitors.find((monitor) => monitor.name === output)?.active_workspace_id);

	const look = (workspace: HyprlandWorkspace) =>
		workspace.id === activeId || (activeId === undefined && workspace.active)
			? "active"
			: workspace.windows === 0
				? "empty"
				: "";

	// Hyprland 0.55 and later read dispatches as Lua, not as "workspace 3".
	const show = (id: number) => send(ipc.command("hyprland.dispatch", { cmd: `hl.dsp.focus({ workspace = ${id} })` }));
</script>

{#each mine as workspace (workspace.id)}
	<button
		class={look(workspace)}
		onclick={() => show(workspace.id)}
	>
		{workspace.name}
	</button>
{/each}
```

(The `<style>` block is the one from step 4.) And `src/Bar.svelte` as it ends:

```svelte src/Bar.svelte
<script lang="ts">
	import Workspaces from "./Workspaces.svelte";

	// There is one bar per monitor, and Splinter tells each which monitor it is on.
	let { output }: { output: string | null } = $props();
</script>

<div class="bar">
	<Workspaces {output} />
</div>
```

Build and run once more, and click a workspace: Hyprland switches to it, and the highlight follows.

## 6. What Blitz won't do

Splinter draws your DOM with Blitz, not with a browser, and a few things a web author expects are
missing. The ones you meet first, from
[the full list](../dom-elements-and-gaps.md) and [the SDK doc](../sdk.md#what-authors-give-up-blitz--custom-renderer):

- **Svelte:** `transition:`, `in:` and `out:` don't compile (use CSS `transition` and `@keyframes`);
  `bind:` works only as `bind:this` (use `oninput`); `<svelte:window>`, `<svelte:document>` and
  `{@html}` aren't available.
- **No `Intl`.** `toLocaleTimeString` and `toLocaleDateString` ignore their options and return the
  wrong text without an error. Format dates and times by hand, as `templates/shell`'s clock does.
- **CSS and DOM:** `writing-mode`, `filter` and `backdrop-filter` do nothing, there are no hover
  media queries, no `transitionend` or `animationend`, no capture phase, and `preventDefault()`
  doesn't cancel default actions.
- **Images and SVG:** no `fetch`, canvas or WebGL; `<img>` and `background-image` don't load local
  files; in inline SVG only `<path>` draws (`<circle>`, `<rect>` and `<line>` are blank), and
  `var()` doesn't work in `fill` or `stroke`.
- **Measuring:** `getBoundingClientRect()` works; `offsetWidth`, `clientWidth` and
  `getComputedStyle` don't exist. There is no `ResizeObserver`, `IntersectionObserver` or
  `scrollIntoView`; calling one throws.
- A surface clips its content, so a `box-shadow` stops at the surface's edge.

## Where next

Copy [`templates/shell`](../../templates/shell) for a bar with a clock, a volume control, `[settings]`
that users can override in their own config, a browser preview and a live-reload loop. It keeps the
file names of this guide.
Read [the SDK doc](../sdk.md) for plugins and the bus, [config.md](../config.md) for every
`shell.toml` key, and [services.md](../services.md) for the channels you can subscribe to.
