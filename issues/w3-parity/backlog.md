# W3: Parity

> Everything zig-shell still does that Splinter does not, then the things it never did.

## Goal

Every Caelestia feature is covered by the core or possible as a plugin, and zig-shell is archived.

## Scope

- Wayland: toplevels, idle, idle inhibitor, screen capture, session lock.
- Auth: PAM, polkit, greetd, and the svelte-shell lock screen.
- apps, fs, image cache.
- Per-app audio streams.
- Dropped by D-13, now possible plugins: lyrics, recorder, game mode, visualizer, beat (W3-19 to W3-27, marked `wontfix`).
- Hyprland keyboards and options, GPU, temperatures, network usage.

## Decisions

- Parsers that a crate replaces are not ported: `greetd/ipc.zig`, `desktop_entry.zig` (except `processExec`), most of `sysstat/parser.zig`.
- Unlocking always needs a successful `auth.result`.
- Payloads for new channels are proposed in W3-03 and reviewed before use.

## Exit criteria

- [ ] Every Caelestia feature is covered by the core or possible as a plugin (W3-33).
- [ ] The lock screen works in svelte-shell.
- [ ] ≤ 230 MB PSS with 2 monitors on Vello CPU, and idle wakeups near zero.
- [ ] zig-shell is archived.

## Tasks

In delivery order. `needs-info` tasks name what they wait for. `./task next` does not check dependencies: an agent has to check "After" in the issue before claiming.

- [x] [W3-01](done/2026-12-24-w3-01-schema-for-toplevels-idle-and-auth.md) Schema for toplevels idle and auth — `c1`, done
- [x] [W3-02](done/2026-12-18-w3-02-schema-for-desktop-and-media-services.md) Schema for desktop and media services — `c1`, done
- [x] [W3-03](done/2026-12-24-w3-03-schema-for-channels-new-in-splinter.md) Schema for channels new in Splinter — `c2`, done
- [x] [W3-04](done/2026-12-24-w3-04-toplevels.md) Toplevels — `c2`, `live-session`, done
- [x] [W3-05](done/2026-12-24-w3-05-idle-state.md) Idle state — `c2`, `live-session`, done
- [x] [W3-06](done/2026-12-24-w3-06-idle-inhibitor.md) Idle inhibitor — `c2`, `live-session`, done
- [ ] [W3-07](w3-07-screen-capture.md) Screen capture — `c2`, `live-session`, merged, ready-for-human
- [x] [W3-08](done/2026-12-24-w3-08-pam-conversation-reducer-and-frames.md) PAM conversation reducer and frames — `c1`, done
- [ ] [W3-09](w3-09-pam-authentication-service.md) PAM authentication service — `c3`, `live-session`, merged, ready-for-human
- [ ] [W3-10](w3-10-session-lock.md) Session lock — `c3`, `live-session`, merged, ready-for-human
- [x] [W3-11](done/2026-12-24-w3-11-polkit-request-reducer.md) Polkit request reducer — `c1`, done
- [ ] [W3-12](w3-12-polkit-agent.md) Polkit agent — `c3`, `live-session`, merged, ready-for-human
- [x] [W3-13](done/2026-12-24-w3-13-greetd-reducer.md) Greetd reducer — `c1`, done
- [x] [W3-14](done/2026-12-24-w3-14-greetd-service.md) Greetd service — `c2`, done
- [x] [W3-15](done/2026-12-18-w3-15-app-sorting-and-exec-parsing.md) App sorting and exec parsing — `c1`, done
- [x] [W3-16](done/2026-12-24-w3-16-app-index-and-launch.md) App index and launch — `c2`, done
- [x] [W3-17](done/2026-12-24-w3-17-filesystem-service.md) Filesystem service — `c2`, done
- [x] [W3-18](done/2026-12-24-w3-18-image-cache.md) Image cache — `c2`, done
- [x] [W3-28](done/2026-12-24-w3-28-per-app-audio-streams.md) Per-app audio streams — `c2`, `live-session`, done
- [ ] [W3-29](w3-29-hyprland-keyboards-and-options.md) Hyprland keyboards and options — `c2`, `live-session`, merged, ready-for-human
- [x] [W3-30](done/2026-12-24-w3-30-gpu-and-temperature-stats.md) GPU and temperature stats — `c2`, done
- [x] [W3-31](done/2026-12-24-w3-31-network-usage-stats.md) Network usage stats — `c2`, done
- [ ] [W3-32](w3-32-svelte-shell-lock-screen.md) Svelte-shell lock screen — `c2`, `live-session`, merged, ready-for-human
- [x] [W3-33](done/2026-12-24-w3-33-channel-parity-test.md) Channel parity test (now: feature coverage) — `c2`, done
- [ ] [W3-34](w3-34-wave-3-exit-and-memory-gate.md) Wave 3 exit and memory gate — `human`, `live-session`, ready-for-human
- [ ] [W3-35](w3-35-archive-zig-shell-and-blitz-spike.md) Archive zig-shell and blitz-spike — `human`, ready-for-human
- [ ] [W3-36](w3-36-optional-confirmation-before-removing-a-bluetooth-pairing.md) Optional confirmation before removing a Bluetooth pairing — `c2`, `live-session`, merged, ready-for-human
- [ ] [W3-37](w3-37-svelte-shell-volume-and-brightness-overlay-on-live-data.md) Svelte-shell volume and brightness overlay on live data — `c2`, `live-session`, merged, ready-for-human
- [ ] [W3-38](w3-38-svelte-shell-notification-popups-and-centre.md) Svelte-shell notification popups and centre — `c2`, `live-session`, merged, ready-for-human
- [ ] [W3-39](w3-39-svelte-shell-launcher.md) Svelte-shell launcher — `c2`, `live-session`, merged, ready-for-human

## Channels without a task

- `hyprland.focus`: in the zig schema, never had a handler. Dropped by Yago, 2026-12-24: `hyprland.dispatch` covers it (`docs/services.md`).
- `network.connect`, `network.disconnect`: Later in the roadmap, so strict parity excludes them.
- `idleInhibitor.isEnabled`: dropped in `docs/services.md`.
