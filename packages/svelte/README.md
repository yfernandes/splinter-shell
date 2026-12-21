# svelte

`@splinter-shell/svelte`: Svelte's custom renderer on the Splinter DOM host API, and a Vite preset
that builds a shell into the bundle the host evaluates. Spec: `../../docs/sdk.md`.

## Use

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

`vite build` writes `dist/app.js`, one ES module with no imports, and `dist/app.css` with the
components' scoped CSS (the host injects it as a `<style>` element). The build fails if the entry
does not export `start`, `dispatch`, `runTimers`, `runFrame` and `busReceive`.

Options: `entry` (required), `outDir` (`dist`), `fileName` (`app`), `runes` (`true`). Svelte is
compiled with `experimental.customRenderer` pointing at this package's renderer, so components need
no `<svelte:options>`. Keep `svelte` and `vite` as dependencies of the shell.

## What authors give up (Blitz + custom renderer)

Svelte features the custom renderer can't compile:

- `transition:`, `in:`, `out:`: use CSS `transition` / `@keyframes` (both work)
- `bind:` on elements except `bind:this`: use an explicit `oninput`
- `svelte:window`, `svelte:document`: use the window listeners from `@splinter-shell/sdk/dom`
- `{@html}`

Blitz gaps found so far (workarounds in `blitz-spike/docs/results.md`):

- `writing-mode` paints horizontally: rotate the text inside a clipping box
- CSS `filter` doesn't paint
- CSS variables in inline SVG fills paint black: pass literal colours
- media queries report no hover support: write plain `:hover` selectors
- `transitionend` and `animationend` never fire: use timers
- `preventDefault()` cancels only `keydown` actions, not Blitz's pointer actions; there is no capture phase
- QuickJS has no `Intl` (so no `toLocaleTimeString`)
- no `fetch`, WebGL or canvas
- text input: no undo, `type="password"` shows the text, `placeholder` isn't painted

Update this list as Blitz moves.

## Tests

`bun test` builds the shell in `test/shell` with the preset and checks the bundle's exports. The
same shell, built into `crates/splinter-ui/tests/svelte/bundle.js`, runs under the real host in
`cargo test -p splinter-ui` (rebuild with `bun crates/splinter-ui/tests/svelte/build.ts`).
