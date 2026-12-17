---
id: w1-17-bluetooth-state-mapping
title: W1-17 Bluetooth state mapping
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

- [ ] The 2 tests in `types.zig` are ported
- [ ] Interfaces added, changed and removed are tested
- [ ] A device with no battery gives null
- [ ] `cargo test -p splinter-services bluetooth::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:00.058Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:00.058Z -->

- 2026-12-17T02:54:00.130Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:00.130Z -->

- 2026-12-17T22:07:24.409Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T22:07:24.409Z -->

<!-- docket:task-log:end -->
