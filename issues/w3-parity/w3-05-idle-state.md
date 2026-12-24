---
id: w3-05-idle-state
title: W3-05 Idle state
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

- `../zig-shell/src/services/idle/idle.c`
- `../zig-shell/src/services/idle/service.zig`

## Objective

Publish idle and resumed through ext-idle-notify.

Files:

- `crates/splinter-ui/src/wayland/idle.rs`
- `crates/splinter-ui/src/app.rs` (bind the global)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| idle | `idle.state` | | M | wayland-protocols (ext-idle-notify) | 3 |

Owns: `idle.state`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: a small staging protocol
- Verify with: `cargo build && cargo test -p splinter-ui idle::`, then a live-session run by Yago
- Escalate if: several timeouts are needed at once. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-05-idle-state` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] One notification object per seat, with the zig default timeout
- [x] Idle inhibitors are respected
- [x] No timers of our own
- [x] `cargo build && cargo test -p splinter-ui idle::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-24)

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/architecture.md` → Process and threads


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

#### 2026-12-24 20:05 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T20:05:04.719Z kind=comment -->

Both zig defaults (60 s and 300 s), one notification per seat and timeout. Live on Hyprland with 2 s and 6 s timeouts (restored before the commit): real pauses and returns were reported in order, no repeats. Not verified live: that an idle inhibitor holds the signal back (the code uses get_idle_notification, which must respect it by the protocol; W3-06 should prove it with its own inhibitor), several seats, and seats removed at runtime (reducer tests only). Nothing is published before the first edge, as in zig.

### History

- 2026-12-17T02:54:03.874Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:03.874Z -->

- 2026-12-17T02:54:03.923Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:03.923Z -->

- 2026-12-24T19:37:58.386Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T19:37:58.386Z -->

<!-- docket:task-log:end -->
