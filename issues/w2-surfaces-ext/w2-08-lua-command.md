---
id: w2-08-lua-command
title: W2-08 Lua command
status: needs-info
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w2-surfaces-ext, c2, config, ipc]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W2-07](../w2-surfaces-ext/w2-07-lua-state-and-subscribe.md) Lua state and subscribe

Waits on open decision: [D-07](../decisions/d-07-lua-command-form.md) Lua command form. Stays at `needs-info` until it closes.

Port from:

- `../zig-shell/src/core/lua/lua.zig` (`luaCommand`)

## Objective

Bind `command()` in the form D-07 settles on.

Files:

- `crates/splinter/src/lua/command.rs`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: a synchronous call on the thread that also delivers the reply
- Verify with: `cargo test -p splinter lua::command::`
- Escalate if: the synchronous form deadlocks for services on the main thread. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.

## Acceptance Criteria

- [ ] Returns the reply or raises with file and line
- [ ] A timeout applies and is tested
- [ ] Calling it while a frame is drawn is refused
- [ ] Works for main-thread and services-thread commands
- [ ] `cargo test -p splinter lua::command::` passes

## References

- `docs/sdk.md` → Lua


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:02.634Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:02.634Z -->

- 2026-12-17T02:54:02.706Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:54:02.706Z -->

<!-- docket:task-log:end -->
