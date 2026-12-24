---
id: w1-04-hyprland-service
title: W1-04 Hyprland service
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

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W1-03](../w1-services/w1-03-hyprland-parser-and-state.md) Hyprland parser and state

Port from:

- `../zig-shell/src/services/hyprland/socket.zig`
- `../zig-shell/src/services/hyprland/service.zig`
- `../zig-shell/docs/hyprland-compat.md`

## Objective

Connect both Hyprland sockets, hydrate, follow events and handle dispatch.

Files:

- `crates/splinter-services/src/hyprland/mod.rs`
- `crates/splinter-services/src/hyprland/socket.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| hyprland | `hyprland.workspaces`, `.active_workspace`, `.clients`, `.monitors`, `.active_window` | `hyprland.dispatch` | S | hand (UnixStream + serde_json) | 1 |

Owns: `hyprland.workspaces`, `hyprland.active_workspace`, `hyprland.clients`, `hyprland.monitors`, `hyprland.active_window`, `hyprland.dispatch`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: two sockets, reconnect and rehydration
- Verify with: `cargo build && cargo test -p splinter-services hyprland::`, then a live-session run by Yago
- Escalate if: events arrive that cannot be applied without re-querying. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- Do not add `hyprland.focus`: the docs leave "drop or implement" open.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-04-hyprland-service` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] Initial state is published without waiting for an event
- [ ] Reconnects with backoff and rehydrates after Hyprland restarts
- [ ] `hyprland.dispatch` passes the string through raw; `ok` reflects Hyprland's answer
- [ ] Socket path: `$XDG_RUNTIME_DIR/hypr/<sig>/`, then `/tmp/hypr/<sig>/`
- [ ] Tests use a fake socket for a split line and a disconnect
- [ ] `cargo build && cargo test -p splinter-services hyprland::` passes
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

- 2026-12-17T02:53:58.339Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:58.339Z -->

- 2026-12-17T02:53:58.416Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:58.416Z -->

- 2026-12-24T00:57:50.801Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T00:57:50.801Z -->

<!-- docket:task-log:end -->
