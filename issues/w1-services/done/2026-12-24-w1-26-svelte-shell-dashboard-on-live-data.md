---
id: w1-26-svelte-shell-dashboard-on-live-data
title: W1-26 Svelte-shell dashboard on live data
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w1-services, c2, live-session, ui]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W1-25](../w1-services/w1-25-svelte-shell-bar-on-live-data.md) Svelte-shell bar on live data; [W1-09](../w1-services/w1-09-mpris-service.md) MPRIS service; [W1-13](../w1-services/w1-13-brightness-service.md) Brightness service; [W1-14](../w1-services/w1-14-system-stats-service.md) System stats service

Port from:

- `../svelte-shell/src/lib/modules/dashboard/`

## Objective

Run the dashboard drawer on Splinter with live media, performance and system data.

Files:

- `../svelte-shell/shell.toml` (dashboard surface)
- `../svelte-shell/src/lib/modules/dashboard/`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: a large module that has never run on Blitz
- Verify with: `cd ../svelte-shell && bun run check && bun run build`, then a live-session run by Yago
- Escalate if: a gap would take more than a day to fix in Blitz. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- GPU and temperatures stay on fixtures until wave 3. Weather and the visualizer stay on fixtures until svelte-shell ships plugins for them (D-09, D-13).
- The code change lives in the svelte-shell repository; commit it there.
- To close: claim with `--worktree <absolute path of ../svelte-shell>` and put `w1-26-svelte-shell-dashboard-on-live-data` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Dash, media and performance tabs render with live data
- [x] New Blitz gaps are listed in `packages/sdk/README.md`
- [x] Closed, the dashboard causes no polling
- [x] `cd ../svelte-shell && bun run check && bun run build` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-24)

## References

- `docs/sdk.md` → What authors give up
- `docs/roadmap.md` → Wave 1


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `48c710b4a310` feat(w1-26): run the dashboard drawer on Splinter with live data
<!-- docket:commit hash=48c710b4a3100caea7a7f23ccc6434a0f5f4e9d8 -->

### Implementation Notes

#### 2026-12-24 03:45 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T03:45:39.085Z kind=comment -->

Committed in svelte-shell; the gap list is in splinter's packages/sdk/README.md. Open it with `splinter-shell ctl cmd ui.set '{"key":"dashboard","value":true}'`; ui.dashboard_tab picks dash, media, perf or weather. Review fix in the follow-up commit: the track details were crushed, so the lyrics pane is narrower while there are no lyrics. Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-24, on a headless output, with a mock player: values matched /proc, df and UPower, and media commands reached the player. NOT tried: real pointer clicks in the panel, a real player, and album art (Splinter can't load local images). Closed: 0 CPU, nothing subscribed. Open in a release build: about 6 to 8% of one core while something changes, because each change repaints the whole panel; a debug build is about 100 times slower. Still fixture data: GPU, temperatures, weather, visualiser. Hidden because no channel has it: network rates, uptime, shuffle and repeat, CPU name.

### History

- 2026-12-17T02:54:01.348Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:01.348Z -->

- 2026-12-17T02:54:01.420Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:01.420Z -->

- 2026-12-24T02:26:33.548Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T02:26:33.548Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
