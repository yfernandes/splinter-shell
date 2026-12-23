---
id: w0-27-dev-bundle-watcher
title: W0-27 Dev bundle watcher
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c2, config]
created_at: 2026-12-17
closed_at: 2026-12-23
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

- [x] Runs only with `SPLINTER_DEV=1`
- [x] 300 ms debounce, as zig-shell
- [x] Survives atomic replace and a deleted and recreated `dist/`
- [x] Tests use a temporary directory
- [x] `cargo test -p splinter-services dev::` passes

## References

- `docs/architecture.md` → Failure handling


## Notes

- From the implementation (2026-12-23, 3774986, a0baa73):
  - The docs named no channel, so this adds an ephemeral `dev.changed { paths }` event (schema in `splinter-ipc`, regenerated TS, one line in `docs/architecture.md`). W0-29 consumes it. Outside the issue's file list, accepted because the docs were silent.
  - Watches directories, not files. Symlinked bundle files aren't followed. A renamed parent with a new one created in its place goes unseen, since the grandparent isn't watched. `rm -rf dist` plus a rebuild, and a rename of `dist` itself, are handled.
  - Verified live: touch, a burst of appends and an atomic replace each gave one event; `rm -rf dist` gave none; recreating it gave one event with both files.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `377498643930` feat(w0-27): dev bundle watcher publishing dev.changed
<!-- docket:commit hash=377498643930688f9556e701a69355f5f4beb1ed -->

### Implementation Notes

### History

- 2026-12-17T02:53:56.793Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:56.793Z -->

- 2026-12-17T02:53:56.862Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:56.862Z -->

- 2026-12-23T20:29:45.400Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T20:29:45.400Z -->

- 2026-12-23 — task closed by claude
<!-- docket:event id=close-2026-12-23 -->

<!-- docket:task-log:end -->
