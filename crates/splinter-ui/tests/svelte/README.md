# Svelte test fixture

A real Svelte shell (`packages/svelte/test/shell`) built with the `@splinter-shell/svelte/vite`
preset, for the Svelte tests of the JS host (`src/js/svelte_tests.rs`). The tests read the committed
`bundle.js` and `style.css`, so `cargo test` needs no Bun or `node_modules`.

- Both files are generated. After changing the shell, the preset, the renderer or the SDK, run
  `bun crates/splinter-ui/tests/svelte/build.ts`. A test fails when the bundle is stale.
- The sources live in the package because Svelte and Vite resolve from its `node_modules`. The
  package's own tests build the same shell and check its exports.
