---
id: w0-29-dev-reload-of-surfaces
title: W0-29 Dev reload of surfaces
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c3, live-session, ui]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W0-13](../w0-runtime/w0-13-bus-bridge-in-the-js-host.md) Bus bridge in the JS host; [W0-19](../w0-runtime/w0-19-binary-wiring-and-main-loop.md) Binary wiring and main loop; [W0-27](../w0-runtime/w0-27-dev-bundle-watcher.md) Dev bundle watcher

## Objective

On a bundle change, rebuild each surface's document and JS context in place.

Files:

- `crates/splinter-ui/src/reload.rs`
- `crates/splinter/src/run.rs`

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: a live surface swaps its document, context and bus client without dropping the Wayland surface
- Verify with: `cargo test -p splinter-ui reload::`, then a live-session run by Yago
- Escalate if: memory grows with every reload. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-29-dev-reload-of-surfaces` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] The Wayland surface stays; document, JS context and subscriptions are replaced
- [ ] A bundle that fails to load keeps the old one and logs the error
- [ ] The new context gets the cached bus values, including `ui.*`, so an open drawer stays open
- [ ] An offscreen test reloads twice and checks that old subscriptions are gone
- [ ] `cargo test -p splinter-ui reload::` passes
- [ ] Yago has run it on a live session

## References

- `docs/architecture.md` → Failure handling


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:53:57.072Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:57.072Z -->

- 2026-12-17T02:53:57.141Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:57.141Z -->

- 2026-12-23T20:54:45.788Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T20:54:45.788Z -->

<!-- docket:task-log:end -->
