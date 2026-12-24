---
id: w2-12-svelte-shell-popouts-and-tray-menus
title: W2-12 Svelte-shell popouts and tray menus
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext, c2, live-session, ui]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W2-14](../w2-surfaces-ext/w2-14-merged-shape-element.md) Merged shape element; [W0-35](../w0-runtime/w0-35-shared-ui-state-channel.md) Shared UI state channel; [W2-01](../w2-surfaces-ext/w2-01-port-02-bar-popouts.md) PORT-02 Bar popouts; [W2-02](../w2-surfaces-ext/w2-02-popup-commands.md) Popup commands; [W1-24](../w1-services/w1-24-tray-menus.md) Tray menus

Port from:

- `../svelte-shell/src/lib/modules/bar/popouts/`

## Objective

Move the remaining popouts and the tray menu onto the popup commands.

Files:

- `../svelte-shell/src/lib/modules/bar/popouts/`
- `../svelte-shell/shell.toml`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: many popouts with their own layouts
- Verify with: `cd ../svelte-shell && bun run check && bun run build`, then a live-session run by Yago
- Escalate if: a popout needs text input that G1 left unsolved. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- `WirelessPassword.svelte` waits for Wi-Fi connect (Later).
- The code change lives in the svelte-shell repository; commit it there.
- To close: claim with `--worktree <absolute path of ../svelte-shell>` and put `w2-12-svelte-shell-popouts-and-tray-menus` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] Audio, battery, bluetooth, network, active window and tray menu popouts open and close
- [ ] Nested tray menus work
- [ ] New Blitz gaps are listed in `packages/sdk/README.md`
- [ ] `cd ../svelte-shell && bun run check && bun run build` passes
- [ ] Yago has run it on a live session

## References

- `docs/roadmap.md` → Wave 2


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:03.176Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:03.176Z -->

- 2026-12-17T02:54:03.243Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:03.243Z -->

- 2026-12-24T13:26:25.243Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T13:26:25.243Z -->

<!-- docket:task-log:end -->
