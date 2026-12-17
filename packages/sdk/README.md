# sdk

`@splinter-shell/sdk`: the TypeScript package shell authors import. Empty until wave 0.

Planned contents (spec: `../../docs/sdk.md`):

- bus client (`IpcClient`, `Store`, generated channel types, fixtures), from zig-shell `sdk/`
- DOM host env (timers, `requestAnimationFrame`, element facade), from blitz-spike `js/src/host-env.ts`

The Svelte renderer and Vite preset live in `@splinter-shell/svelte`.

## Versions

The daemon and every `@splinter-shell` package share one version, and a release bumps them together. `cargo test -p splinter --test version` checks that every `packages/*/package.json` matches the Cargo workspace version.
