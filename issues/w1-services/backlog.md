# W1: Bar services

> Live data for the bar and dashboard. Most modules are split in two: a pure port with tests, then the wiring.

## Goal

The Caelestia bar and dashboard run on live data.

## Scope

- hyprland, audio, mpris, power, brightness, sysstat, network (read-only and scan), bluetooth, notifications, tray.
- svelte-shell bar and dashboard on those channels.

## Decisions

- v1 payloads keep the zig-shell shapes; casing follows D-02 through the schema tasks.
- Nothing polls at idle.
- Modules are independent: after W0-18 and the schema tasks they can run in parallel.
- `hyprland.focus` is left out until Yago says drop or implement.

## Exit criteria

- [ ] Bar and dashboard run on live data.
- [ ] Memory is measured again with live services: ≤ 230 MB PSS with 2 monitors on Vello CPU, and idle wakeups near zero.

## Tasks

In delivery order. `needs-info` tasks name what they wait for. `./task next` does not check dependencies: an agent has to check "After" in the issue before claiming.

- [x] [W1-01](done/2026-12-18-w1-01-schema-for-window-manager-hardware-and-connectivity.md) Schema for window manager hardware and connectivity — `c1`, done
- [x] [W1-02](done/2026-12-18-w1-02-schema-for-audio-media-notifications-and-tray.md) Schema for audio media notifications and tray — `c1`, done
- [x] [W1-03](done/2026-12-18-w1-03-hyprland-parser-and-state.md) Hyprland parser and state — `c1`, done
- [ ] [W1-04](w1-04-hyprland-service.md) Hyprland service — `c2`, `live-session`, ready-for-agent
- [x] [W1-05](done/2026-12-18-w1-05-audio-volume-and-node-state.md) Audio volume and node state — `c1`, done
- [ ] [W1-06](w1-06-pipewire-thread-and-audio-state.md) PipeWire thread and audio state — `c3`, `live-session`, ready-for-agent
- [ ] [W1-07](w1-07-audio-commands.md) Audio commands — `c3`, `live-session`, ready-for-agent
- [x] [W1-08](done/2026-12-18-w1-08-mpris-player-state.md) MPRIS player state — `c1`, done
- [ ] [W1-09](w1-09-mpris-service.md) MPRIS service — `c2`, `live-session`, ready-for-agent
- [x] [W1-10](done/2026-12-18-w1-10-power-state-mapping.md) Power state mapping — `c1`, done
- [ ] [W1-11](w1-11-power-service.md) Power service — `c2`, `live-session`, ready-for-agent
- [x] [W1-12](done/2026-12-18-w1-12-brightness-sysfs-access.md) Brightness sysfs access — `c1`, done
- [ ] [W1-13](w1-13-brightness-service.md) Brightness service — `c2`, `live-session`, ready-for-agent
- [x] [W1-14](done/2026-12-21-w1-14-system-stats-service.md) System stats service — `c2`, done
- [x] [W1-15](done/2026-12-18-w1-15-network-state-mapping.md) Network state mapping — `c1`, done
- [ ] [W1-16](w1-16-network-service.md) Network service — `c2`, `live-session`, ready-for-agent
- [x] [W1-17](done/2026-12-18-w1-17-bluetooth-state-mapping.md) Bluetooth state mapping — `c1`, done
- [ ] [W1-18](w1-18-bluetooth-state-service.md) Bluetooth state service — `c2`, `live-session`, ready-for-agent
- [ ] [W1-19](w1-19-bluetooth-commands.md) Bluetooth commands — `c2`, `live-session`, ready-for-agent
- [ ] [W1-20](w1-20-icon-paths-and-pixmap-files.md) Icon paths and pixmap files — `c2`, ready-for-agent
- [x] [W1-21](done/2026-12-18-w1-21-notification-store.md) Notification store — `c1`, done
- [ ] [W1-22](w1-22-notifications-service.md) Notifications service — `c2`, `live-session`, ready-for-agent
- [ ] [W1-23](w1-23-tray-items.md) Tray items — `c2`, `live-session`, ready-for-agent
- [ ] [W1-24](w1-24-tray-menus.md) Tray menus — `c2`, `live-session`, ready-for-agent
- [ ] [W1-25](w1-25-svelte-shell-bar-on-live-data.md) Svelte-shell bar on live data — `c2`, `live-session`, ready-for-agent
- [ ] [W1-26](w1-26-svelte-shell-dashboard-on-live-data.md) Svelte-shell dashboard on live data — `c2`, `live-session`, ready-for-agent
- [ ] [W1-27](w1-27-wave-1-exit-and-memory-gate.md) Wave 1 exit and memory gate — `human`, `live-session`, ready-for-human
