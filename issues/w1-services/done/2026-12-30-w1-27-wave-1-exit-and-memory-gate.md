---
id: w1-27-wave-1-exit-and-memory-gate
title: W1-27 Wave 1 exit and memory gate
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w1-services, human, live-session, docs]
created_at: 2026-12-17
closed_at: 2026-12-30
---

## Context

After: [W1-07](../w1-services/w1-07-audio-commands.md) Audio commands; [W1-19](../w1-services/w1-19-bluetooth-commands.md) Bluetooth commands; [W1-22](../w1-services/w1-22-notifications-service.md) Notifications service; [W1-24](../w1-services/w1-24-tray-menus.md) Tray menus; [W1-26](../w1-services/w1-26-svelte-shell-dashboard-on-live-data.md) Svelte-shell dashboard on live data

## Objective

Check every wave 1 service on real hardware and repeat the memory and wakeup measurements with live data.

Files:

- `metrics/runs/<machine>/w1/`

## Model routing

- Complexity: human
- Suggested agent: Yago
- Why this rank: real hardware: battery, Bluetooth, Wi-Fi, tray apps
- Verify with: manual: `python3 metrics/scripts/run-memory.py run --machine <name>` on a release build
- Escalate if: not applicable
- Reviewer: Yago

## Constraints

- Run on a live session by Yago; an agent may prepare the commands.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-27-wave-1-exit-and-memory-gate` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Bar and dashboard run on live data on desktop and laptop
- [x] ≤ 230 MB PSS with 2 monitors on Vello CPU
- [x] Idle wakeups near zero, compared with the spike
- [x] Restarting Hyprland, PipeWire and `bluetoothd` recovers

## References

- `docs/roadmap.md` → Wave 1, Risks 4


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `726e4cc10f1a` chore(w1-27): measure the wave 1 memory gate on the laptop
<!-- docket:commit hash=726e4cc10f1a67ca203873bcbf910b7f60dc8b52 -->

### Implementation Notes

#### 2026-12-24 04:12 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T04:12:04.162Z kind=comment -->

Laptop part done by Claude on Yago's live session with Yago's go-ahead, 2026-12-24 (726e4cc, metrics/runs/laptop/w1/summary.md): 93.6 MiB PSS against 230 MB, 0.62 wakeups/s against 2.17 in wave 0, PipeWire restart recovers.
Left for Yago:
1. Run the bar and dashboard on the desktop: `splinter-shell .` in svelte-shell after `bun run build:splinter`.
2. With the shell running, `sudo systemctl restart bluetooth`: the Bluetooth icon should go and come back.
3. Restart Hyprland. The shell is a Wayland client, so it ends with the compositor; check that it starts and works again after login.
4. Real hardware: plug and unplug the charger, brightness keys, connect a Bluetooth device, a USB Wi-Fi adapter, a real tray app, notifications with noctalia stopped, and real clicks on the bar and dashboard.

#### 2026-12-30 03:07 UTC — comment — human

<!-- docket:note id=note-2026-12-30T03:07:50.030Z kind=comment -->

comment Desktop part, 2026-12-29/30 (Dragonite, Hyprland 0.57.2, AMD Navi 44, DP-1 1920x1080 and DP-2 2560x1440, scale 1; release build of 2fd3a7e, svelte-shell d43960a, app_id splinter-w127). Bar on both monitors with their own workspaces, dashboard on DP-1, live data matches the system's tools; no battery and no backlight are handled. One short reading, not a steady run: 146 MiB PSS, about 1 wakeup/s. bluetoothd restarted by Yago: the icon went and came back; bt.adapters was empty, then back unpowered after 86 ms and powered after 158 ms. Noctalia ran too and kept the notifications name. Seen: with no media the dashboard's cover is a square over the round ring. Left: a real Hyprland restart (Yago is running updates there), and the hardware checks of item 4 that nobody has done. The build waits in /var/tmp/splinter-w127 on the desktop.

#### 2026-12-30 03:39 UTC — comment — human

<!-- docket:note id=note-2026-12-30T03:39:29.283Z kind=comment -->

comment Hyprland restart on the desktop, 2026-12-30: Yago rebooted after a full update (kernel 7.4.0, Hyprland still 0.57.2) and logged in again. The same build started in the new session, connected to the new Hyprland instance, drew its six surfaces on DP-1, and monitors, memory, network, audio, Bluetooth and tray were live; clean stop, 118 binds before and after. Hyprland listed only DP-1 this time. PipeWire's restart was checked on the laptop only. Not done, and not acceptance criteria: charger, brightness keys on this build, a USB Wi-Fi adapter, connecting a Bluetooth device, and clicks on the desktop's bar; daily use in W3-34 covers them.

### History

- 2026-12-17T02:54:01.489Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:01.489Z -->

- 2026-12-17T02:54:01.562Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:54:01.562Z -->

- 2026-12-30T03:39:29.401Z — claude claimed task
<!-- docket:event id=claim-2026-12-30T03:39:29.401Z -->

- 2026-12-30 — task closed by claude
<!-- docket:event id=close-2026-12-30 -->

<!-- docket:task-log:end -->
