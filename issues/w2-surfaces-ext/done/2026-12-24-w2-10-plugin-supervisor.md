---
id: w2-10-plugin-supervisor
title: W2-10 Plugin supervisor
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext, c2, services]
created_at: 2026-12-17
closed_at: 2026-12-24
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

- [x] `command` is started relative to the shell directory, registered from its config entry, and exchanges one envelope per line over stdin and stdout (D-09). Replaced by the spp-scope note: a package `entry` runs in its own directory and speaks SPP
- [x] A stdout line that is not a valid envelope is logged and ignored; a very long line cannot exhaust memory
- [x] A plugin that stops reading stdin does not block the daemon
- [x] Backoff of 1 s doubling to 30 s when `restart_on_exit`, tested with paused time
- [x] stderr goes to the log with the plugin name
- [x] Shutdown and reload stop removed plugins, with a kill after a timeout
- [x] `cargo test -p splinter plugins::` passes

## References

- `docs/services.md` → Plugins
- `docs/config.md` → Reload


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `b211739ea5ac` feat(w2-10): forward plugin demand and describe plugin reloads
<!-- docket:commit hash=b211739ea5ac35b605427e8f629ad7d0b40e4482 -->

### Implementation Notes

#### 2026-12-21 18:17 UTC — spp-scope — codex

<!-- docket:note id=note-2026-12-21T18:17:25.112Z kind=spp-scope -->

SPP planning update (docs/plugins.md). After W0-18, W2-09 and W2-15. Replace config command registration and raw envelope logging with the SPP exec lifecycle. Include plugins.rs, services-thread and reload wiring, and tests. Launch the package entry in its own directory with SPP_PLUGIN, bind identity, enforce hello/welcome/reject and ready deadlines, deliver context, private config and logging. Bound UTF-8 lines and queues, omit malformed payloads from logs. Test startup rejection without retry, unexpected exits with configured 1–30 s backoff, suspend/resume, reasoned stop with cleanup and 3 s TERM / 2 s KILL escalation. Preserve existing nonblocking, shutdown, reload and test requirements. No system.exec capability required.

#### 2026-12-24 12:39 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T12:39:38.566Z kind=comment -->

Done as the spp-scope note amends it. The module is a directory, crates/splinter/src/plugins/. Real-process tests: crates/splinter/tests/plugins.rs. Checked: full cargo test with master merged, plugin tests 5 more times. Claude ran it on Yago's live session on a headless output, 2026-12-24: restart after a kill in 1 s, clean exit with a plugin that ignores stop, same wakeups with and without an idle plugin (main 9, services 30 in 60 s).
Choices Yago may want to change: a broken package is skipped at startup with an error, but then every reload fails until it is fixed or disabled; system.log is granted only if the package asks for it.
Limits: after SIGKILL of the daemon the plugin dies but its own helper processes survive; a plugin that ignores stop delays exit by up to 5 s; retained state has no size limit; a live reload was not tried and the run.rs wiring has no automated test.

### History

- 2026-12-17T02:54:02.916Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:02.916Z -->

- 2026-12-17T02:54:02.983Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:02.983Z -->

- 2026-12-24T11:52:01.461Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T11:52:01.461Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
