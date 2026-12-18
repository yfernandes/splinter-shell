---
id: w3-02-schema-for-desktop-and-media-services
title: W3-02 Schema for desktop and media services
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c1, ipc]
created_at: 2026-12-17
closed_at: 2026-12-18
---

## Context

After: [W0-03](../w0-runtime/done/2026-12-17-w0-03-schema-registry-and-shell-channels.md) Schema registry and shell channels; [W0-06](../w0-runtime/w0-06-generated-typescript-channel-types.md) Generated TypeScript channel types

Port from:

- `../zig-shell/src/core/ipc/schema.zig`

## Objective

Add the payload types and registrations.

Files:

- `crates/splinter-ipc/src/schema/{apps,fs,image}.rs`
- `packages/sdk/src/ipc-types.ts` (regenerated)

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: copying a frozen reference into serde types
- Verify with: `cargo test -p splinter-ipc schema::`
- Escalate if: a payload cannot be written with the W0-03 conventions. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Covers `apps.*`, `fs.*` and `image.*`. Lyrics, recorder, game mode, bars and beat left the core (D-13).
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-02-schema-for-desktop-and-media-services` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Every field, optional marker and string union matches the reference, under the W0-03 casing rule
- [x] One valid and one invalid payload test per channel
- [x] Types are regenerated and the SDK typechecks
- [x] `cargo test -p splinter-ipc schema::` passes

## References

- `docs/reference/zig-shell-ipc.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `f65024c197f8` feat(w3-02): add app, file and image payloads
<!-- docket:commit hash=f65024c197f89c53c6fc83f9f312c4cb14513b7c -->

### Implementation Notes

#### 2026-12-17 22:00 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T22:00:16.725Z kind=needs-review -->

Commit f65024c on easy-tasks. Model: gemini-4-hydrogen-medium, 64 s, retries: 0.
My changes: none
Checked: 99 tests, clippy, fmt, every shape compared with the reference; mutation (renamed channel) fails
Doubts: apps.list stays a top-level array, as in the reference; fill_mode is a plain string

### History

- 2026-12-17T02:54:03.543Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:03.543Z -->

- 2026-12-17T02:54:03.601Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:03.601Z -->

- 2026-12-17T21:57:30.312Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T21:57:30.312Z -->

- 2026-12-17T22:00:16.800Z — gemini released task
<!-- docket:event id=release-2026-12-17T22:00:16.800Z -->

- 2026-12-17T22:00:16.852Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T22:00:16.852Z -->

- 2026-12-18T18:26:45.190Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:26:45.190Z -->

- 2026-12-18 — task closed by claude
<!-- docket:event id=close-2026-12-18 -->

<!-- docket:task-log:end -->
