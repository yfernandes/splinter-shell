# W2: Surfaces and extension

> Popouts, session actions and plugins. The Lua tasks are listed here but start after wave 3.

## Goal

Bar popouts and tray menus work, and plugins use the same bus as the UI.

## Scope

- PORT-02 from `../blitz-spike/tasks/issues/port/`, then the popup commands.
- logind session actions, do not disturb.
- Lua config and bus access (W2-06 to W2-08): moved to after wave 3 by D-07.
- Plugin protocol and supervisor.

## Decisions

- Popups are an `xdg_popup` without a grab over a click-catching layer surface (D-10, decided 2026-12-24); W2-02 builds it.
- `shell.surface.claim_edge` is here because the roadmap does not list it in wave 0.
- Lua is for config and ricing, not the plugin runtime.

## Exit criteria

- [x] Bar popouts and tray menus work.
- [x] A Python plugin runs against the live bus.
- [x] ≤ 230 MB PSS with 2 monitors on Vello CPU, and idle wakeups near zero.

## Tasks

In delivery order. `needs-info` tasks name what they wait for. `./task next` does not check dependencies: an agent has to check "After" in the issue before claiming.

- [x] [W2-01](done/2026-12-24-w2-01-port-02-bar-popouts.md) PORT-02 Bar popouts — `c3`, `live-session`, done
- [x] [W2-02](done/2026-12-24-w2-02-popup-commands.md) Popup commands — `c3`, `live-session`, done
- [x] [W2-03](done/2026-12-24-w2-03-edge-claim-command.md) Edge claim command — `c2`, `live-session`, done
- [x] [W2-04](done/2026-12-24-w2-04-session-actions-service.md) Session actions service — `c2`, `live-session`, done
- [x] [W2-05](done/2026-12-24-w2-05-do-not-disturb-and-clear.md) Do not disturb and clear — `c2`, done
- [ ] [W2-06](w2-06-lua-runtime-and-config-layer.md) Lua runtime and config layer — `c2`, ready-for-agent, after wave 3
- [ ] [W2-07](w2-07-lua-state-and-subscribe.md) Lua state and subscribe — `c2`, ready-for-agent, after wave 3
- [ ] [W2-08](w2-08-lua-command.md) Lua command — `c2`, ready-for-agent, after wave 3
- [x] [W2-09](done/2026-12-24-w2-09-plugin-identity-in-the-broker.md) Plugin identity in the broker — `c2`, done
- [x] [W2-10](done/2026-12-24-w2-10-plugin-supervisor.md) Plugin supervisor — `c2`, done
- [x] [W2-11](done/2026-12-24-w2-11-hello-plugin-example.md) Hello plugin example — `c1`, done
- [x] [W2-12](done/2026-12-24-w2-12-svelte-shell-popouts-and-tray-menus.md) Svelte-shell popouts and tray menus — `c2`, `live-session`, done
- [x] [W2-13](done/2026-12-24-w2-13-wave-2-exit-and-memory-gate.md) Wave 2 exit and memory gate — `human`, `live-session`, done
- [x] [W2-14](done/2026-12-24-w2-14-merged-shape-element.md) Merged shape element — `c3`, done
- [x] [W2-15](done/2026-12-24-w2-15-spp-package-resolution-and-config-migration.md) SPP package resolution and config migration — done
- [x] [W2-16](done/2026-12-24-w2-16-spp-frontend-bridge-and-transient-events.md) SPP frontend bridge and transient events — done
