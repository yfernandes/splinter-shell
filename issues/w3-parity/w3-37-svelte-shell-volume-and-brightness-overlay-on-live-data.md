---
id: w3-37-svelte-shell-volume-and-brightness-overlay-on-live-data
title: W3-37 Svelte-shell volume and brightness overlay on live data
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c2, live-session]
created_at: 2026-12-25
closed_at: null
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

- [ ] Volume, mute and brightness come from `audio.*` and `brightness.screen`; no fixture value is ever shown
- [ ] It opens on a change from any source and hides after 2 s, but not at start, nor when the audio server or a device appears
- [ ] Dragging a slider and scrolling on it set the real value; the knob doesn't jump back while dragging, and returns to the real value when a command fails
- [ ] Without a backlight the brightness slider is hidden
- [ ] `bun run check`, `bun run test` and `bun run build` pass
- [ ] Checked in the sandbox, with a screenshot looked at
- [ ] Documented in `../svelte-shell/docs/splinter.md`
- [ ] Yago has used it on a live session

## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-25T03:06:14.133Z — task created by human
<!-- docket:event id=create-2026-12-25T03:06:14.133Z -->

- 2026-12-25T03:06:41.460Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-25T03:06:41.460Z -->

- 2026-12-25T03:06:41.855Z — claude claimed task
<!-- docket:event id=claim-2026-12-25T03:06:41.855Z -->

<!-- docket:task-log:end -->
