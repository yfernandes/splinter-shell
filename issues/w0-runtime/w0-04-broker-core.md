---
id: w0-04-broker-core
title: W0-04 Broker core
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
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

- [x] These 7 tests from `broker_tests.zig` are ported and pass: matching, publish to exact and prefix subscribers, cached replay to the new subscriber only, correlated replies, handler failures, unknown channel and invalid payload, invalid command payload
- [x] Local (in-process) and remote clients use the same subscription path
- [x] A command handler can answer later, from another thread, by correlation id
- [x] `cargo test -p splinter-ipc broker::` passes

## References

- `docs/architecture.md` → The bus


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

#### 2026-12-17 21:32 UTC — needs-review — gemini

<!-- docket:note id=note-2026-12-17T21:32:02.124Z kind=needs-review -->

Commits 201fb63 and 89e34ed (fix) on easy-tasks. Model: gemini-4-carbon-medium, 357 s, 0 retries.
Checked: whole diff, 33 tests, clippy, fmt. Keeping a client's messages after disconnect makes its test fail.
Codex checkpoint, 2 findings, both right and fixed by me with tests:
1. serde accepts positional arrays for structs and the original JSON was forwarded. Fixed in schema/mod.rs, which is W0-03 code.
2. A client could reuse a pending correlation id. Now refused through Err from handle, not an error envelope, which would carry the id of the running command.
Differences from zig: overlapping subscriptions deliver once; no separate local-callback path, in-process clients drain the same queue.
Doubts: a command nobody completes stays pending until its client leaves (the SDK gives up after 5 s). The outbound queue has no limit; a slow socket client needs one in the socket server.

### History

- 2026-12-17T02:53:53.539Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:53.539Z -->

- 2026-12-17T02:53:53.614Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:53.614Z -->

- 2026-12-17T21:22:04.542Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T21:22:04.542Z -->

- 2026-12-17T21:32:02.238Z — gemini released task
<!-- docket:event id=release-2026-12-17T21:32:02.238Z -->

- 2026-12-17T21:32:02.291Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-17T21:32:02.291Z -->

- 2026-12-18T18:26:43.035Z — claude claimed task
<!-- docket:event id=claim-2026-12-18T18:26:43.035Z -->

<!-- docket:task-log:end -->
