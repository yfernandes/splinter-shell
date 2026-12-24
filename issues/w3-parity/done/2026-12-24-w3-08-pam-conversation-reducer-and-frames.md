---
id: w3-08-pam-conversation-reducer-and-frames
title: W3-08 PAM conversation reducer and frames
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

Pure half of the module; W3-09 wires it up.

Port from:

- `../zig-shell/src/services/auth/reducer.zig`
- `../zig-shell/src/services/auth/proto.zig`

## Objective

Port the conversation state machine and the parent-child frame codec.

Files:

- `crates/splinter-services/src/auth/reducer.rs`
- `crates/splinter-services/src/auth/proto.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a port of pure zig code with tests
- Verify with: `cargo test -p splinter-services auth::`
- Escalate if: the zig logic depends on service state that is not in the named files. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- No I/O, no async, no D-Bus or Wayland types in this file.
- Return the payload types from `splinter-ipc`; do not define a second copy.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-08-pam-conversation-reducer-and-frames` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The 9 reducer tests and 10 codec tests are ported and pass
- [x] Frames with a wrong length or type are refused
- [x] `cargo test -p splinter-services auth::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `454ed8acf7b3` feat(w3-08): PAM conversation reducer and helper frames
<!-- docket:commit hash=454ed8acf7b32a5c9255f103673624c036dba59f -->

### Implementation Notes

#### 2026-12-24 19:10 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T19:10:08.760Z kind=comment -->

51 tests: the 9 + 10 ported from zig (zig_*) and 32 more. Only an explicit success frame gives ok:true; crash, EOF, cancel and protocol errors are always ok:false; one result per conversation; ids are never reused in a process. For W3-09: (1) every prompt, info and error messages included, waits for a response, as in zig, so the service must answer the info and error styles itself with no text, or the child blocks; (2) Secret only wipes its own copies: auth.respond arrives as plain JSON text through the socket buffer, envelope and broker payload, and those copies are not wiped yet; (3) if writing the response fails, call on_child_gone.

### History

- 2026-12-17T02:54:04.175Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:04.175Z -->

- 2026-12-17T02:54:04.230Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:04.230Z -->

- 2026-12-24T18:38:39.998Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T18:38:39.998Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
