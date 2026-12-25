---
id: w2-08-lua-command
title: W2-08 Lua command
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

After: [W2-07](../w2-surfaces-ext/w2-07-lua-state-and-subscribe.md) Lua state and subscribe

Decided 2026-12-17, see `docs/roadmap.md`: [D-07](../decisions/done/2026-12-17-d-07-lua-command-form.md) Lua command form.

Port from:

- `../zig-shell/src/core/lua/lua.zig` (`luaCommand`)

## Objective

Bind `command(channel, args)`: it waits on the Lua thread for the reply (D-07).

Files:

- `crates/splinter/src/lua/command.rs`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: the reply has to be matched across threads, with a timeout
- Verify with: `cargo test -p splinter lua::command::`
- Escalate if: waiting on the Lua thread can block the main thread. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w2-08-lua-command` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Returns the reply or raises with file and line
- [x] Raises after 5 s without a reply, and a late reply is dropped; both tested
- [x] The main thread never waits on the Lua thread while a command is pending
- [x] Works for main-thread and services-thread commands
- [x] `cargo test -p splinter lua::command::` passes

## References

- `docs/sdk.md` → Lua


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

#### 2026-12-25 00:20 UTC — comment — claude

<!-- docket:note id=note-2026-12-25T00:20:52.671Z kind=comment -->

Merged. Raises after 5 s and drops a late reply; the main thread never waits. Refused from Lua: auth.*, polkit.*, greetd.*, any secret command, session.unlock, shell.reload. A pending command raises when a reload begins. session.lock can take longer than 5 s, so it may raise although the lock succeeds. A tail call (return command(...)) loses the line number. Commit 691a0c3.

### History

- 2026-12-17T02:54:02.634Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:02.634Z -->

- 2026-12-17T02:54:02.706Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:54:02.706Z -->

- 2026-12-17T18:19:32.286Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T18:19:32.286Z -->

- 2026-12-24T23:43:39.691Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T23:43:39.691Z -->

<!-- docket:task-log:end -->
