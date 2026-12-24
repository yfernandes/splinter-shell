---
id: w0-34-wave-0-exit-and-memory-gate
title: W0-34 Wave 0 exit and memory gate
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, human, live-session, docs]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W0-30](../w0-runtime/done/2026-12-17-w0-30-metrics-scripts.md) Metrics scripts; [W0-32](../w0-runtime/w0-32-run-the-svelte-shell-bar-and-osd.md) Run the svelte-shell bar and OSD

## Objective

Check the wave 0 exit criteria on the real desktop and run the memory gate.

Files:

- `metrics/runs/<machine>/w0/`

## Model routing

- Complexity: human
- Suggested agent: Yago
- Why this rank: needs the live desktop and 20-minute runs
- Verify with: manual: `python3 metrics/scripts/run-memory.py run --machine <name>` on a release build
- Escalate if: not applicable
- Reviewer: Yago

## Constraints

- Run on a live session by Yago; an agent may prepare the commands.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-34-wave-0-exit-and-memory-gate` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] svelte-shell bar and OSD run from `shell.toml` on every monitor
- [x] ≤ 230 MB PSS with 2 monitors on Vello CPU
- [x] Idle wakeups near zero

## References

- `docs/roadmap.md` → Wave 0, Memory gate


## Notes

- Run by Claude on Yago's live session with Yago's go-ahead (2026-12-23, 64fc753). Results: `metrics/runs/laptop/w0/summary.md`.
  - PSS median over the last 10 of 20 minutes: 60.7 MiB (60.5-61.2), Vello CPU, eDP-1 plus a headless 1920x1080 second output; GPU memory 0, swap 0. About 26% of the 230 MB budget.
  - Idle: 2.17 voluntary switches/s, 0.125% of one core, all on the main thread. Most likely svelte-shell's two bar clocks ticking once a second each (one per monitor), not a Splinter tick; not confirmed.
  - Bar and OSD on both outputs from `shell.toml`; OSD toggled through `ctl cmd ui.set`.
  - Limits: headless second output (no scan-out), one run, fixture data, compositor cost not included.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `64fc753f758e` chore(w0-34): record Wave 0 exit check and memory gate
<!-- docket:commit hash=64fc753f758e64028ae1831759987b4dd61c9a5f -->

### Implementation Notes

### History

- 2026-12-17T02:53:57.778Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:57.778Z -->

- 2026-12-17T02:53:57.850Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:53:57.850Z -->

- 2026-12-23T23:38:53.836Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T23:38:53.836Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
