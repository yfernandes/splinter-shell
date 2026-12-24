# sdk

`@splinter-shell/sdk`: the TypeScript package shell authors import.

Contents (spec: `../../docs/sdk.md`):

- bus client (`IpcClient`, `Store`, generated channel types, fixtures), from zig-shell `sdk/`
- plugin client (`plugin()`, `PluginError`): a plugin's public state, events and commands
- DOM host env (timers, `requestAnimationFrame`, element facade), from blitz-spike `js/src/host-env.ts`

The Svelte renderer and Vite preset live in `@splinter-shell/svelte`.

## Versions

The daemon and every `@splinter-shell` package share one version, and a release bumps them together. `cargo test -p splinter --test version` checks that every `packages/*/package.json` matches the Cargo workspace version.

## Elements Splinter adds

### `<merged-shape>`

Fills the outline of a set of panels as one liquid shape: panels that come close flow into each
other, and into an optional frame around the screen. It follows the panels as they move, CSS
transitions included, without running any JS.

```html
<div class="screen">
  <merged-shape members=".panel" blend="32" frame="10" frame-radius="25" />
  <div class="panel launcher">…</div>
  <div class="panel sidebar" merge-exclude=".launcher">…</div>
</div>
```

```css
merged-shape { color: var(--surface); }
.panel { position: absolute; border-radius: 28px; transition: transform 0.4s; }
```

| On `<merged-shape>` | Meaning |
| --- | --- |
| `members` | CSS selector for the panels, anywhere in the same surface. At most 64 are drawn. |
| `blend` | Radius of the joints, and the distance at which panels start to join. Default 0: none. |
| `frame` | Thickness of a border along the element's edges, one to four numbers as in CSS (top, right, bottom, left). Leave it out for no frame. |
| `frame-radius` | Corner radius of the frame's hole. |
| CSS `color` | The fill, with alpha. It can be a variable or a transition. |

| On a member | Meaning |
| --- | --- |
| its border box | The panel's shape. Add `padding` for room around the content. |
| CSS `border-radius` | Per corner, at most half the shorter side. An elliptical corner counts as round. |
| CSS `transform` | Moves, squashes, stretches, turns or skews the shape, on the member or an ancestor. |
| `merge-exclude` | CSS selector for members this one doesn't join. Naming one side of a pair is enough. |

Lengths are CSS pixels, written `10` or `10px`. A mistake is logged once and that attribute ignored.

- **Order.** It is painted like any element, so put it before the panels, and position them. By
  default it covers its containing block and ignores the pointer. Don't give it padding or a border.
- **Panels need no background.** The shape is their background.
- **Position counts, visibility doesn't.** A panel with `opacity: 0` still shapes the outline. Hide
  one by sliding it past the element's edge, or with `display: none`.
- **A panel that slides into the frame** pulls that side's edge back with it until it is off screen.
  This hardly shows with a side thinner than about a third of `blend`.
- **Gaps thinner than 4 pixels** can stay filled.
- **Cost.** The outline is worked out only in frames where a member moved, or an attribute changed.
  Each such frame repaints the whole surface: see `metrics/runs/laptop/w2-14-merged-shape/`.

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

Found porting the remaining popouts and the tray menu (W2-12), on a live surface (release build, Vello CPU, scale 1):

| Gap | What fails | How it shows | Workaround used |
| --- | ---------- | ------------ | --------------- |
| Visually hidden `<input>` is drawn | A checkbox with Tailwind's `sr-only` (`position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0)`) is still drawn, as a native white square, and still takes room in its parent's flow. | The switch in the Bluetooth popout showed a white square in the corner of its track, and its thumb sat a line lower and was cut off by the track's `overflow: hidden`. | Cover the label with the input (`position: absolute; inset: 0; opacity: 0`): it still takes the click and draws nothing. |
| An undefined `var()` background is transparent | Not Blitz-specific, but easy to miss: the switch asks for `--m3-t-surface-container-highest-l1`, which nothing sets. | The unchecked track was invisible. | `src/splinter/theme-variables.ts` sets the layers it reads. |
| Nothing says a panel changed size | With no `ResizeObserver` (see above) and no layout event, a popup page can't know that a list or menu grew. | A popup sized once stays that size: a menu that gains an entry, or a submenu, is cut off. | The page measures again whenever the state its content reads changes (`layoutKey` in svelte-shell's `bar-live.ts`) and asks with `shell.popup.resize`. |
