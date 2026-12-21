---
id: w0-18-services-thread-and-servicectx
title: W0-18 Services thread and ServiceCtx
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c3, services, ipc]
created_at: 2026-12-17
closed_at: 2026-12-21
---

## Context

After: [W0-04](../w0-runtime/w0-04-broker-core.md) Broker core; [W0-05](../w0-runtime/w0-05-subscriber-counts-and-service-hooks.md) Subscriber counts and service hooks

## Objective

Create the tokio services thread, the channels to and from the main loop, and the `ServiceCtx` every service uses.

Files:

- `crates/splinter-services/src/runtime.rs`
- `crates/splinter-services/src/ctx.rs`
- `crates/splinter-services/src/lib.rs`

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: two event loops, shutdown and panic isolation; every service copies this shape
- Verify with: `cargo test -p splinter-services runtime::`
- Escalate if: a service needs to block the runtime, or the broker has to be shared across threads. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- The broker stays on the main thread.
- The tokio features are the ones in `docs/dependencies.md`.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-18-services-thread-and-servicectx` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] One current-thread tokio runtime on its own thread; events go out on `calloop::channel`, commands come in on `tokio::sync::mpsc`
- [x] `ServiceCtx` offers `publish`, `reply`, `on_first_subscriber`, `on_last_unsubscriber`
- [x] A panicking service is logged, its channels are marked unavailable and the others keep running
- [x] A restart-with-backoff helper exists, with a paused-time test
- [x] A fake service in the tests covers publish, command, reply and clean shutdown
- [x] Module docs show the pattern W1 services copy
- [x] `cargo test -p splinter-services runtime::` passes

## References

- `docs/architecture.md` → Process and threads, Failure handling
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `93762865dec6` feat(w0-18): add the services thread and ServiceCtx
<!-- docket:commit hash=93762865dec6f9b892e9f704b9b8e00171713a5c -->

### Implementation Notes

#### 2026-12-21 19:09 UTC — comment — claude

<!-- docket:note id=note-2026-12-21T19:09:34.744Z kind=comment -->

Design settled with Yago 2026-12-21: (1) each service declares an unavailable payload per event channel at registration, and the runtime publishes it when the service panics; no available field is added to payloads. (2) Commands pending in a service that dies fail at once instead of timing out. (3) ServiceCtx does not assume tokio, because the PipeWire thread (W1-06) uses it too. (4) tokio test-util as a dev-dependency of splinter-services; Cargo.toml and Cargo.lock are in scope for that.

#### 2026-12-21 19:54 UTC — comment — claude

<!-- docket:note id=note-2026-12-21T19:54:55.267Z kind=comment -->

Two Codex reviews. The last fixes (own-thread stop and watched delivery) are tested but were not reviewed again, and no live PipeWire loop has run. Open for Yago: whether one-off events (notifications.posted, notifications.closed, image.ready, fs.changed) may be declared without an unavailable payload, so a crash publishes nothing. Decide before W1-22.

### History

- 2026-12-17T02:53:55.514Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:55.514Z -->

- 2026-12-17T02:53:55.582Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:55.582Z -->

- 2026-12-21T19:09:34.694Z — claude claimed task
<!-- docket:event id=claim-2026-12-21T19:09:34.694Z -->

- 2026-12-21 — task closed by claude
<!-- docket:event id=close-2026-12-21 -->

<!-- docket:task-log:end -->
