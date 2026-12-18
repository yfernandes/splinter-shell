---
id: w0-17-config-layering-and-merge
title: W0-17 Config layering and merge
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c1, config]
created_at: 2026-12-17
closed_at: 2026-12-18
---

## Context

After: [W0-14](../w0-runtime/w0-14-config-structs-and-validation.md) Config structs and validation

Decided 2026-12-17, see `docs/roadmap.md`: [D-06](../decisions/done/2026-12-17-d-06-user-override-of-surfaces.md) User override of surfaces.

Port from:

- `../zig-shell/src/core/config/config.zig` (`mergeParsedConfig`)
- `../zig-shell/src/core/config/tests.zig`

## Objective

Merge framework defaults, manifest and user config in order.

Files:

- `crates/splinter/src/config/merge.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: small pure merge with tests to port
- Verify with: `cargo test -p splinter config::merge::`
- Escalate if: the chosen surface rule needs a delete or reorder syntax. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-17-config-layering-and-merge` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Tables merge by key, scalars by presence, arrays replace wholesale
- [x] `surfaces` and `plugins` are named tables and merge by key like any other table (D-06), with tests for: one field changed, a new name added, `enabled = false`
- [x] A surface or plugin that only the user file defines is reported, so the caller can log it
- [x] The `mergeParsedConfig` and layer-ordering tests are ported, except those asserting that surface and plugin lists replace wholesale
- [x] The pre-Lua merged state is available to the Lua layer (W2-06)
- [x] `cargo test -p splinter config::merge::` passes

## References

- `docs/config.md` → Layering


## Notes

Main commit f99f357; this decision in 8ddea25. Decided 2026-12-18 (roadmap #14): the user's `config.toml` may not set `lua`, like `ui`; the loader rejects it. Running user Lua next to the shell's Lua is noted on W2-06.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `f99f357ac5f5` feat(w0-17): merge the manifest, user and Lua layers
<!-- docket:commit hash=f99f357ac5f50d2116cb4051c8b298c46e2d7c0d -->

### Implementation Notes

#### 2026-12-17 21:29 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T21:29:50.258Z kind=needs-review -->

Commit f99f357 on easy-tasks. Model: gemini-4-hydrogen-medium, 66 s, 0 retries. My fixes: none.
Checked: whole diff, 11 tests, clippy, fmt. Ignoring the base value of enabled makes the merge test fail.
Doubts: the result carries the pre-Lua state for W2-06; nothing calls it yet. The example "enabled = false" also works on a surface only the user file has.

### History

- 2026-12-17T02:53:55.374Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:55.374Z -->

- 2026-12-17T02:53:55.442Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:53:55.442Z -->

- 2026-12-17T18:19:32.239Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T18:19:32.239Z -->

- 2026-12-17T21:28:22.933Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T21:28:22.933Z -->

- 2026-12-17T21:29:50.337Z — gemini released task
<!-- docket:event id=release-2026-12-17T21:29:50.337Z -->

- 2026-12-17T21:29:50.386Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T21:29:50.386Z -->

- 2026-12-18T18:36:48.816Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:36:48.816Z -->

- 2026-12-18 — task closed by claude
<!-- docket:event id=close-2026-12-18 -->

<!-- docket:task-log:end -->
