---
id: w0-04-broker-core
title: W0-04 Broker core
status: in-progress
priority: P2
owner: gemini
owner_type: agent
agent_id: gemini
tags: [w0-runtime, c2, ipc]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W0-03](../w0-runtime/done/2026-12-17-w0-03-schema-registry-and-shell-channels.md) Schema registry and shell channels

Port from:

- `../zig-shell/src/core/ipc/broker.zig`
- `../zig-shell/src/core/ipc/broker_tests.zig`

## Objective

Port the broker: last-value cache, exact and prefix subscriptions, command routing with correlated replies.

Files:

- `crates/splinter-ipc/src/broker.rs`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: the outbound queue and reply ownership need a Rust shape, not a transliteration
- Verify with: `cargo test -p splinter-ipc broker::`
- Escalate if: the API needs locks or async to work. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Single-threaded, owned by the main thread. No I/O, no async runtime.
- Leave out `identify` and `ext.*` (W2-09) and the zig allocator test.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-04-broker-core` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] These 7 tests from `broker_tests.zig` are ported and pass: matching, publish to exact and prefix subscribers, cached replay to the new subscriber only, correlated replies, handler failures, unknown channel and invalid payload, invalid command payload
- [ ] Local (in-process) and remote clients use the same subscription path
- [ ] A command handler can answer later, from another thread, by correlation id
- [ ] `cargo test -p splinter-ipc broker::` passes

## References

- `docs/architecture.md` → The bus


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:53:53.539Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:53.539Z -->

- 2026-12-17T02:53:53.614Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:53.614Z -->

- 2026-12-17T21:22:04.542Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T21:22:04.542Z -->

<!-- docket:task-log:end -->
