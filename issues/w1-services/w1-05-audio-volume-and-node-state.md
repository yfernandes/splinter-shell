---
id: w1-05-audio-volume-and-node-state
title: W1-05 Audio volume and node state
status: in-progress
priority: P2
owner: gemini
owner_type: agent
agent_id: gemini
tags: [w1-services, c1, services]
created_at: 2026-12-17
closed_at: null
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

- [ ] The 3 volume tests are ported and pass
- [ ] Node add, update, remove and default change are tested
- [ ] Output order is stable, so an unchanged state compares equal
- [ ] `cargo test -p splinter-services audio::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:53:58.490Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:58.490Z -->

- 2026-12-17T02:53:58.562Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:58.562Z -->

- 2026-12-17T22:01:14.369Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T22:01:14.369Z -->

<!-- docket:task-log:end -->
