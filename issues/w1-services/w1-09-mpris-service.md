---
id: w1-09-mpris-service
title: W1-09 MPRIS service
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

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W1-08](../w1-services/w1-08-mpris-player-state.md) MPRIS player state

Port from:

- `../zig-shell/src/services/mpris/service.zig`

## Objective

Track players on the session bus and control them.

Files:

- `crates/splinter-services/src/mpris/mod.rs`
- `crates/splinter-services/src/mpris/proxy.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| mpris | `media.players`, `.active` | `media.play_pause`, `.next`, `.previous`, `.seek`, `.set_active` | S | hand (zbus) | 1 |

Owns: `media.players`, `media.active`, `media.play_pause`, `media.next`, `media.previous`, `media.seek`, `media.set_active`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: one proxy per player with changing owners
- Verify with: `cargo build && cargo test -p splinter-services mpris::`, then a live-session run by Yago
- Escalate if: the zbus proxy needs a hand-written signal stream. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- Generate proxies with `zbus-xmlgen` from live introspection and commit them; do not write them by hand.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-09-mpris-service` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] Players appear and disappear with `NameOwnerChanged`
- [ ] Position ticks only while something plays and someone subscribes
- [ ] `Seeked` updates the position
- [ ] Commands without a bus name go to the active player
- [ ] `cargo build && cargo test -p splinter-services mpris::` passes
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

- 2026-12-17T02:53:58.914Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:58.914Z -->

- 2026-12-17T02:53:58.984Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:58.984Z -->

- 2026-12-24T01:28:01.136Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T01:28:01.136Z -->

<!-- docket:task-log:end -->
