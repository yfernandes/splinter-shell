# Splinter

A framework for writing Wayland shells in TypeScript. Shells run as Svelte (custom renderer) on
QuickJS, laid out and painted by Blitz and Vello, on native layer-shell surfaces, all in one
Rust process. System services reach the UI over one typed bus.

Runtime development is in progress. Plugin hosting is planned for Wave 2.

- [Architecture](docs/architecture.md)
- [Services](docs/services.md) and [crate picks](docs/dependencies.md)
- [Author API: SDK, DOM, Lua, CLI](docs/sdk.md)
- [Build your first bar](docs/guide/first-bar.md)
- [Write a plugin](docs/guide/plugin-protocol.md)
- [Extension recipes: Lua, plugins, `ctl` and key binds](docs/guide/extension-recipes.md)
- [Starter shell to copy](templates/shell/README.md)
- [Manifest and config](docs/config.md)
- [Plugin hosting and SPP integration](docs/plugins.md)
- [Migration from zig-shell and blitz-spike](docs/migration.md)
- [Roadmap, open decisions, risks](docs/roadmap.md)

```sh
cargo build
```

## Licence

The host, meaning the Rust crates and everything not listed below, is [GPL-3.0-only](LICENSE). What
shell authors bundle or copy is MIT, so a shell can have any licence:

- [`packages/sdk`](packages/sdk/LICENSE) and [`packages/svelte`](packages/svelte/LICENSE)
- [`templates/shell`](templates/shell/LICENSE), [`examples`](examples/LICENSE) and
  [`docs/guide`](docs/guide/LICENSE)
