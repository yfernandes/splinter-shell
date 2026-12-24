---
id: w2-07-lua-state-and-subscribe
title: W2-07 Lua state and subscribe
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext, c2, config, ipc]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W2-06](../w2-surfaces-ext/w2-06-lua-runtime-and-config-layer.md) Lua runtime and config layer; [W0-04](../w0-runtime/w0-04-broker-core.md) Broker core

Port from:

- `../zig-shell/src/core/lua/lua.zig` (`luaStateGet`, `luaSubscribe`)
- `../zig-shell/src/core/lua/json_lua.zig`

## Objective

Bind `state.get` and `subscribe` to the broker, through channels from the Lua thread.

Files:

- `crates/splinter/src/lua/bus.rs`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: the broker is on another thread, and events must not pile up behind a slow callback
- Verify with: `cargo test -p splinter lua::bus::`
- Escalate if: a callback that subscribes or errors breaks delivery to others. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w2-07-lua-state-and-subscribe` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] `state.get` returns the cached value or `nil`
- [ ] Prefix subscriptions work, and callbacks run on the Lua thread
- [ ] A failing callback is logged with file and line and stays subscribed
- [ ] Events queued behind a slow callback keep only the latest value per channel
- [ ] Reload drops the old VM's subscriptions
- [ ] `cargo test -p splinter lua::bus::` passes

## References

- `docs/sdk.md` → Lua


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:02.490Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:02.490Z -->

- 2026-12-17T02:54:02.559Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:02.559Z -->

- 2026-12-24T23:43:39.608Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T23:43:39.608Z -->

<!-- docket:task-log:end -->
