---
id: w2-10-plugin-supervisor
title: W2-10 Plugin supervisor
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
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
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w2-10-plugin-supervisor` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] `command` is started relative to the shell directory, registered from its config entry, and exchanges one envelope per line over stdin and stdout (D-09)
- [ ] A stdout line that is not a valid envelope is logged and ignored; a very long line cannot exhaust memory
- [ ] A plugin that stops reading stdin does not block the daemon
- [ ] Backoff of 1 s doubling to 30 s when `restart_on_exit`, tested with paused time
- [ ] stderr goes to the log with the plugin name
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

#### 2026-12-21 18:17 UTC — spp-scope — codex

<!-- docket:note id=note-2026-12-21T18:17:25.112Z kind=spp-scope -->

SPP planning update (docs/plugins.md). After W0-18, W2-09 and W2-15. Replace config command registration and raw envelope logging with the SPP exec lifecycle. Include plugins.rs, services-thread and reload wiring, and tests. Launch the package entry in its own directory with SPP_PLUGIN, bind identity, enforce hello/welcome/reject and ready deadlines, deliver context, private config and logging. Bound UTF-8 lines and queues, omit malformed payloads from logs. Test startup rejection without retry, unexpected exits with configured 1–30 s backoff, suspend/resume, reasoned stop with cleanup and 3 s TERM / 2 s KILL escalation. Preserve existing nonblocking, shutdown, reload and test requirements. No system.exec capability required.

### History

- 2026-12-17T02:54:02.916Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:02.916Z -->

- 2026-12-17T02:54:02.983Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:02.983Z -->

- 2026-12-24T11:52:01.461Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T11:52:01.461Z -->

<!-- docket:task-log:end -->
