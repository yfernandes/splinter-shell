---
id: w3-12-polkit-agent
title: W3-12 Polkit agent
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

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W3-11](../w3-parity/w3-11-polkit-request-reducer.md) Polkit request reducer

Port from:

- `../zig-shell/src/services/auth/polkit_agent.c`
- `../zig-shell/src/services/auth/polkit_service.zig`

## Objective

Register as the session's authentication agent and drive `polkit-agent-helper-1`.

Files:

- `crates/splinter-services/src/polkit/mod.rs`
- `crates/splinter-services/src/polkit/agent.rs`
- `crates/splinter-services/src/polkit/helper.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| polkit agent | `polkit.request`, `.prompt`, `.info`, `.error`, `.completed` | `polkit.respond`, `.cancel` | S | zbus_polkit + own AuthenticationAgent | 3 |

Owns: `polkit.request`, `polkit.prompt`, `polkit.info`, `polkit.error`, `polkit.completed`, `polkit.respond`, `polkit.cancel`

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: a D-Bus server, a setuid helper and passwords together
- Verify with: `cargo build && cargo test -p splinter-services polkit::`, then a live-session run by Yago
- Escalate if: the helper path or protocol differs on this polkit version (newer releases use a socket). If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- Use `zbus_polkit` types for the authority calls.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-12-polkit-agent` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] `pkexec` succeeds with the right password, and fails cleanly with a wrong one
- [ ] Cancelling from either side ends the request
- [ ] Another registered agent is logged and does not stop the process
- [ ] Responses are wiped after use and never logged
- [ ] `cargo build && cargo test -p splinter-services polkit::` passes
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

- 2026-12-17T02:54:04.588Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:04.588Z -->

- 2026-12-17T02:54:04.641Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:04.641Z -->

- 2026-12-24T20:26:22.140Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T20:26:22.140Z -->

<!-- docket:task-log:end -->
