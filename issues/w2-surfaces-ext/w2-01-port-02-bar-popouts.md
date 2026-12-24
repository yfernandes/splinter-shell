---
id: w2-01-port-02-bar-popouts
title: W2-01 PORT-02 Bar popouts
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext, c3, live-session, ui]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [G1-03](../g1-text-input/done/2026-12-17-g1-03-fcitx5-run-and-text-input-decision.md) Fcitx5 run and text input decision; [W1-25](../w1-services/w1-25-svelte-shell-bar-on-live-data.md) Svelte-shell bar on live data

Copied from blitz-spike PORT-02. Its result decides D-10.

Port from:

- `../svelte-shell/src/lib/modules/bar/popouts/`
- `../blitz-spike/docs/port-log.md`

## Objective

Port the bar popouts and find out which popup protocol works: `xdg_popup` on the layer surface, or a layer surface.

Files:

- `../svelte-shell/src/lib/modules/bar/popouts/`
- `crates/splinter-ui/src/popup.rs` (prototype)
- `../blitz-spike/docs/port-log.md` (porting changes)

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: popup grabs, clipping and stacking are untested in Blitz
- Verify with: `cd ../svelte-shell && bun run check && bun run build`, then a live-session run by Yago
- Escalate if: clipping needs a Blitz fix over a day. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Log changes in `../blitz-spike/docs/port-log.md`.
- To close: claim with `--worktree <absolute path of ../svelte-shell>` and put `w2-01-port-02-bar-popouts` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] At least one popout opens from the bar and positions correctly
- [ ] Clipping and stacking (`overflow`, `z-index`) work, or the gaps are recorded
- [ ] Port-log totals updated
- [ ] Both protocols tried, with a short comparison written into D-10
- [ ] `cd ../svelte-shell && bun run check && bun run build` passes
- [ ] Yago has run it on a live session

## References

- `../blitz-spike/tasks/issues/port/port-02-bar-popouts.md`
- `docs/architecture.md` → Surfaces


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:01.634Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:01.634Z -->

- 2026-12-17T02:54:01.712Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:01.712Z -->

- 2026-12-24T11:24:44.927Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T11:24:44.927Z -->

<!-- docket:task-log:end -->
