---
id: w3-11-polkit-request-reducer
title: W3-11 Polkit request reducer
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c1, services]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W3-01](../w3-parity/w3-01-schema-for-toplevels-idle-and-auth.md) Schema for toplevels idle and auth

Pure half of the module; W3-12 wires it up.

Port from:

- `../zig-shell/src/services/auth/polkit_reducer.zig`

## Objective

Port the polkit request state machine.

Files:

- `crates/splinter-services/src/polkit/reducer.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a port of pure zig code with tests
- Verify with: `cargo test -p splinter-services polkit::`
- Escalate if: the zig logic depends on service state that is not in the named files. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- No I/O, no async, no D-Bus or Wayland types in this file.
- Return the payload types from `splinter-ipc`; do not define a second copy.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-11-polkit-request-reducer` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The 9 tests are ported and pass
- [x] Queued requests start one at a time, with a test
- [x] `cargo test -p splinter-services polkit::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `d15d4b0e89af` feat(w3-11): polkit request reducer
<!-- docket:commit hash=d15d4b0e89afdf23519f146d00556701466e0749 -->

### Implementation Notes

#### 2026-12-24 19:18 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T19:18:56.608Z kind=comment -->

22 tests: the 9 from zig and 13 more. The queue, duplicate cookies and failure paths, untested glue in zig, are in the reducer. Every cancel now gives one completed(ok:false). For W3-12: carry out effects in order, make CancelSession idempotent, answer QueueFull and Duplicate as D-Bus errors, check cookie and identity sizes, and give each session its own generation: a cookie can be reused after its request ended, so a late verdict from an old session must not reach the new one.

### History

- 2026-12-17T02:54:04.487Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:04.487Z -->

- 2026-12-17T02:54:04.538Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:04.538Z -->

- 2026-12-24T18:49:10.535Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T18:49:10.535Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
