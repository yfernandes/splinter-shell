---
id: w1-21-notification-store
title: W1-21 Notification store
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w1-services, c1, services]
created_at: 2026-12-17
closed_at: 2026-12-18
---

## Context

After: [W1-02](../w1-services/w1-02-schema-for-audio-media-notifications-and-tray.md) Schema for audio media notifications and tray

Pure half of the module; W1-22 wires it up.

Port from:

- `../zig-shell/src/services/notifications/service.zig` (`notify`, `removeNotification`, `onExpire`, `parseActions`)
- `../zig-shell/src/services/notifications/types.zig`

## Objective

Port the notification store: ids, replacement, expiry and close reasons.

Files:

- `crates/splinter-services/src/notifications/reducer.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a port of pure zig code with tests
- Verify with: `cargo test -p splinter-services notifications::`
- Escalate if: the zig logic depends on service state that is not in the named files. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- No I/O, no async, no D-Bus or Wayland types in this file.
- Return the payload types from `splinter-ipc`; do not define a second copy.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-21-notification-store` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Tests cover new, `replaces_id`, expiry, user close, action invoke and an unknown id
- [x] Close reasons match `types.zig`
- [x] Time is passed in
- [x] `cargo test -p splinter-services notifications::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md`


## Notes

Also part of this task on master: 2e80d42.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `6fcf63bbb7ea` feat(w1-21): port the notification store
<!-- docket:commit hash=6fcf63bbb7ea0cc3f2ae035a3d2e5d5f89791d4f -->

### Implementation Notes

#### 2026-12-17 22:11 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T22:11:09.046Z kind=needs-review -->

Commit 6fcf63b on easy-tasks. Model: gemini-4-hydrogen-medium, 71 s, retries: 0.
My changes: none
Checked: 9 tests, clippy, fmt; mutation (replacing keeps the old deadline) fails
Doubts: no 64 notification limit (the store has no limit at all); invoking an action the notification doesn't have is an error; an unknown replaces_id gets a new id; images are left to W1-22

### History

- 2026-12-17T02:54:00.633Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:00.633Z -->

- 2026-12-17T02:54:00.702Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:00.702Z -->

- 2026-12-17T22:08:16.655Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T22:08:16.655Z -->

- 2026-12-17T22:11:09.126Z — gemini released task
<!-- docket:event id=release-2026-12-17T22:11:09.126Z -->

- 2026-12-17T22:11:09.177Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T22:11:09.177Z -->

- 2026-12-18T18:26:45.064Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:26:45.064Z -->

- 2026-12-18 — task closed by claude
<!-- docket:event id=close-2026-12-18 -->

<!-- docket:task-log:end -->
