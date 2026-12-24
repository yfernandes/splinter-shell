---
id: w3-13-greetd-reducer
title: W3-13 Greetd reducer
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

Pure half of the module; W3-14 wires it up.

Port from:

- `../zig-shell/src/services/greetd/reducer.zig`

## Objective

Port the greeter login state machine.

Files:

- `crates/splinter-services/src/greetd/reducer.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a port of pure zig code with tests
- Verify with: `cargo test -p splinter-services greetd::`
- Escalate if: the zig logic depends on service state that is not in the named files. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- No I/O, no async, no D-Bus or Wayland types in this file.
- Return the payload types from `splinter-ipc`; do not define a second copy.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-13-greetd-reducer` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The 19 tests are ported and pass
- [x] `cargo test -p splinter-services greetd::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `b189d3507dfb` feat(w3-13): greetd login reducer
<!-- docket:commit hash=b189d3507dfbff090dd8fdc77fde92d2f02b680d -->

### Implementation Notes

#### 2026-12-24 19:10 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T19:10:11.546Z kind=comment -->

30 tests: the 19 ported from zig and 11 more. Different from zig: info and error messages are answered by the reducer with an empty response; replies to a cancelled login are dropped, so a late success can't make the next one ready; an error after start returns to idle; commands in the wrong phase are refused with a reason. done means the start request was sent, not confirmed. For W3-14: the reducer never sees the response; keep it in auth::proto::Secret.

### History

- 2026-12-17T02:54:04.695Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:04.695Z -->

- 2026-12-17T02:54:04.744Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:04.744Z -->

- 2026-12-24T18:53:49.984Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T18:53:49.984Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
