# @splinter-shell/svelte

Svelte for [Splinter](https://github.com/yfernandes/splinter-shell) shells: a custom renderer on Splinter's DOM host API, and a Vite preset that builds a shell into the single ES module the host evaluates.

- `@splinter-shell/svelte`: `mountRoot()` and the host hooks (`dispatch`, `runFrame`, `runTimers`, `busReceive`) a shell entry re-exports
- `@splinter-shell/svelte/vite`: the `splinter()` Vite preset

## Install

```sh
npm install @splinter-shell/svelte @splinter-shell/sdk svelte vite
```

`@splinter-shell/sdk`, `svelte` and `vite` are peer dependencies. Node 20.19 or newer runs the preset.

## Example

`vite.config.ts`:

```ts
import { splinter } from "@splinter-shell/svelte/vite";

export default { plugins: [splinter({ entry: "src/main.ts" })] };
```

`src/main.ts`, the shell entry:

```ts
import { mountRoot } from "@splinter-shell/svelte";
import Bar from "./Bar.svelte";

export { busReceive, dispatch, runFrame, runTimers } from "@splinter-shell/svelte";

export function start(ctx: { root: number; surface: string; output: string | null }): void {
	mountRoot(Bar, ctx.root, { output: ctx.output });
}
```

`vite build` writes `dist/app.js`, one ES module with no imports, and `dist/app.css` with the components' scoped CSS. The build fails if the entry does not export `start`, `dispatch`, `runTimers`, `runFrame` and `busReceive`.

Options: `entry` (required), `outDir` (`dist`), `fileName` (`app`), `runes` (`true`).

The renderer can't compile `transition:`, `in:`, `out:`, `bind:` on elements (except `bind:this`), `svelte:window`, `svelte:document` or `{@html}`.

## Documentation

- [TypeScript SDK](https://github.com/yfernandes/splinter-shell/blob/master/docs/sdk.md), including what authors give up on the Blitz renderer
- [Shell DOM: elements Splinter adds and Blitz gaps](https://github.com/yfernandes/splinter-shell/blob/master/docs/dom-elements-and-gaps.md)
