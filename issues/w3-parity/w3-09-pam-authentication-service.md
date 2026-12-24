---
id: w3-09-pam-authentication-service
title: W3-09 PAM authentication service
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c3, live-session, services]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W3-08](../w3-parity/w3-08-pam-conversation-reducer-and-frames.md) PAM conversation reducer and frames

Port from:

- `../zig-shell/src/services/auth/service.zig`
- `../zig-shell/src/services/auth/pam_child.c`

## Objective

Run PAM conversations in a forked child and expose them on the bus.

Files:

- `crates/splinter-services/src/auth/mod.rs`
- `crates/splinter-services/src/auth/child.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| auth (PAM) | `auth.prompt`, `.result` | `auth.begin`, `.respond`, `.cancel` | S + forked child | pam-client | 3 |

Owns: `auth.prompt`, `auth.result`, `auth.begin`, `auth.respond`, `auth.cancel`

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: forking from a multi-threaded process, with passwords in memory
- Verify with: `cargo build && cargo test -p splinter-services auth::`, then a live-session run by Yago
- Escalate if: the child cannot safely run PAM after `fork` without `exec`. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-09-pam-authentication-service` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] Wrong password, right password, cancel and a crashing child all end in one `auth.result`
- [ ] Responses are wiped after use and never logged
- [ ] The child holds no Wayland, D-Bus or socket descriptors
- [ ] Several conversations can run, as in zig
- [ ] `cargo build && cargo test -p splinter-services auth::` passes
- [ ] Yago has run it on a live session

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:04.280Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:04.280Z -->

- 2026-12-17T02:54:04.329Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:04.329Z -->

- 2026-12-24T19:11:08.527Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T19:11:08.527Z -->

<!-- docket:task-log:end -->
