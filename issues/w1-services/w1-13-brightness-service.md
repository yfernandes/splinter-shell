---
id: w1-13-brightness-service
title: W1-13 Brightness service
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w1-services, c2, live-session, services]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W1-12](../w1-services/w1-12-brightness-sysfs-access.md) Brightness sysfs access

Port from:

- `../zig-shell/src/services/brightness/service.zig`
- `../zig-shell/src/services/brightness/publish.zig`

## Objective

Publish screen and keyboard brightness and set it through logind.

Files:

- `crates/splinter-services/src/brightness/mod.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| brightness | `brightness.screen`, `.keyboard` | `brightness.set` | S | sysfs + zbus_systemd (login1 `SetBrightness`) | 1 |

Owns: `brightness.screen`, `brightness.keyboard`, `brightness.set`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: zig polls every second, which is not allowed at idle
- Verify with: `cargo build && cargo test -p splinter-services brightness::`, then a live-session run by Yago
- Escalate if: the backlight gives no change event on this hardware: then poll only while subscribed. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- Generate proxies with `zbus-xmlgen` from live introspection and commit them; do not write them by hand.
- Use the `zbus_systemd` login1 proxy instead of generating one.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-13-brightness-service` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] `brightness.set` uses `Session.SetBrightness`; no udev rule is needed
- [ ] Changes from hardware keys show up
- [ ] No backlight: no event, and `set` replies with an error
- [ ] `cargo build && cargo test -p splinter-services brightness::` passes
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

- 2026-12-17T02:53:59.485Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:59.485Z -->

- 2026-12-17T02:53:59.559Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:59.559Z -->

- 2026-12-24T01:28:01.348Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T01:28:01.348Z -->

<!-- docket:task-log:end -->
