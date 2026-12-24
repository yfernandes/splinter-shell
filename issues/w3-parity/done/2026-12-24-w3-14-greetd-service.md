---
id: w3-14-greetd-service
title: W3-14 Greetd service
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c2, services]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W3-13](../w3-parity/w3-13-greetd-reducer.md) Greetd reducer

Port from:

- `../zig-shell/src/services/greetd/service.zig`

## Objective

Log in through `$GREETD_SOCK`.

Files:

- `crates/splinter-services/src/greetd/mod.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| greetd | `greetd.state` | `greetd.authenticate`, `.respond`, `.start`, `.cancel` | S | greetd_ipc | 3 |

Owns: `greetd.state`, `greetd.authenticate`, `greetd.respond`, `greetd.start`, `greetd.cancel`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: one socket client behind a tested reducer
- Verify with: `cargo build && cargo test -p splinter-services greetd::`
- Escalate if: the crate codec does not fit the tokio version in use. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-14-greetd-service` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Framing and messages come from `greetd_ipc`; `greetd/ipc.zig` is not ported
- [x] Tests with a fake greetd socket cover success, wrong password, cancel and a closed socket
- [x] Without `$GREETD_SOCK` the service stays off
- [x] Responses are never logged
- [x] `cargo build && cargo test -p splinter-services greetd::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `25d69432280f` feat(w3-14): greetd socket service
<!-- docket:commit hash=25d69432280fe720ea2394b6435b0df3c9000813 -->

### Implementation Notes

#### 2026-12-24 19:37 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T19:37:57.920Z kind=comment -->

Tested only against a fake socket: 19 new tests, no run through a live shell and none against the real greetd (that is Yago's part of W3-34). Connects on greetd.authenticate and reconnects on the next one after any failure; the only timer is a 60 s deadline while a reply is owed. After a successful start the service stays in 'done' and does not quit the shell, as in zig: the greeter page has to close itself when greetd.state says done. The password is wiped inside this module; copies in the bus (JSON text, broker Value, the args clone in ctx::Command) are not, and Command's Debug prints its args, so never format a Command. W3-09 is looking at those bus copies. Beyond the file list: Cargo.toml (tokio io-util, tracing-subscriber for tests), run.rs. Merged on the agent's green full workspace run of this same tree, plus my review of the diff.

### History

- 2026-12-17T02:54:04.798Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:04.798Z -->

- 2026-12-17T02:54:04.851Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:04.851Z -->

- 2026-12-24T19:11:08.708Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T19:11:08.708Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
