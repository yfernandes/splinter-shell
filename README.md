# Splinter

A framework for writing Wayland shells in TypeScript. Shells run as Svelte (custom renderer) on
QuickJS, laid out and painted by Blitz and Vello, on native layer-shell surfaces, all in one
Rust process. System services reach the UI over one typed bus.

Status: specs and an empty workspace. Nothing runs yet.

- [Architecture](docs/architecture.md)
- [Services](docs/services.md) and [crate picks](docs/dependencies.md)
- [Author API: SDK, DOM, Lua, CLI](docs/sdk.md)
- [Manifest and config](docs/config.md)
- [Migration from zig-shell and blitz-spike](docs/migration.md)
- [Roadmap, open decisions, risks](docs/roadmap.md)

```sh
cargo build
```
