---
id: w0-02-envelope-codec-and-channel-names
title: W0-02 Envelope codec and channel names
status: done
priority: P2
owner: gemini
owner_type: agent
agent_id: gemini
tags: [w0-runtime, c1, ipc]
created_at: 2026-12-17
closed_at: 2026-12-17
---

## Context

After: [W0-01](../w0-runtime/done/2026-12-17-w0-01-workspace-dependencies-and-crate-scaffolding.md) Workspace dependencies and crate scaffolding

Port from:

- `../zig-shell/src/core/ipc/envelope.zig`

## Objective

Port the envelope v1 codec and the channel-name rules.

Files:

- `crates/splinter-ipc/src/envelope.rs`
- `crates/splinter-ipc/src/channel.rs`
- `crates/splinter-ipc/src/lib.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a direct port with tests
- Verify with: `cargo test -p splinter-ipc`
- Escalate if: an envelope in the zig tests cannot round-trip through serde. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- `splinter-ipc` stays pure: no I/O, no async.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-02-envelope-codec-and-channel-names` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The 4 tests in `envelope.zig` are ported and pass
- [x] Types: `subscribe`, `unsubscribe`, `event`, `command`, `reply`, `error`, `identify`; every zig error code is kept
- [x] A trailing `.*` is accepted for subscriptions only
- [x] Payloads stay opaque `serde_json::Value`s
- [x] `cargo test -p splinter-ipc` passes

## References

- `docs/architecture.md` → The bus


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `8f8dd06c099f` feat(w0-02): add the envelope codec and channel name rules
<!-- docket:commit hash=8f8dd06c099f6aae1e48e10e38de25cf1edc70ee -->

### Implementation Notes

### History

- 2026-12-17T02:53:24.435Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:24.435Z -->

- 2026-12-17T02:53:24.501Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:24.501Z -->

- 2026-12-17T20:22:47.836Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T20:22:47.836Z -->

- 2026-12-17 — task closed by gemini
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
