---
id: w1-17-bluetooth-state-mapping
title: W1-17 Bluetooth state mapping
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

After: [W1-01](../w1-services/w1-01-schema-for-window-manager-hardware-and-connectivity.md) Schema for window manager hardware and connectivity

Pure half of the module; W1-18 wires it up.

Port from:

- `../zig-shell/src/services/bluetooth/types.zig`
- `../zig-shell/src/services/bluetooth/service.zig` (`parseAdapterProperty`, `parseDeviceProperty`)

## Objective

Port the mapping from BlueZ objects to adapters and devices.

Files:

- `crates/splinter-services/src/bluetooth/reducer.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a port of pure zig code with tests
- Verify with: `cargo test -p splinter-services bluetooth::`
- Escalate if: the zig logic depends on service state that is not in the named files. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- No I/O, no async, no D-Bus or Wayland types in this file.
- Return the payload types from `splinter-ipc`; do not define a second copy.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-17-bluetooth-state-mapping` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The 2 tests in `types.zig` are ported
- [x] Interfaces added, changed and removed are tested
- [x] A device with no battery gives null
- [x] `cargo test -p splinter-services bluetooth::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md`


## Notes

Also part of this task on master: 0f5ede3.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `3e7ed0b445e4` feat(w1-17): port the bluetooth state mapping
<!-- docket:commit hash=3e7ed0b445e452f95ab0397a5bb860c678e0d8fd -->

### Implementation Notes

#### 2026-12-17 22:11 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T22:11:08.799Z kind=needs-review -->

Commit 3e7ed0b on easy-tasks. Model: gemini-4-hydrogen-medium, 52 s, retries: 0.
My changes: ten repeated nested update blocks replaced with two helpers, one assert_eq! on a bool
Checked: 6 tests, clippy, fmt; mutation (battery removal ignored) fails
Doubts: state is built up from signals instead of re-reading everything on each one; a property that BlueZ invalidates keeps its old value

### History

- 2026-12-17T02:54:00.058Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:00.058Z -->

- 2026-12-17T02:54:00.130Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:00.130Z -->

- 2026-12-17T22:07:24.409Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T22:07:24.409Z -->

- 2026-12-17T22:11:08.879Z — gemini released task
<!-- docket:event id=release-2026-12-17T22:11:08.879Z -->

- 2026-12-17T22:11:08.931Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T22:11:08.931Z -->

- 2026-12-18T18:26:44.937Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:26:44.937Z -->

- 2026-12-18 — task closed by claude
<!-- docket:event id=close-2026-12-18 -->

<!-- docket:task-log:end -->
