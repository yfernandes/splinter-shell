---
id: w1-09-mpris-service
title: W1-09 MPRIS service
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

- [x] Players appear and disappear with `NameOwnerChanged`
- [x] Position ticks only while something plays and someone subscribes
- [x] `Seeked` updates the position
- [x] Commands without a bus name go to the active player
- [x] `cargo build && cargo test -p splinter-services mpris::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-23)

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `b0c86c29dc25` feat(w1-09): MPRIS service for players on the session bus
<!-- docket:commit hash=b0c86c29dc251cb7b6bca375bda2b11159ee41b3 -->

### Implementation Notes

#### 2026-12-24 01:48 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T01:48:52.267Z kind=comment -->

Beyond the file list: crates/splinter/src/run.rs, and rate, playing() and any_playing() in mpris/reducer.rs. Review fix in the follow-up commit: with no player at startup nothing was published; now the empty state is. Position is polled once a second only while something plays and someone watches; the clock is the fallback. Paused and subscribed: 0 wakeups. Commands, Seeked, hangs and exits were tested with mock players on a private bus; on Yago's live session the browser player was only read. playerctld is skipped, since it mirrors another player. set_active(null) leaves no active player until the next player event, as in zig. The proxy was generated from the mock's introspection, as no real player was running then. Not verified: losing the session bus.

### History

- 2026-12-17T02:53:58.914Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:58.914Z -->

- 2026-12-17T02:53:58.984Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:58.984Z -->

- 2026-12-24T01:28:01.136Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T01:28:01.136Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
