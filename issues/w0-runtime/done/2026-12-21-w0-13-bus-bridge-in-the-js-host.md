---
id: w0-13-bus-bridge-in-the-js-host
title: W0-13 Bus bridge in the JS host
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c3, ui, ipc]
created_at: 2026-12-17
closed_at: 2026-12-21
---

## Context

After: [W0-04](../w0-runtime/w0-04-broker-core.md) Broker core; [W0-11](../w0-runtime/w0-11-move-the-js-host-and-renderers-into-splinter-ui.md) Move the JS host and renderers into splinter-ui

## Objective

Connect each JS context to the broker through `__busSend` and the bundle export `busReceive`.

Files:

- `crates/splinter-ui/src/js/bus.rs`
- `crates/splinter-ui/src/js/mod.rs`

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: a command handler can publish back into the context that is still running
- Verify with: `cargo test -p splinter-ui bus::`
- Escalate if: re-entrancy can only be avoided by changing the broker API. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Envelopes cross as JSON strings.
- An event that changes nothing must not request a frame.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-13-bus-bridge-in-the-js-host` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] `__busSend(json)` reaches the broker as that surface's client
- [x] Events queue while JS is running and are delivered after it returns, in order
- [x] Dropping a surface removes its subscriptions
- [x] Invalid JSON from the bundle is logged with the surface name and does not panic
- [x] An offscreen test covers subscribe, cached replay, command and reply
- [x] `cargo test -p splinter-ui bus::` passes

## References

- `docs/sdk.md` → Bus client
- `docs/architecture.md` → The bus


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `77d46fbfffa8` feat(w0-13): connect each surface's JS to the broker
<!-- docket:commit hash=77d46fbfffa8b0d86a9d92d2e83ac5b1a2f5b543 -->

### Implementation Notes

#### 2026-12-21 20:43 UTC — comment — claude

<!-- docket:note id=note-2026-12-21T20:43:48.932Z kind=comment -->

For W0-19: call App::pump_bus every loop turn after after_dispatch; its contract is in the rustdoc. App and ShellSurface bus code compiles but has not run in a live Wayland session, so check it there, including closing a surface from a bus message. busReceive is optional in the host (one warning if missing); the Svelte preset requires it. docs/sdk.md does not say so yet.

### History

- 2026-12-17T02:53:54.800Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:54.800Z -->

- 2026-12-17T02:53:54.873Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:54.873Z -->

- 2026-12-21T20:09:07.254Z — claude claimed task
<!-- docket:event id=claim-2026-12-21T20:09:07.254Z -->

- 2026-12-21 — task closed by claude
<!-- docket:event id=close-2026-12-21 -->

<!-- docket:task-log:end -->
