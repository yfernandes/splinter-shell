---
id: w2-16-spp-frontend-bridge-and-transient-events
title: W2-16 SPP frontend bridge and transient events
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext]
created_at: 2026-12-21
closed_at: null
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

- [ ] Route public greeting state under ext.hello.greeting. Validate alias mapping, preserve dotted and mixed-case keys without collisions and separate message kinds.
- [ ] Test atomic snapshot, deep-equal dedupe, absence versus null, invalidation and surviving watches across restart. No replay for transient events. Test bounded overflow and first/last demand.
- [ ] Test frontend identity and public defaults. Reject state writes and handler registration by frontends. Deny unauthorized reads, wildcard replay, calls and events before dispatch.
- [ ] Protect sensitive keys and payloads in diagnostics. Add a synthetic marker test. Dispose frontend subscriptions with the surface.
- [ ] Generate stable bridge types from Rust and test the SDK against fixtures for state, command errors and transient listeners. Existing native clients still pass.

## References

- docs/plugins.md
- docs/architecture.md

## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-21T18:17:01.394Z — task created by human
<!-- docket:event id=create-2026-12-21T18:17:01.394Z -->

- 2026-12-21T18:17:01.442Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-21T18:17:01.442Z -->

- 2026-12-24T11:52:01.599Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T11:52:01.599Z -->

<!-- docket:task-log:end -->
