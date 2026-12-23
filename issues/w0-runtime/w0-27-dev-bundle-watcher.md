---
id: w0-27-dev-bundle-watcher
title: W0-27 Dev bundle watcher
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c2, config]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx

Port from:

- `../zig-shell/src/services/dev/watcher.zig`

## Objective

Watch the bundle files and report one debounced change.

Files:

- `crates/splinter-services/src/dev/mod.rs`
- `crates/splinter-services/src/dev/watcher.rs`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: editors and Vite replace files, which breaks naive watches
- Verify with: `cargo test -p splinter-services dev::`
- Escalate if: inotify watches are lost after a rebuild. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-27-dev-bundle-watcher` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] Runs only with `SPLINTER_DEV=1`
- [ ] 300 ms debounce, as zig-shell
- [ ] Survives atomic replace and a deleted and recreated `dist/`
- [ ] Tests use a temporary directory
- [ ] `cargo test -p splinter-services dev::` passes

## References

- `docs/architecture.md` → Failure handling


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:53:56.793Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:56.793Z -->

- 2026-12-17T02:53:56.862Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:56.862Z -->

- 2026-12-23T20:29:45.400Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T20:29:45.400Z -->

<!-- docket:task-log:end -->
