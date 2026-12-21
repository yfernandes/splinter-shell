# W0: Runtime

> The walking skeleton: a shell directory goes in, surfaces on every monitor come out, and one typed bus connects everything.

## Goal

A shell loads from `shell.toml` and runs on live `shell.monitors`.

## Scope

- Blitz host moved out of the spike into `splinter-ui`.
- Config: structs, paths, loading, layering, reload.
- Bus: envelope, schema, broker, services thread, socket, `splinter-shell ctl`.
- SDK package, dev reload, logs, metrics scripts, minimal example.

## Decisions

- D-02, D-03, D-04, D-01 and D-06 each block one small task. Everything else depends on that task, not on the decision.
- The broker stays on the main thread; services run on one tokio thread.
- Move the spike code first, then split it.
- `identify` and `ext.*` wait for wave 2.

## Exit criteria

- [ ] svelte-shell's bar and OSD run from a `shell.toml`, on every monitor, with live `shell.monitors` and fixtures for the rest.
- [ ] ≤ 230 MB PSS with 2 monitors on Vello CPU, and idle wakeups near zero.

## Tasks

In delivery order. `needs-info` tasks name what they wait for. `./task next` does not check dependencies: an agent has to check "After" in the issue before claiming.

- [x] [W0-01](done/2026-12-17-w0-01-workspace-dependencies-and-crate-scaffolding.md) Workspace dependencies and crate scaffolding — `c1`, done
- [x] [W0-02](done/2026-12-17-w0-02-envelope-codec-and-channel-names.md) Envelope codec and channel names — `c1`, done
- [x] [W0-03](done/2026-12-17-w0-03-schema-registry-and-shell-channels.md) Schema registry and shell channels — `c2`, done
- [x] [W0-04](done/2026-12-18-w0-04-broker-core.md) Broker core — `c2`, done
- [x] [W0-05](done/2026-12-21-w0-05-subscriber-counts-and-service-hooks.md) Subscriber counts and service hooks — `c2`, done
- [x] [W0-06](done/2026-12-18-w0-06-generated-typescript-channel-types.md) Generated TypeScript channel types — `c2`, done
- [x] [W0-07](done/2026-12-18-w0-07-sdk-package-scaffold.md) SDK package scaffold — `c1`, done
- [x] [W0-08](done/2026-12-18-w0-08-sdk-bus-client-on-the-host-transport.md) SDK bus client on the host transport — `c1`, done
- [x] [W0-09](done/2026-12-18-w0-09-sdk-dom-host-environment.md) SDK DOM host environment — `c1`, done
- [x] [W0-10](done/2026-12-21-w0-10-sdk-svelte-renderer-and-vite-preset.md) SDK Svelte renderer and Vite preset — `c2`, done
- [x] [W0-11](done/2026-12-21-w0-11-move-the-js-host-and-renderers-into-splinter-ui.md) Move the JS host and renderers into splinter-ui — `c3`, done
- [x] [W0-12](done/2026-12-21-w0-12-split-the-spike-main-into-surface-modules.md) Split the spike main into surface modules — `c3`, `live-session`, done
- [x] [W0-13](done/2026-12-21-w0-13-bus-bridge-in-the-js-host.md) Bus bridge in the JS host — `c3`, done
- [x] [W0-14](done/2026-12-18-w0-14-config-structs-and-validation.md) Config structs and validation — `c1`, done
- [x] [W0-15](done/2026-12-18-w0-15-config-paths-and-shell-resolution.md) Config paths and shell resolution — `c1`, done
- [x] [W0-16](done/2026-12-18-w0-16-manifest-file-loading.md) Manifest file loading — `c1`, done
- [x] [W0-17](done/2026-12-18-w0-17-config-layering-and-merge.md) Config layering and merge — `c1`, done
- [x] [W0-18](done/2026-12-21-w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx — `c3`, done
- [ ] [W0-19](w0-19-binary-wiring-and-main-loop.md) Binary wiring and main loop — `c3`, `live-session`, ready-for-agent
- [ ] [W0-20](w0-20-surfaces-from-config-on-every-output.md) Surfaces from config on every output — `c3`, `live-session`, ready-for-agent
- [ ] [W0-21](w0-21-monitors-channel.md) Monitors channel — `c2`, `live-session`, ready-for-agent
- [ ] [W0-22](w0-22-surface-control-commands.md) Surface control commands — `c2`, `live-session`, ready-for-agent
- [ ] [W0-23](w0-23-output-scale-support.md) Output scale support — `c3`, `live-session`, needs-info
- [ ] [W0-24](w0-24-ipc-socket-server.md) IPC socket server — `c2`, ready-for-agent
- [ ] [W0-25](w0-25-splinter-ctl-get-sub-and-cmd.md) Splinter ctl get sub and cmd — `c2`, ready-for-agent
- [ ] [W0-26](w0-26-config-reload.md) Config reload — `c3`, `live-session`, needs-info
- [ ] [W0-27](w0-27-dev-bundle-watcher.md) Dev bundle watcher — `c2`, ready-for-agent
- [ ] [W0-28](w0-28-tracing-logs.md) Tracing logs — `c1`, ready-for-agent
- [ ] [W0-29](w0-29-dev-reload-of-surfaces.md) Dev reload of surfaces — `c3`, `live-session`, ready-for-agent
- [x] [W0-30](done/2026-12-17-w0-30-metrics-scripts.md) Metrics scripts — `c1`, done
- [ ] [W0-31](w0-31-minimal-example-shell.md) Minimal example shell — `c2`, ready-for-agent
- [ ] [W0-32](w0-32-run-the-svelte-shell-bar-and-osd.md) Run the svelte-shell bar and OSD — `c2`, `live-session`, ready-for-agent
- [ ] [W0-33](w0-33-large-and-scaled-surface-check.md) Large and scaled surface check — `human`, `live-session`, ready-for-human
- [ ] [W0-34](w0-34-wave-0-exit-and-memory-gate.md) Wave 0 exit and memory gate — `human`, `live-session`, ready-for-human
- [x] [W0-35](done/2026-12-18-w0-35-shared-ui-state-channel.md) Shared UI state channel — `c1`, done
- [ ] [W0-36](w0-36-js-crash-restart.md) JS crash restart — `c3`, `live-session`, ready-for-agent
- [ ] [W0-37](w0-37-generic-payload-types-in-the-ts-generator.md) Generic payload types in the TS generator — ready-for-agent
