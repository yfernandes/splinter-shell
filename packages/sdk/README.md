# sdk

`@splinter-shell/sdk`: the TypeScript package shell authors import.

Contents (spec: `../../docs/sdk.md`):

- bus client (`IpcClient`, `Store`, generated channel types, fixtures), from zig-shell `sdk/`
- DOM host env (timers, `requestAnimationFrame`, element facade), from blitz-spike `js/src/host-env.ts`

The Svelte renderer and Vite preset live in `@splinter-shell/svelte`.

## Versions

The daemon and every `@splinter-shell` package share one version, and a release bumps them together. `cargo test -p splinter --test version` checks that every `packages/*/package.json` matches the Cargo workspace version.

## Blitz gaps

What a shell author hits on Splinter that a browser does not have. Older entries (`writing-mode`,
CSS `filter`, hover media queries, `transitionend`/`animationend`, `preventDefault()` on default
actions, capture phase, `Intl`, no `fetch`/WebGL/canvas) are in `docs/sdk.md` → What authors give up
and `blitz-spike/docs/results.md`. The entries below were found porting the svelte-shell dashboard
(W1-26), each with a minimal case on a live surface (debug `splinter-shell`, Vello CPU).

| Gap | What fails | How it shows | Workaround used |
| --- | ---------- | ------------ | --------------- |
| No local images | `<img src="/abs/path.png">`, `<img src="file:///abs/path.png">`, and `background-image: url(/abs/path.png)` (also `url(file://…)`) load nothing: no net or file provider. | Nothing is drawn; neither `load` nor `error` fires on the `<img>`, so an `onerror` fallback never runs. Album art (`media.players` → `art_url`), tray icon files, the user's profile picture. | Don't load: pick a glyph or placeholder up front (tray: a glyph from the title and file name; media: the art placeholder; profile: a plain badge). Don't rely on `onerror`. |
| Only `<path>` draws in inline SVG | `<circle>`, `<ellipse>`, `<rect>`, `<polygon>` and `<line>` render nothing (fill or stroke). A `<path>` with the same geometry, e.g. an `A` arc circle, draws, with `stroke-dasharray` and `stroke-dashoffset`. | Gauges, progress rings and sparklines are blank; no warning in the log. | Draw every shape as a path: `circlePath(cx, cy, r)` in `src/lib/utils/svg.ts` (starts at 3 o'clock, clockwise, so dash offsets match `<circle>`); `<line>` becomes `M x1 y1 L x2 y2`. |
| `var()` in SVG `stroke` | The existing "CSS variables in SVG fills" gap also covers `stroke`: `stroke="var(--x)"` is dropped (usvg log: `Failed to parse stroke value … Fallback to no stroke`); a `fill` falls back to black. | Rings and arcs invisible, logos black. | Literal colours from the theme palette (`theme.palette.m3primary`) in SVG attributes. |
| Element metrics missing | The element handle has `getBoundingClientRect()` but `offsetLeft`, `offsetWidth`, `clientWidth`, `clientHeight` are `undefined`. `getComputedStyle` is not defined either. | `` `${el.offsetLeft}px` `` is `"undefinedpx"`, so a style is invalid and an indicator has no width; `el.clientWidth || 100` silently takes the default. | Read `getBoundingClientRect()` after layout, or compute from the layout in CSS (`calc()` from the item count) instead of measuring. |
| No `ResizeObserver` or `IntersectionObserver` | `typeof ResizeObserver === "undefined"`; `new ResizeObserver(…)` throws `ReferenceError`. | The throw happens inside a Svelte effect: the flush stops (`microtask threw: ResizeObserver is not defined` in the log) and later effects in that flush don't run, so the component may be half set up. | Guard with `typeof ResizeObserver === "undefined"` and use the size read once at mount (or `getBoundingClientRect()`). |
| No `scrollIntoView` | `el.scrollIntoView` is `undefined`; calling it throws `TypeError`. | A lyric list or any "keep the active row in view" effect throws on the first change. | Guard it, or scroll by setting the container's `scrollTop` (not needed for the dashboard: it has no lyrics yet). |
| `toLocale*String` ignores its options | Without `Intl`, `new Date(2026, 11, 23).toLocaleDateString("en-US", { month: "long", year: "numeric" })` returns `12/23/2026`, and `toLocaleTimeString([], { hour: "2-digit", hour12: false })` returns `09:05:00 AM`. | Wrong text, no error. Part of the `Intl` gap, but it fails silently. | Format dates by hand (`src/lib/modules/dashboard/format.ts`, month and weekday name tables). |

Found porting the bar popouts (W2-01), on a live surface (release build, Vello CPU, scale 1). A page
of clipping and stacking cases drew like a browser: `overflow: hidden` with and without
`border-radius`, nested, inside a transformed and translucent box, over absolute and transformed
children, an absolute child whose containing block is outside the clip, `position: fixed`, `z-index`
order between siblings and nested stacking contexts. These didn't:

| Gap | What fails | How it shows | Workaround used |
| --- | ---------- | ------------ | --------------- |
| Negative `z-index` covers text | A `z-index: -1` child paints above the inline text of its stacking context's root. A browser paints it below that text, above the background. | The text disappears. | Not needed by the popouts. Put the text in a positioned element, or the backdrop first in document order without a negative `z-index`. |
| `backdrop-filter` | `backdrop-filter: blur(…)` does nothing, as `filter` does. | A translucent panel shows what is behind it sharp. | Keep the panel nearly opaque (the popouts use 95%). |
| A surface clips its page | Not a Blitz bug, but new to web authors: `box-shadow` and overflow end at the surface's edge. | A panel as large as its surface shows a cut, square shadow behind its round corners. | No shadow on the popouts. Otherwise make the surface larger than the panel. |
