---
id: w1-15-network-state-mapping
title: W1-15 Network state mapping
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

Pure half of the module; W1-16 wires it up.

Port from:

- `../zig-shell/src/services/network/types.zig`
- `../zig-shell/src/services/network/service.zig` (`parseAccessPoint`, `decodeSsid`, `parseDevice`)

## Objective

Port access point security, signal, SSID and device mapping.

Files:

- `crates/splinter-services/src/network/reducer.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a port of pure zig code with tests
- Verify with: `cargo test -p splinter-services network::`
- Escalate if: the zig logic depends on service state that is not in the named files. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- No I/O, no async, no D-Bus or Wayland types in this file.
- Return the payload types from `splinter-ipc`; do not define a second copy.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-15-network-state-mapping` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The 2 tests in `types.zig` are ported
- [x] SSIDs that are not UTF-8 are covered
- [x] The active access point is marked
- [x] `cargo test -p splinter-services network::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `c901d6adc466` feat(w1-15): port the network state mapping
<!-- docket:commit hash=c901d6adc4663fa05a850b96e03dafe47ab294d9 -->

### Implementation Notes

#### 2026-12-17 22:11 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T22:11:08.543Z kind=needs-review -->

Commit c901d6a on easy-tasks. Model: gemini-4-hydrogen-medium, 65 s, retries: 0.
My changes: none
Checked: 7 tests, clippy, fmt; mutation (root path counts as an active access point) fails
Doubts: network.state is not mapped here (it isn't in the zig functions the issue names); a partial update can't clear interface, state or bssid; control characters in a valid UTF-8 SSID are kept, as in zig

### History

- 2026-12-17T02:53:59.772Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:59.772Z -->

- 2026-12-17T02:53:59.847Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:59.847Z -->

- 2026-12-17T22:06:19.571Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T22:06:19.571Z -->

- 2026-12-17T22:11:08.624Z — gemini released task
<!-- docket:event id=release-2026-12-17T22:11:08.624Z -->

- 2026-12-17T22:11:08.679Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T22:11:08.679Z -->

- 2026-12-18T18:26:44.810Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:26:44.810Z -->

- 2026-12-18 — task closed by claude
<!-- docket:event id=close-2026-12-18 -->

<!-- docket:task-log:end -->
