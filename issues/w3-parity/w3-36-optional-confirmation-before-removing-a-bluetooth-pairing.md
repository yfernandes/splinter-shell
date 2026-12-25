---
id: w3-36-optional-confirmation-before-removing-a-bluetooth-pairing
title: W3-36 Optional confirmation before removing a Bluetooth pairing
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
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

#### 2026-12-24 22:24 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T22:24:21.023Z kind=comment -->

Proposal, waiting for Yago's OK: keep svelte-shell's user settings in Splinter's existing [settings] table, no new mechanism. The default goes in svelte-shell's shell.toml ([settings.bluetooth] confirm_forget = false, with a comment); a user overrides it in ~/.config/caelestia/config.toml. Splinter merges the two, publishes config.settings and republishes it on reload (docs/config.md), so the popout reads it live. One small typed reader in svelte-shell with a default for missing or wrong values; the showcase uses the default. In the popout with the setting on: the first click turns the bin into Remove and Cancel on that row; it goes back when another row is clicked or the popout closes. Later settings, such as lock screen notification contents, would use the same table.

#### 2026-12-25 03:06 UTC — comment — claude

<!-- docket:note id=note-2026-12-25T03:06:41.367Z kind=comment -->

Going ahead with the proposal on 2026-12-25: it was the recommended answer in the session briefing, and Yago told Claude to continue alone overnight. Yago did not answer the question itself, so this is easy to revisit: only the reader and the popout use it.

### History

- 2026-12-24T18:02:32.943Z — task created by human
<!-- docket:event id=create-2026-12-24T18:02:32.943Z -->

- 2026-12-24T18:02:46.378Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-24T18:02:46.378Z -->

- 2026-12-24T22:24:21.127Z — task triaged ready-for-agent -> needs-info
<!-- docket:event id=triage-2026-12-24T22:24:21.127Z -->

- 2026-12-25T03:06:41.415Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-25T03:06:41.415Z -->

- 2026-12-25T03:13:05.140Z — claude claimed task
<!-- docket:event id=claim-2026-12-25T03:13:05.140Z -->

<!-- docket:task-log:end -->
