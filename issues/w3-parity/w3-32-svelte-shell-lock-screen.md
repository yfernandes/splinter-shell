---
id: w3-32-svelte-shell-lock-screen
title: W3-32 Svelte-shell lock screen
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c2, live-session, ui]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W3-10](../w3-parity/w3-10-session-lock.md) Session lock; [W1-26](../w1-services/w1-26-svelte-shell-dashboard-on-live-data.md) Svelte-shell dashboard on live data

Port from:

- `../svelte-shell/src/lib/modules/lock/`

## Objective

Run the lock screen on real PAM and session lock.

Files:

- `../svelte-shell/src/lib/modules/lock/`
- `../svelte-shell/shell.toml`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: password input and failure states on a secure surface
- Verify with: `cd ../svelte-shell && bun run check && bun run build`, then a live-session run by Yago
- Escalate if: text input gaps from G1 affect the password field. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Keep a second TTY logged in while testing.
- The code change lives in the svelte-shell repository; commit it there.
- To close: claim with `--worktree <absolute path of ../svelte-shell>` and put `w3-32-svelte-shell-lock-screen` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] `pam.svelte.ts` uses `auth.*` instead of the stub
- [ ] Wrong password, retry and unlock work
- [ ] Every monitor shows the lock surface
- [ ] The browser showcase still works in mock mode
- [ ] `cd ../svelte-shell && bun run check && bun run build` passes
- [ ] Yago has run it on a live session

## References

- `docs/roadmap.md` → Wave 3


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

#### 2026-12-24 19:44 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T19:44:29.537Z kind=comment -->

From the W3-09 security review: never send an empty answer (PAM counts it as a failed attempt; the service refuses it too); begin the conversation when the user starts typing, not when the screen appears (it ends after 5 idle minutes); treat 'timed out', 'replaced by a newer conversation' and an 'unknown conversation' reply as the end and begin again.

#### 2026-12-24 20:40 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T20:40:22.933Z kind=comment -->

From the W3-10 security review, for the lock page: (1) ignore keys between submitting and auth.result (PAM waits 2 to 3 s after a wrong password; typing ahead would send a truncated second attempt, and three failures lock the account); (2) an auth.result ok:true doesn't always unlock (a conversation begun before the lock was confirmed is refused by design): reset the page instead of waiting forever; (3) accept input only after session.state locked:true; (4) Escape cancels and resets; (5) a page that calls close counts as crashed while locked; (6) nothing on the page should show notification contents or other private data. briefings/lock-manual/ has a small tested page with this flow, and briefings/hyprland-sandbox/ the private compositor for tests: never lock the real session.

### History

- 2026-12-17T02:54:06.669Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:06.669Z -->

- 2026-12-17T02:54:06.719Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:06.719Z -->

- 2026-12-24T22:00:30.082Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T22:00:30.082Z -->

<!-- docket:task-log:end -->
