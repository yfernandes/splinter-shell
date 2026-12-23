---
id: w0-24-ipc-socket-server
title: W0-24 IPC socket server
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c2, ipc, services]
created_at: 2026-12-17
closed_at: 2026-12-23
---

## Context

After: [W0-04](../w0-runtime/w0-04-broker-core.md) Broker core; [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx

Port from:

- `../zig-shell/src/core/ipc/socket_server.zig`

## Objective

Serve the bus on the Unix socket with newline-delimited envelopes.

Files:

- `crates/splinter-services/src/socket.rs`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: partial lines, slow clients and stale sockets
- Verify with: `cargo test -p splinter-services socket::`
- Escalate if: a slow client can only be handled by blocking the broker. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-24-ipc-socket-server` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Socket at the W0-15 path, mode 0600, parent directory created
- [x] A stale socket file is replaced; a live one is an error
- [x] Tests over a temporary socket cover subscribe with replay, command and reply, split lines, two clients and disconnect
- [x] A client that stops reading is dropped after a bounded queue fills
- [x] `cargo test -p splinter-services socket::` passes

## References

- `docs/architecture.md` → The bus


## Notes

- From the implementation (2026-12-23, 7a0e27b, 39c57c1):
  - Inbound lines travel to the main loop over an unbounded calloop channel, so a client flooding valid lines can grow memory. A real fix needs per-client read pacing.
  - Two instances starting at the same instant can race the stale-socket check.
  - Verified live: a Python client got the `shell.monitors` and `system.cpu` replay and live updates, and the socket was removed on SIGTERM.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `39c57c174890` test(w0-24): wait for the marker in the slow-client test
<!-- docket:commit hash=39c57c174890d8f98d6d3ea55136845127092b54 -->

### Implementation Notes

#### 2026-12-21 18:17 UTC — spp-scope — codex

<!-- docket:note id=note-2026-12-21T18:17:24.947Z kind=spp-scope -->

SPP planning update (docs/plugins.md). Keep the native Unix socket on Envelope v1 for ctl and other native clients. Test that identify cannot register a plugin or claim ext.*. SPP hello belongs on the supervised child connection in W2-10. No SPP dependency here.

### History

- 2026-12-17T02:53:56.371Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:56.371Z -->

- 2026-12-17T02:53:56.442Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:56.442Z -->

- 2026-12-23T20:05:42.127Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T20:05:42.127Z -->

- 2026-12-23 — task closed by claude
<!-- docket:event id=close-2026-12-23 -->

<!-- docket:task-log:end -->
