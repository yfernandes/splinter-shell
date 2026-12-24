# @splinter-shell/sdk

The TypeScript package shell authors import when writing a shell for [Splinter](https://github.com/yfernandes/splinter-shell), a framework for Wayland shells.

- `@splinter-shell/sdk`: the bus client (`IpcClient`, `store()`), generated channel types and the plugin client (`plugin()`)
- `@splinter-shell/sdk/fixtures`: typed fixture payloads for mock mode
- `@splinter-shell/sdk/dom`: the host environment (timers, `requestAnimationFrame`, window listeners) a shell bundle needs inside Splinter's host

It does not depend on any UI framework. Svelte support is in `@splinter-shell/svelte`.

## Install

```sh
npm install @splinter-shell/sdk
```

## Example

```ts
import { ipc, store } from "@splinter-shell/sdk";

// `shell.monitors` is a snapshot of the connected outputs, republished on every change.
const monitors = store(ipc, "shell.monitors");
monitors.on((value) => console.log(value.monitors.length, "monitors"));
```

## Documentation

- [TypeScript SDK](https://github.com/yfernandes/splinter-shell/blob/master/docs/sdk.md)
- [Shell DOM: elements Splinter adds and Blitz gaps](https://github.com/yfernandes/splinter-shell/blob/master/docs/dom-elements-and-gaps.md)

## Versions

The daemon and every `@splinter-shell` package share one version, and a release bumps them together. `cargo test -p splinter --test version` checks that every `packages/*/package.json` matches the Cargo workspace version, and that `@splinter-shell/svelte` asks for that SDK version as a peer dependency.
