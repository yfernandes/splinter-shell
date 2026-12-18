---
id: w1-03-hyprland-parser-and-state
title: W1-03 Hyprland parser and state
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

Pure half of the module; W1-04 wires it up.

Port from:

- `../zig-shell/src/services/hyprland/parse.zig`
- `../zig-shell/src/services/hyprland/state.zig`
- `../zig-shell/src/services/hyprland/types.zig`
- `../zig-shell/src/services/hyprland/publish.zig`

## Objective

Port the event parser, the hydration types and the state reducer.

Files:

- `crates/splinter-services/src/hyprland/parse.rs`
- `crates/splinter-services/src/hyprland/state.rs`
- `crates/splinter-services/src/hyprland/types.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a port of pure zig code with tests
- Verify with: `cargo test -p splinter-services hyprland::`
- Escalate if: the zig logic depends on service state that is not in the named files. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- No I/O, no async, no D-Bus or Wayland types in this file.
- Return the payload types from `splinter-ipc`; do not define a second copy.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-03-hyprland-parser-and-state` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The 13 tests in `parse.zig` are ported and pass
- [x] New tests cover each `apply*` and `ingest*` function of `state.zig`, which has none
- [x] State produces the five channel payloads
- [x] Unknown events are ignored
- [x] `cargo test -p splinter-services hyprland::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md`


## Notes

Also part of this task on master: c7bd7d2.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `1440557444a7` feat(w1-03): port the hyprland parser and state
<!-- docket:commit hash=1440557444a768726e6dab4335bd2172be1e5fb4 -->

### Implementation Notes

#### 2026-12-17 22:01 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T22:01:13.991Z kind=needs-review -->

Commit 1440557 on easy-tasks. Model: gemini-4-hydrogen-medium, 81 s, retries: 0.
My changes: none; module files and the splinter-ipc dependency were prepared in 6d85e44
Checked: 24 tests (13 ported), clippy, fmt; mutation (no 0x normalisation) fails its test. Differences from zig: hydration replaces, addresses are normalised, removal keeps order
Doubts: a workspace created by an event has id 0 and no monitor until the next hydration, as in zig; windows moved between workspaces aren't tracked, as in zig

### History

- 2026-12-17T02:53:58.198Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:58.198Z -->

- 2026-12-17T02:53:58.271Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:58.271Z -->

- 2026-12-17T21:55:28.027Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T21:55:28.027Z -->

- 2026-12-17T22:01:14.106Z — gemini released task
<!-- docket:event id=release-2026-12-17T22:01:14.106Z -->

- 2026-12-17T22:01:14.158Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T22:01:14.158Z -->

- 2026-12-18T18:26:44.186Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:26:44.186Z -->

- 2026-12-18 — task closed by claude
<!-- docket:event id=close-2026-12-18 -->

<!-- docket:task-log:end -->
