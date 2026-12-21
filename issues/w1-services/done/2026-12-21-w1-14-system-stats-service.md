---
id: w1-14-system-stats-service
title: W1-14 System stats service
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w1-services, c2, services]
created_at: 2026-12-17
closed_at: 2026-12-21
---

## Context

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W1-01](../w1-services/w1-01-schema-for-window-manager-hardware-and-connectivity.md) Schema for window manager hardware and connectivity

Port from:

- `../zig-shell/src/services/sysstat/service.zig`
- `../zig-shell/src/services/sysstat/parser.zig`

## Objective

Publish CPU, memory and disk use while someone is subscribed.

Files:

- `crates/splinter-services/src/sysstat/mod.rs`
- `crates/splinter-services/src/sysstat/cpu.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| sysstat | `system.cpu`, `.memory`, `.disk` | | S | procfs | 1 |

Owns: `system.cpu`, `system.memory`, `system.disk`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: first service to use the subscriber hooks
- Verify with: `cargo test -p splinter-services sysstat::`
- Escalate if: disk stats need more than `statvfs`. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-14-system-stats-service` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Reads go through `procfs`; only the CPU percentage maths is ported, with its 3 tests
- [x] Starts on the first subscriber and stops on the last, tested with the fake broker
- [x] An unchanged value is not republished
- [x] `cargo test -p splinter-services sysstat::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `739fd6f96f75` feat(w1-14): add the system stats service
<!-- docket:commit hash=739fd6f96f75c0a22e7605a50d0de892a18942db -->

### Implementation Notes

### History

- 2026-12-17T02:53:59.630Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:59.630Z -->

- 2026-12-17T02:53:59.704Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:59.704Z -->

- 2026-12-21T20:09:07.321Z — claude claimed task
<!-- docket:event id=claim-2026-12-21T20:09:07.321Z -->

- 2026-12-21 — task closed by claude
<!-- docket:event id=close-2026-12-21 -->

<!-- docket:task-log:end -->
