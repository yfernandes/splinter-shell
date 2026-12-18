---
id: w0-16-manifest-file-loading
title: W0-16 Manifest file loading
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

After: [W0-14](../w0-runtime/w0-14-config-structs-and-validation.md) Config structs and validation; [W0-15](../w0-runtime/w0-15-config-paths-and-shell-resolution.md) Config paths and shell resolution

Decided 2026-12-17, see `docs/roadmap.md`: [D-01](../decisions/done/2026-12-17-d-01-manifest-format.md) Manifest format.

Port from:

- `../zig-shell/src/core/config/manifest.zig`
- `../zig-shell/src/core/config/tests.zig`

## Objective

Read `shell.toml` and `config.toml` into the config structs, resolving relative paths against the manifest.

Files:

- `crates/splinter/src/config/load.rs`
- `crates/splinter/src/config/testdata/`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: thin loading code with tests to port
- Verify with: `cargo test -p splinter config::load::`
- Escalate if: errors cannot carry file and line. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-16-manifest-file-loading` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The `docs/config.md` example loads unchanged
- [x] The `manifest:` tests in `tests.zig` are ported for `ui`, `css`, `fonts` and `lua` paths
- [x] A missing `config.toml` is fine; a malformed one returns an error with file and line
- [x] User config may not set `app_id`, `name`, `version` or `ui`
- [x] `cargo test -p splinter config::load::` passes

## References

- `docs/config.md`


## Notes

Also part of this task on master: a841a42 69ba98c.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `fb3da4ae0784` feat(w0-16): load shell.toml and config.toml
<!-- docket:commit hash=fb3da4ae0784761346a4ddb0905f099b1d917ef5 -->

### Implementation Notes

#### 2026-12-17 21:28 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T21:28:22.729Z kind=needs-review -->

Commit fb3da4a on easy-tasks. Model: gemini-4-hydrogen-medium, 140 s, 0 retries. My fixes: none.
Checked: whole diff, 15 tests, clippy, fmt. Counting bytes instead of characters makes the column test fail.
Added dependency: toml =1.2.3 (D-01).
Doubts: relative css, fonts and lua paths in config.toml resolve against its own directory (docs are silent). A non-UTF-8 directory is converted lossily, because the config structs hold strings.

### History

- 2026-12-17T02:53:55.231Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:55.231Z -->

- 2026-12-17T02:53:55.302Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:53:55.302Z -->

- 2026-12-17T18:19:32.194Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T18:19:32.194Z -->

- 2026-12-17T21:24:31.924Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T21:24:31.924Z -->

- 2026-12-17T21:28:22.820Z — gemini released task
<!-- docket:event id=release-2026-12-17T21:28:22.820Z -->

- 2026-12-17T21:28:22.873Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T21:28:22.873Z -->

- 2026-12-18T18:26:43.710Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:26:43.710Z -->

- 2026-12-18 — task closed by claude
<!-- docket:event id=close-2026-12-18 -->

<!-- docket:task-log:end -->
