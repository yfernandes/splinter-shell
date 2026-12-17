---
id: w0-01-workspace-dependencies-and-crate-scaffolding
title: W0-01 Workspace dependencies and crate scaffolding
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c1, config]
created_at: 2026-12-17
closed_at: 2026-12-17
---

## Context

Port from:

- `../blitz-spike/Cargo.toml`

## Objective

Declare the agreed dependencies once, so later tasks only write `dep.workspace = true`.

Files:

- `Cargo.toml` (`[workspace.dependencies]`)
- `crates/*/Cargo.toml`
- `Cargo.lock`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: exact versions have to resolve together
- Verify with: `cargo build`
- Escalate if: a version in `docs/dependencies.md` does not resolve, or two wgpu copies link. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Leave out `toml` (D-01) and the TypeScript type generator (D-03); their tasks add them.
- System libraries such as PipeWire headers are prerequisites; report a missing one, do not drop the crate.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-01-workspace-dependencies-and-crate-scaffolding` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The binary is named `splinter-shell` through `[[bin]]`; the package stays `splinter` (D-05)
- [x] Blitz, anyrender, wgpu, rquickjs, SCTK and the other UI crates carry the exact pins from `docs/dependencies.md`
- [x] Every other listed crate is pinned to an exact `=x.y.z` that satisfies the listed range, with the listed features
- [x] Each crate depends only on what `docs/architecture.md` → Repository layout gives it (`splinter-ipc` gets no I/O crates)
- [x] `cargo build` passes

## References

- `docs/dependencies.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `a8b850a01eef` build(w0-01): declare the workspace dependencies
<!-- docket:commit hash=a8b850a01eef6e71e42c02f502083f162e55cd83 -->

### Implementation Notes

### History

- 2026-12-17T02:53:53.265Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:53.265Z -->

- 2026-12-17T02:53:53.333Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:53.333Z -->

- 2026-12-17T19:57:29.177Z — claude claimed task
<!-- docket:event id=claim-2026-12-17T19:57:29.177Z -->

- 2026-12-17 — task closed by claude
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
