---
id: w1-01-schema-for-window-manager-hardware-and-connectivity
title: W1-01 Schema for window manager hardware and connectivity
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w1-services, c1, ipc]
created_at: 2026-12-17
closed_at: 2026-12-18
---

## Context

After: [W0-03](../w0-runtime/done/2026-12-17-w0-03-schema-registry-and-shell-channels.md) Schema registry and shell channels; [W0-06](../w0-runtime/w0-06-generated-typescript-channel-types.md) Generated TypeScript channel types

Port from:

- `../zig-shell/src/core/ipc/schema.zig`
- `../zig-shell/src/core/ipc/schema_tests.zig`

## Objective

Add the payload types and registrations for hyprland, power, brightness, sysstat, network and bluetooth.

Files:

- `crates/splinter-ipc/src/schema/{hyprland,power,brightness,system,network,bluetooth}.rs`
- `packages/sdk/src/ipc-types.ts` (regenerated)

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: copying a frozen reference into serde types
- Verify with: `cargo test -p splinter-ipc schema::`
- Escalate if: a payload cannot be written with the W0-03 conventions. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Leave out `hyprland.focus` (undecided), `network.connect` and `network.disconnect` (Later in the roadmap).
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-01-schema-for-window-manager-hardware-and-connectivity` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Every field, optional marker and string union matches the reference, under the W0-03 casing rule
- [x] The 8 tests in `schema_tests.zig` are ported
- [x] Types are regenerated and the SDK fixtures typecheck
- [x] `cargo test -p splinter-ipc schema::` passes

## References

- `docs/reference/zig-shell-ipc.md`


## Notes

Also part of this task on master: 781aa61.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `88e287284ec5` feat(w1-01): add window manager, hardware and connectivity payloads
<!-- docket:commit hash=88e287284ec5b08e166fa9c0ab8223d62784a24e -->

### Implementation Notes

#### 2026-12-17 21:55 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T21:55:27.786Z kind=needs-review -->

Commit 88e2872 on easy-tasks. Model: gemini-4-hydrogen-medium, 102 s, retries: 0.
My changes: doc comments only: units (0 to 1, 0 to 100) and what active means
Checked: 76 tests, clippy, fmt, every shape compared with schema.zig and the reference; mutation (unknown fields allowed) fails its test
Doubts: The log of the run that wrote the files is lost: I edited my run helper while it was running, so the worker ran twice and the second run, which only read and tested, overwrote the log. Denials and .git access in the first run can't be checked. Required fields have no test each: making one optional is not noticed

### History

- 2026-12-17T02:53:57.918Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:57.918Z -->

- 2026-12-17T02:53:57.991Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:57.991Z -->

- 2026-12-17T21:52:18.292Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T21:52:18.292Z -->

- 2026-12-17T21:55:27.865Z — gemini released task
<!-- docket:event id=release-2026-12-17T21:55:27.865Z -->

- 2026-12-17T21:55:27.916Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T21:55:27.916Z -->

- 2026-12-18T18:26:43.943Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:26:43.943Z -->

- 2026-12-18 — task closed by claude
<!-- docket:event id=close-2026-12-18 -->

<!-- docket:task-log:end -->
