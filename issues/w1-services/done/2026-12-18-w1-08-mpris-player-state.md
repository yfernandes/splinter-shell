---
id: w1-08-mpris-player-state
title: W1-08 MPRIS player state
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w1-services, c1, services]
created_at: 2026-12-17
closed_at: 2026-12-18
---

## Context

After: [W1-02](../w1-services/w1-02-schema-for-audio-media-notifications-and-tray.md) Schema for audio media notifications and tray

Pure half of the module; W1-09 wires it up.

Port from:

- `../zig-shell/src/services/mpris/types.zig`
- `../zig-shell/src/services/mpris/service.zig` (`chooseActivePlayer`, `setActiveByBusName`, `parseMetadataProperty`, `onPositionTick`)

## Objective

Port playback status, metadata mapping and active-player choice.

Files:

- `crates/splinter-services/src/mpris/reducer.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a port of pure zig code with tests
- Verify with: `cargo test -p splinter-services mpris::`
- Escalate if: the zig logic depends on service state that is not in the named files. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- No I/O, no async, no D-Bus or Wayland types in this file.
- Return the payload types from `splinter-ipc`; do not define a second copy.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-08-mpris-player-state` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The 2 tests in `types.zig` are ported
- [x] Tests cover: the playing player wins, a manual choice sticks, the active player leaving, missing metadata
- [x] Position is computed from the last update and the status, without a clock inside the reducer
- [x] `cargo test -p splinter-services mpris::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md`


## Notes

Also part of this task on master: 17d4f6e.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `92c0cc6e7325` feat(w1-08): port the MPRIS player state
<!-- docket:commit hash=92c0cc6e73254ea14016972e6a52d3bf4afb65f4 -->

### Implementation Notes

#### 2026-12-17 22:06 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T22:06:16.092Z kind=needs-review -->

Commit 92c0cc6 on easy-tasks. Model: gemini-4-hydrogen-medium, 71 s, retries: 0.
My changes: two clippy rewrites (let-chains)
Checked: 9 tests, clippy, fmt; mutation (manual choice not remembered) fails
Doubts: a manual choice sticks even when another player starts; without one, the first playing player in arrival order wins, so an earlier player that starts takes over from a later one that is playing; zig only chose when nothing was active; a track change without a position keeps counting from the old one, so the service must send the position

### History

- 2026-12-17T02:53:58.773Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:58.773Z -->

- 2026-12-17T02:53:58.841Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:58.841Z -->

- 2026-12-17T22:02:16.709Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T22:02:16.709Z -->

- 2026-12-17T22:06:16.175Z — gemini released task
<!-- docket:event id=release-2026-12-17T22:06:16.175Z -->

- 2026-12-17T22:06:16.226Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T22:06:16.226Z -->

- 2026-12-18T18:26:44.431Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:26:44.431Z -->

- 2026-12-18 — task closed by claude
<!-- docket:event id=close-2026-12-18 -->

<!-- docket:task-log:end -->
