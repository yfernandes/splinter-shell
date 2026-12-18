---
id: w1-05-audio-volume-and-node-state
title: W1-05 Audio volume and node state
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

Pure half of the module; W1-06 wires it up.

Port from:

- `../zig-shell/src/services/audio/types.zig`
- `../zig-shell/src/services/audio/service.zig` (`onNodeUpdate`, `onNodeRemoved`, `onDefaultChanged`, `publishAll`)

## Objective

Port the volume curve and the reducer from node events to channel payloads.

Files:

- `crates/splinter-services/src/audio/volume.rs`
- `crates/splinter-services/src/audio/reducer.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a port of pure zig code with tests
- Verify with: `cargo test -p splinter-services audio::`
- Escalate if: the zig logic depends on service state that is not in the named files. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- No I/O, no async, no D-Bus or Wayland types in this file.
- Return the payload types from `splinter-ipc`; do not define a second copy.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-05-audio-volume-and-node-state` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The 3 volume tests are ported and pass
- [x] Node add, update, remove and default change are tested
- [x] Output order is stable, so an unchanged state compares equal
- [x] `cargo test -p splinter-services audio::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md`


## Notes

Also part of this task on master: 3f06e32.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `4a438c8ea995` feat(w1-05): port the audio volume curve and node state
<!-- docket:commit hash=4a438c8ea99511ce9c4777a3309de107c679231f -->

### Implementation Notes

#### 2026-12-17 22:06 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T22:06:15.836Z kind=needs-review -->

Commit 4a438c8 on easy-tasks. Model: gemini-4-hydrogen-medium, 61 s, retries: 0.
My changes: one clippy rewrite (is_some_and)
Checked: 8 tests, clippy, fmt; mutation (volume not kept on a partial update) fails
Doubts: audio.sink.default has no zig source: it's the default sink's volume as a whole percentage, capped at 100; a node that changes kind leaves its old list

### History

- 2026-12-17T02:53:58.490Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:58.490Z -->

- 2026-12-17T02:53:58.562Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:58.562Z -->

- 2026-12-17T22:01:14.369Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T22:01:14.369Z -->

- 2026-12-17T22:06:15.917Z — gemini released task
<!-- docket:event id=release-2026-12-17T22:06:15.917Z -->

- 2026-12-17T22:06:15.973Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T22:06:15.973Z -->

- 2026-12-18T18:26:44.308Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:26:44.308Z -->

- 2026-12-18 — task closed by claude
<!-- docket:event id=close-2026-12-18 -->

<!-- docket:task-log:end -->
