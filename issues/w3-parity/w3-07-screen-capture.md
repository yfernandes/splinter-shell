---
id: w3-07-screen-capture
title: W3-07 Screen capture
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c2, live-session, ui, services]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W0-20](../w0-runtime/w0-20-surfaces-from-config-on-every-output.md) Surfaces from config on every output; [W3-01](../w3-parity/w3-01-schema-for-toplevels-idle-and-auth.md) Schema for toplevels idle and auth

Port from:

- `../zig-shell/src/services/screencopy/screencopy.c`
- `../zig-shell/src/services/screencopy/service.zig`

## Objective

Capture an output or region to a file with `libwayshot`.

Files:

- `crates/splinter-ui/src/wayland/screencopy.rs`
- `crates/splinter-ui/src/app.rs` (bind the global)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| screencopy | `screen.captured`, `.capture_failed` | `screen.capture` | M | libwayshot | 3 |

Owns: `screen.captured`, `screen.capture_failed`, `screen.capture`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: the crate opens its own connection, and encoding must not block frames
- Verify with: `cargo build && cargo test -p splinter-ui screencopy::`, then a live-session run by Yago
- Escalate if: `libwayshot` cannot run beside our connection: hand-rolling is then a c3 task. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-07-screen-capture` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] Output and region captures match the zig args
- [ ] The file is written off the main thread
- [ ] Failures publish `screen.capture_failed` with a reason
- [ ] Correct on a scaled output
- [ ] `cargo build && cargo test -p splinter-ui screencopy::` passes
- [ ] Yago has run it on a live session

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/architecture.md` → Process and threads


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:04.080Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:04.080Z -->

- 2026-12-17T02:54:04.129Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:04.129Z -->

- 2026-12-24T22:00:09.304Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T22:00:09.304Z -->

<!-- docket:task-log:end -->
