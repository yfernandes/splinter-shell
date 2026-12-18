---
id: w0-15-config-paths-and-shell-resolution
title: W0-15 Config paths and shell resolution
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

After: [W0-01](../w0-runtime/done/2026-12-17-w0-01-workspace-dependencies-and-crate-scaffolding.md) Workspace dependencies and crate scaffolding

Port from:

- `../zig-shell/src/core/config/loader.zig`
- `../zig-shell/src/core/ipc/socket_path.zig`
- `../zig-shell/src/core/config/tests.zig`

## Objective

Port the path rules: which shell to load, where user config, socket, cache and state live.

Files:

- `crates/splinter/src/config/paths.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: pure path logic with tests to port
- Verify with: `cargo test -p splinter config::paths::`
- Escalate if: a rule in `docs/sdk.md` contradicts the zig tests. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-15-config-paths-and-shell-resolution` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] `SHELL` containing `/` or starting with `.` is a path; a directory gets `shell.toml` appended
- [x] A bare name is looked up in `$XDG_DATA_DIRS/splinter/shells/<app_id>/shell.toml`
- [x] All rows of the `docs/config.md` → Paths table are covered, including the `/tmp` socket fallback
- [x] The `configPath`, `luaConfigPath`, `resolveLuaLayerPath` and `socket_path.zig` tests are ported
- [x] Environment is passed in, so tests do not touch the real one
- [x] `cargo test -p splinter config::paths::` passes

## References

- `docs/config.md` → Paths
- `docs/sdk.md` → CLI


## Notes

Also part of this task on master: 2a5642e 65c83dd.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `b285ec095d0a` feat(w0-15): add shell resolution and the XDG paths
<!-- docket:commit hash=b285ec095d0a5469de224f20c63a889fe3c0243d -->

### Implementation Notes

#### 2026-12-17 21:23 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T21:23:57.616Z kind=needs-review -->

Commit b285ec0 on easy-tasks. Model: gemini-4-hydrogen-medium, about 70 s, 0 retries.
My fixes: one collapsed if (clippy).
Checked: whole diff, 20 tests, clippy, fmt. Accepting relative XDG values makes the test fail.
Doubts: no SHELL argument is left to the CLI task (zig fell back to ./shell). An existence check needs a regular file, so /dev/null as manifest lua no longer counts.

### History

- 2026-12-17T02:53:55.083Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:55.083Z -->

- 2026-12-17T02:53:55.159Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:55.159Z -->

- 2026-12-17T21:22:04.602Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T21:22:04.602Z -->

- 2026-12-17T21:23:57.695Z — gemini released task
<!-- docket:event id=release-2026-12-17T21:23:57.695Z -->

- 2026-12-17T21:23:57.746Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T21:23:57.746Z -->

- 2026-12-18T18:26:43.592Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:26:43.592Z -->

- 2026-12-18 — task closed by claude
<!-- docket:event id=close-2026-12-18 -->

<!-- docket:task-log:end -->
