---
id: w1-10-power-state-mapping
title: W1-10 Power state mapping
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

Pure half of the module; W1-11 wires it up.

Port from:

- `../zig-shell/src/services/power/types.zig`
- `../zig-shell/src/services/power/service.zig` (`parseBatteryProperty`, `parseProfileProperty`)

## Objective

Port the UPower state, percentage and time mapping.

Files:

- `crates/splinter-services/src/power/reducer.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a port of pure zig code with tests
- Verify with: `cargo test -p splinter-services power::`
- Escalate if: the zig logic depends on service state that is not in the named files. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- No I/O, no async, no D-Bus or Wayland types in this file.
- Return the payload types from `splinter-ipc`; do not define a second copy.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-10-power-state-mapping` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The 3 tests in `types.zig` are ported
- [x] No battery gives `present: false`
- [x] Profiles map to the `power.profile` payload
- [x] `cargo test -p splinter-services power::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `0b0333e3a90b` feat(w1-10): port the power state mapping
<!-- docket:commit hash=0b0333e3a90b14150bbcb2058c617078c419ae93 -->

### Implementation Notes

#### 2026-12-17 22:06 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T22:06:16.348Z kind=needs-review -->

Commit 0b0333e on easy-tasks. Model: gemini-4-hydrogen-medium, 64 s, retries: 0.
My changes: none
Checked: 7 tests, clippy, fmt; mutation (device type ignored) fails 2 tests
Doubts: without a battery all other fields are null and the state is unknown; a device whose type has not been seen yet counts as a battery when IsPresent is true

### History

- 2026-12-17T02:53:59.061Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:59.061Z -->

- 2026-12-17T02:53:59.129Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:59.129Z -->

- 2026-12-17T22:03:27.477Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T22:03:27.477Z -->

- 2026-12-17T22:06:16.430Z — gemini released task
<!-- docket:event id=release-2026-12-17T22:06:16.430Z -->

- 2026-12-17T22:06:16.483Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T22:06:16.483Z -->

- 2026-12-18T18:26:44.559Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:26:44.559Z -->

- 2026-12-18 — task closed by claude
<!-- docket:event id=close-2026-12-18 -->

<!-- docket:task-log:end -->
