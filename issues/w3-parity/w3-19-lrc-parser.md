---
id: w3-19-lrc-parser
title: W3-19 LRC parser
status: wontfix
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w3-parity, c1, services]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W3-02](../w3-parity/w3-02-schema-for-desktop-and-media-services.md) Schema for desktop and media services

Pure half of the module; W3-22 wires it up.

Port from:

- `../zig-shell/src/services/lyrics/lrc.zig`

## Objective

Port the LRC parser and the line lookup.

Files:

- `crates/splinter-services/src/lyrics/lrc.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a port of pure zig code with tests
- Verify with: `cargo test -p splinter-services lyrics::`
- Escalate if: the zig logic depends on service state that is not in the named files. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- No I/O, no async, no D-Bus or Wayland types in this file.
- Return the payload types from `splinter-ipc`; do not define a second copy.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-19-lrc-parser` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] The 2 tests are ported
- [ ] New tests cover several timestamps on a line, metadata tags and an offset
- [ ] `cargo test -p splinter-services lyrics::` passes

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:05.321Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:05.321Z -->

- 2026-12-17T02:54:05.376Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:05.376Z -->

- 2026-12-17T17:56:31.669Z — task triaged ready-for-agent -> wontfix
<!-- docket:event id=triage-2026-12-17T17:56:31.669Z -->

<!-- docket:task-log:end -->
