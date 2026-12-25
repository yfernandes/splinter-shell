---
id: w3-38-svelte-shell-notification-popups-and-centre
title: W3-38 Svelte-shell notification popups and centre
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

After: [W3-37](w3-37-svelte-shell-volume-and-brightness-overlay-on-live-data.md) Svelte-shell volume and brightness overlay on live data

Created 2026-12-25 from question 1 in Yago's session briefing: no task covered this part of svelte-shell, and "a few days of daily use" in [W3-34](w3-34-wave-3-exit-and-memory-gate.md) needs it. The components exist for the browser showcase, on mock data. Whether history survives a restart is Yago's open question (`docs/coverage.md`, Open 5); until answered it doesn't.

## Objective

Notifications pop up on Splinter, can be acted on and dismissed, and the ones of this session are listed in a centre with do not disturb and clear all.

Files:

- `../svelte-shell/shell.toml`, `../svelte-shell/src/splinter/`
- `../svelte-shell/src/lib/shell-ipc/`
- `../svelte-shell/src/lib/modules/notifications/`, `sidebar/`
- `../svelte-shell/docs/splinter.md`

## Model routing

- Complexity: c2
- Verify with: `cd ../svelte-shell && bun run check && bun run test && bun run build`, then a run in the sandbox (`briefings/hyprland-sandbox`)
- Escalate if: it needs a new channel or payload field in Splinter
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Test only on a private bus or in the sandbox: noctalia is Yago's notification daemon.
- The browser showcase keeps working on its mock data.
- Nothing polls, and a closed surface costs nothing beyond its subscriptions.
- The code change lives in the svelte-shell repository; commit it there.
- To close: claim with `--worktree <absolute path of ../svelte-shell>` and put `w3-38-svelte-shell-notification-popups-and-centre` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] A posted notification pops up with app name, summary, body and actions, and hides after its timeout; one without a timeout stays
- [ ] Actions, dismiss and clear all reach the sender (`notifications.invoke`, `.close`, `.clear`); a replaced or closed notification updates or goes away
- [ ] Do not disturb stops the popups; notifications still reach the centre
- [ ] The centre lists this session's notifications and is opened with `ui.set`
- [ ] Summary and body are shown as text, never as markup, and are never logged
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

- 2026-12-25T03:06:14.192Z — task created by human
<!-- docket:event id=create-2026-12-25T03:06:14.192Z -->

- 2026-12-25T03:06:41.504Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-25T03:06:41.504Z -->

- 2026-12-25T03:17:16.851Z — claude claimed task
<!-- docket:event id=claim-2026-12-25T03:17:16.851Z -->

<!-- docket:task-log:end -->
