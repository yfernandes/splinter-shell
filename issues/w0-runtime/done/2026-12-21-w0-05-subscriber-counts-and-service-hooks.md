---
id: w0-05-subscriber-counts-and-service-hooks
title: W0-05 Subscriber counts and service hooks
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c2, ipc]
created_at: 2026-12-17
closed_at: 2026-12-21
---

## Context

After: [W0-04](../w0-runtime/w0-04-broker-core.md) Broker core

## Objective

Tell a service when its first subscriber arrives and its last one leaves, so polling services only run while watched.

Files:

- `crates/splinter-ipc/src/broker.rs`
- `crates/splinter-ipc/src/interest.rs`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: no source to port, and prefix subscriptions make the counting subtle
- Verify with: `cargo test -p splinter-ipc interest::`
- Escalate if: counts need to know about service internals. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-05-subscriber-counts-and-service-hooks` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Subscribing to `system.*` counts for every `system.` channel
- [x] First and last transitions fire exactly once, including when a client disconnects without unsubscribing
- [x] Duplicate subscriptions from one client do not double-count
- [x] `cargo test -p splinter-ipc interest::` passes

## References

- `docs/architecture.md` → Process and threads
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `ae944d708088` feat(w0-05): count subscribers per channel and report first and last
<!-- docket:commit hash=ae944d708088fd2602e12203757ad3cdfa06de29 -->

### Implementation Notes

### History

- 2026-12-17T02:53:53.680Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:53.680Z -->

- 2026-12-17T02:53:53.751Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:53.751Z -->

- 2026-12-21T18:39:09.151Z — claude claimed task
<!-- docket:event id=claim-2026-12-21T18:39:09.151Z -->

- 2026-12-21 — task closed by claude
<!-- docket:event id=close-2026-12-21 -->

<!-- docket:task-log:end -->
