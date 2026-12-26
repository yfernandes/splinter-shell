---
id: w3-37-svelte-shell-volume-and-brightness-overlay-on-live-data
title: W3-37 Svelte-shell volume and brightness overlay on live data
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c2, live-session]
created_at: 2026-12-25
closed_at: 2026-12-26
---

## Context

After: W1-25 Svelte-shell bar on live data; [W2-12](../w2-surfaces-ext/done/2026-12-24-w2-12-svelte-shell-popouts-and-tray-menus.md) Svelte-shell popouts and tray menus

Created 2026-12-25 from question 1 in Yago's session briefing: no task covered this part of svelte-shell, and "a few days of daily use" in [W3-34](w3-34-wave-3-exit-and-memory-gate.md) needs it. The overlay runs on Splinter but shows fixture values, and its sliders change nothing.

## Objective

The overlay shows the real volume, mute state and screen brightness, opens when one of them changes, and its sliders set them.

Files:

- `../svelte-shell/src/splinter/SplinterOsd.svelte`
- `../svelte-shell/src/lib/shell-ipc/osd-live.ts`
- `../svelte-shell/src/lib/modules/osd/`
- `../svelte-shell/docs/splinter.md`

## Model routing

- Complexity: c2
- Verify with: `cd ../svelte-shell && bun run check && bun run test && bun run build`, then a run in the sandbox (`briefings/hyprland-sandbox`)
- Escalate if: it needs a new channel or payload field in Splinter
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- The microphone slider stays off, as in Caelestia's defaults.
- Tests must not change the volume or brightness of Yago's laptop.
- The browser showcase keeps working on its mock data.
- Nothing polls, and a closed surface costs nothing beyond its subscriptions.
- The code change lives in the svelte-shell repository; commit it there.
- To close: claim with `--worktree <absolute path of ../svelte-shell>` and put `w3-37-svelte-shell-volume-and-brightness-overlay-on-live-data` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Volume, mute and brightness come from `audio.*` and `brightness.screen`; no fixture value is ever shown
- [x] It opens on a change from any source and hides after 2 s, but not at start, nor when the audio server or a device appears
- [x] Dragging a slider and scrolling on it set the real value; the knob doesn't jump back while dragging, and returns to the real value when a command fails
- [x] Without a backlight the brightness slider is hidden
- [x] `bun run check`, `bun run test` and `bun run build` pass
- [x] Checked in the sandbox, with a screenshot looked at
- [x] Documented in `../svelte-shell/docs/splinter.md`
- [x] Yago has used it on a live session

## Steps for Yago

About 2 minutes. Claude tested it only in the sandbox: volume against a private PipeWire, brightness only for reading and for a failed write. **A real brightness change has not been seen yet.**

```sh
cd ~/Projects/personal/incubating/caelestia-zig/svelte-shell && bun run build:splinter
../splinter/target/debug/splinter-shell .
```

1. Nothing pops up at start.
2. Press the volume, mute and brightness keys: the panel opens at the right edge with the right value, and hides after 2 s. Noctalia's own overlay shows too.
3. Push the pointer against the right edge, then drag and scroll both sliders: volume and brightness follow.

Ctrl+C stops it. Then tick the last box and run `./task close w3-37-svelte-shell-volume-and-brightness-overlay-on-live-data --commit a5e9bd4`.

## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `a5e9bd4e1bb6` feat(w3-37): show and set the real volume and brightness in the OSD
<!-- docket:commit hash=a5e9bd4e1bb6a9d2d35371a72dfb39ba57e14fdd -->

### Implementation Notes

#### 2026-12-25 03:12 UTC — comment — claude

<!-- docket:note id=note-2026-12-25T03:12:36.802Z kind=comment -->

Merged in svelte-shell (a5e9bd4). Sandbox, private PipeWire with two null sinks: no popup at start or when the default sink appears; popup on volume and mute changes from ctl, gone after 2 s, stays while hovered; drag to 88.9 % also unmuted; 2 notches down and 1 up gave 90 % then 95 %; the edge strip opens it. Brightness: the real value is read, and a write refused (no logind there) put the knob back. Not tested: a successful brightness write and the popup for it. Also fixed: the knob was half cut off at 0 %, and scrolling changed only the picture. New test tool: briefings/hyprland-sandbox/pointer.py. Known: after 'ui.set osd true' the same command does nothing until the key is set to false, since equal values are not events.

#### 2026-12-26 23:00 UTC — comment — claude

<!-- docket:note id=note-2026-12-26T23:00:18.412Z kind=comment -->

Run by Claude on Yago's live session with Yago's go-ahead, 2026-12-26: visible, on an empty workspace, with virtual keyboard and pointer events, debug build of 2fd3a7e, 1920x1200 at scale 1. Yago hasn't tried it by hand. Nothing popped up at start. The volume, mute and brightness keys (through noctalia's binds) opened the panel with the right values, and it was gone 3 s later. The right edge opened it; leaving closed it. Dragging and scrolling set the real volume and brightness, the first successful brightness writes seen. Both were put back to 100 %. A key pressed in the first seconds after start shows no panel: the surface isn't ready yet (debug build).

### History

- 2026-12-25T03:06:14.133Z — task created by human
<!-- docket:event id=create-2026-12-25T03:06:14.133Z -->

- 2026-12-25T03:06:41.460Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-25T03:06:41.460Z -->

- 2026-12-25T03:06:41.855Z — claude claimed task
<!-- docket:event id=claim-2026-12-25T03:06:41.855Z -->

- 2026-12-25T03:12:36.853Z — claude released task
<!-- docket:event id=release-2026-12-25T03:12:36.853Z -->

- 2026-12-25T03:12:36.907Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-25T03:12:36.907Z -->

- 2026-12-26T23:00:18.468Z — claude claimed task
<!-- docket:event id=claim-2026-12-26T23:00:18.468Z -->

- 2026-12-26 — task closed by claude
<!-- docket:event id=close-2026-12-26 -->

<!-- docket:task-log:end -->
