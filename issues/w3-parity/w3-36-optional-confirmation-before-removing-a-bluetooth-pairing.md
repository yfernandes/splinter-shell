---
id: w3-36-optional-confirmation-before-removing-a-bluetooth-pairing
title: W3-36 Optional confirmation before removing a Bluetooth pairing
status: ready-for-agent
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w3-parity]
created_at: 2026-12-24
closed_at: null
---

## Context

After: [W2-12](../w2-surfaces-ext/done/2026-12-24-w2-12-svelte-shell-popouts-and-tray-menus.md) Svelte-shell popouts and tray menus

The bin in the Bluetooth popout removes a pairing in one click. Yago wants to keep that as the default (2026-12-24), with a setting that asks first.

## Objective

Add a setting to svelte-shell that asks for confirmation before a Bluetooth pairing is removed. Off by default.

Files:

- `../svelte-shell/src/lib/modules/bar/popouts/Bluetooth.svelte`
- wherever svelte-shell keeps its live settings when this is picked up

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: the live shell has no user setting like this yet, so where it lives has to be settled first
- Verify with: `cd ../svelte-shell && bun run check && bun run build`, then a live-session run
- Escalate if: it needs a new Splinter config feature
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- With the setting off, one click removes the pairing, as now.
- Ask inside the popout, for example a second click on the same row. Nested popups are not supported.
- The code change lives in the svelte-shell repository; commit it there.
- To close: claim with `--worktree <absolute path of ../svelte-shell>` and put `w3-36-optional-confirmation-before-removing-a-bluetooth-pairing` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] The setting exists, is documented and is off by default
- [ ] Off: one click on the bin removes the pairing
- [ ] On: the first click asks, and the pairing is removed only after confirming; it can be cancelled
- [ ] `cd ../svelte-shell && bun run check && bun run build` passes
- [ ] Checked on a live session

## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-24T18:02:32.943Z — task created by human
<!-- docket:event id=create-2026-12-24T18:02:32.943Z -->

- 2026-12-24T18:02:46.378Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-24T18:02:46.378Z -->

<!-- docket:task-log:end -->
