---
id: w1-04-hyprland-service
title: W1-04 Hyprland service
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w1-services, c2, live-session, services]
created_at: 2026-12-17
closed_at: 2026-12-24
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

- [x] Initial state is published without waiting for an event
- [x] Reconnects with backoff and rehydrates after Hyprland restarts
- [x] `hyprland.dispatch` passes the string through raw; `ok` reflects Hyprland's answer
- [x] Socket path: `$XDG_RUNTIME_DIR/hypr/<sig>/`, then `/tmp/hypr/<sig>/`
- [x] Tests use a fake socket for a split line and a disconnect
- [x] `cargo build && cargo test -p splinter-services hyprland::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-23)

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `5fd8abb66069` feat(w1-04): Hyprland service
<!-- docket:commit hash=5fd8abb66069cf6f858cd2543c410f71b2aa66a8 -->

### Implementation Notes

#### 2026-12-24 01:24 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T01:24:23.151Z kind=comment -->

Also edits crates/splinter/src/run.rs (registration). Live, on Yago's session: all five channels matched `hyprctl -j`; a headless output came and went on hyprland.monitors; good and bad dispatches answered ok true and false. A real Hyprland restart was NOT tested, only a fake socket with a new signature; W1-27 lists it. Events that carry too little (new workspace, monitor, title change) trigger one refresh per 75 ms window, so an app that animates its title causes steady refreshes: check in W1-27. After the backoff is spent the service waits on inotify, without a timer. If our instance is gone and exactly one other answers, it is adopted.

### History

- 2026-12-17T02:53:58.339Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:58.339Z -->

- 2026-12-17T02:53:58.416Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:58.416Z -->

- 2026-12-24T00:57:50.801Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T00:57:50.801Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
