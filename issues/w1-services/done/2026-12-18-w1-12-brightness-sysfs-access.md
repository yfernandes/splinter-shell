---
id: w1-12-brightness-sysfs-access
title: W1-12 Brightness sysfs access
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

Pure half of the module; W1-13 wires it up.

Port from:

- `../zig-shell/src/services/brightness/sysfs.zig`

## Objective

Port device discovery, reading and normalisation over a sysfs-shaped root.

Files:

- `crates/splinter-services/src/brightness/sysfs.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a port of pure zig code with tests
- Verify with: `cargo test -p splinter-services brightness::`
- Escalate if: the zig logic depends on service state that is not in the named files. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- No I/O, no async, no D-Bus or Wayland types in this file.
- Return the payload types from `splinter-ipc`; do not define a second copy.
- Exception to the no-I/O rule: this file reads sysfs. It never writes; writes go through logind (W1-13).
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-12-brightness-sysfs-access` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The 3 tests in `sysfs.zig` are ported, including discovery in a temporary root
- [x] Values clamp to 0–1 and the raw maximum
- [x] The root path is a parameter
- [x] `cargo test -p splinter-services brightness::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md`


## Notes

Also part of this task on master: e55cde6.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `238944b1ab0d` feat(w1-12): port the brightness sysfs access
<!-- docket:commit hash=238944b1ab0d8d2d7d0fbc7d4d1d84c5e5ac7b4b -->

### Implementation Notes

#### 2026-12-17 22:06 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T22:06:16.598Z kind=needs-review -->

Commit 238944b on easy-tasks. Model: gemini-4-hydrogen-medium, 58 s, retries: 0.
My changes: none
Checked: 7 tests on a temporary sysfs tree, clippy, fmt; mutation (reverse order) fails
Doubts: a raw value above max is clamped to 1 (zig returns an error); writing is left out because it goes through logind

### History

- 2026-12-17T02:53:59.341Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:59.341Z -->

- 2026-12-17T02:53:59.411Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:59.411Z -->

- 2026-12-17T22:04:32.068Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T22:04:32.068Z -->

- 2026-12-17T22:06:16.677Z — gemini released task
<!-- docket:event id=release-2026-12-17T22:06:16.677Z -->

- 2026-12-17T22:06:16.727Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T22:06:16.727Z -->

- 2026-12-18T18:26:44.687Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:26:44.687Z -->

- 2026-12-18 — task closed by claude
<!-- docket:event id=close-2026-12-18 -->

<!-- docket:task-log:end -->
