---
id: w2-10-plugin-supervisor
title: W2-10 Plugin supervisor
status: ready-for-agent
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w2-surfaces-ext, c2, services]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W2-09](../w2-surfaces-ext/w2-09-plugin-identity-in-the-broker.md) Plugin identity in the broker

Port from:

- `../zig-shell/src/core/plugins/manager.zig`

## Objective

Start, restart and stop the plugins from the config.

Files:

- `crates/splinter/src/plugins.rs`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: process groups, backoff and reload together
- Verify with: `cargo test -p splinter plugins::`
- Escalate if: children survive the daemon. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- No polling: await the child.

## Acceptance Criteria

- [ ] `command` is started with `SPLINTER_SOCKET` set, relative to the shell directory
- [ ] Backoff of 1 s doubling to 30 s when `restart_on_exit`, tested with paused time
- [ ] Plugin output goes to the log with the plugin name
- [ ] Shutdown and reload stop removed plugins, with a kill after a timeout
- [ ] `cargo test -p splinter plugins::` passes

## References

- `docs/services.md` → Plugins
- `docs/config.md` → Reload


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:02.916Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:02.916Z -->

- 2026-12-17T02:54:02.983Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:02.983Z -->

<!-- docket:task-log:end -->
