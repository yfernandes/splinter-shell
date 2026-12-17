---
id: w1-03-hyprland-parser-and-state
title: W1-03 Hyprland parser and state
status: ready-for-agent
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w1-services, c1, services]
created_at: 2026-12-17
closed_at: null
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

- [ ] The 13 tests in `parse.zig` are ported and pass
- [ ] New tests cover each `apply*` and `ingest*` function of `state.zig`, which has none
- [ ] State produces the five channel payloads
- [ ] Unknown events are ignored
- [ ] `cargo test -p splinter-services hyprland::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:53:58.198Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:58.198Z -->

- 2026-12-17T02:53:58.271Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:58.271Z -->

<!-- docket:task-log:end -->
