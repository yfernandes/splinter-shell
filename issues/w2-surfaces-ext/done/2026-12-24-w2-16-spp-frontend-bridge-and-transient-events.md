---
id: w2-16-spp-frontend-bridge-and-transient-events
title: W2-16 SPP frontend bridge and transient events
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext]
created_at: 2026-12-21
closed_at: 2026-12-24
---

## Context

After: W2-09, W0-06 and W0-08. See docs/plugins.md and docs/config.md. Check dependencies before claiming.

## Objective

Connect authorized plugin state, events and commands to the native typed bus and SDK without granting socket clients or unrelated surfaces private access.

Files: crates/splinter-ipc/src/, packages/sdk/, host wiring as needed and docs/sdk.md.

## Model routing

- Complexity: c3
- Verify with: cargo test -p splinter-ipc, cargo xtask ipc-types and SDK tests
- Escalate a required change to native Envelope v1 or a conflict with the reviewed SPP draft.

## Constraints

- Keep the framework build independent of the sibling spike and spec workspaces.
- Claim with --worktree pointing at the implementation checkout. Include w2-16-spp-frontend-bridge-and-transient-events in the commit message.

## Acceptance Criteria

- [x] Route public greeting state under ext.hello.greeting. Validate alias mapping, preserve dotted and mixed-case keys without collisions and separate message kinds.
- [x] Test atomic snapshot, deep-equal dedupe, absence versus null, invalidation and surviving watches across restart. No replay for transient events. Test bounded overflow and first/last demand.
- [x] Test frontend identity and public defaults. Reject state writes and handler registration by frontends. Deny unauthorized reads, wildcard replay, calls and events before dispatch.
- [x] Protect sensitive keys and payloads in diagnostics. Add a synthetic marker test. Dispose frontend subscriptions with the surface.
- [x] Generate stable bridge types from Rust and test the SDK against fixtures for state, command errors and transient listeners. Existing native clients still pass.

## References

- docs/plugins.md
- docs/architecture.md

## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `230060d18dd8` feat(w2-16): plugin frontend bridge with bounded transient events
<!-- docket:commit hash=230060d18dd82f1199f14d17ef698b83a9cd2974 -->

### Implementation Notes

#### 2026-12-24 12:16 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T12:16:19.917Z kind=comment -->

Merged to master (230060d). Envelope v1 unchanged. Channels: state and commands on ext.<alias>.<key>, transient events on ext-event.<alias>.<key>, keys that are no valid channel on ext-key.*, found with the typed command plugins.resolve. SDK: plugin(ipc, alias) with watch, state, on, status, call, dispose; absent is undefined, null stays null.
Edits beyond the list: splinter-services socket.rs and new outbox.rs (the tokio channel cannot drop its oldest entry), splinter-ui js/bus.rs (log redaction), docs/plugins.md, docs/architecture.md, rebuilt fixture bundles.
Evidence: tests against the real host and broker, SDK tests replay a recording that a Rust test keeps fresh. NOT run in a live shell: the host is wired up in W2-10 and exercised in W2-11.
Seen once: 1 of 3 packages/svelte tests failed in a 33 s run under heavy build load, test name not captured. Passed on the agent's rerun and 5 of 5 on the orchestrator's.
Limits: a stopped, private or undeclared command all read as unavailable in the SDK. SPP error data does not reach native clients. An SDK timeout does not cancel the handler (the host's 30 s limit does). status() is silent until the first launch. Mock mode has no plugin fixtures; suggested follow-up after W2-11.

### History

- 2026-12-21T18:17:01.394Z — task created by human
<!-- docket:event id=create-2026-12-21T18:17:01.394Z -->

- 2026-12-21T18:17:01.442Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-21T18:17:01.442Z -->

- 2026-12-24T11:52:01.599Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T11:52:01.599Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
