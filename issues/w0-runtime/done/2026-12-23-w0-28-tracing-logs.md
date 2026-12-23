---
id: w0-28-tracing-logs
title: W0-28 Tracing logs
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c1, config]
created_at: 2026-12-17
closed_at: 2026-12-23
---

## Context

After: [W0-14](../w0-runtime/w0-14-config-structs-and-validation.md) Config structs and validation; [W0-19](../w0-runtime/w0-19-binary-wiring-and-main-loop.md) Binary wiring and main loop

Port from:

- `../zig-shell/src/core/log/log.zig`

## Objective

Set up `tracing` with the level from config and the shell identity in each line.

Files:

- `crates/splinter/src/log.rs`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: small and mechanical
- Verify with: `cargo test -p splinter log::`
- Escalate if: the JS `__log` path cannot reach the subscriber. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-28-tracing-logs` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] `debug`, `info`, `warn`, `error` map to tracing levels; `RUST_LOG` overrides
- [x] Lines carry `app_id` and the module; `__log` lines also carry the surface name
- [x] Output goes to stderr
- [x] The level mapping and override are tested
- [x] `cargo test -p splinter log::` passes

## References

- `docs/dependencies.md` → Logging


## Notes

- From the implementation (2026-12-23, d9d862a, plus a fix):
  - Adds the `env-filter` feature to `tracing-subscriber`. Every line starts with `app_id=<id>`; continuation lines of multi-line messages (JS stack traces) don't. A bad `RUST_LOG` goes to stderr with eprintln and falls back to `log_level`.
  - Fix: unknown surface and plugin warnings from the user config were dropped because they came before the subscriber; they are now logged right after `starting`.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `d9d862a04607` feat(w0-28): tracing subscriber from config log_level with app_id
<!-- docket:commit hash=d9d862a046077b389bd9f3a8112a14ce10547aab -->

### Implementation Notes

#### 2026-12-21 18:49 UTC — comment — human

<!-- docket:note id=note-2026-12-21T18:49:22.412Z kind=comment -->

From W0-11: everything through __log and console.*, including console.error and exceptions from listeners, timers and frames, is logged at info with target splinter_ui::js::console. A warn filter would hide shell exceptions, so pass the level through. Messages also lack the surface name; a span around calls into JsPage would add it.

### History

- 2026-12-17T02:53:56.931Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:56.931Z -->

- 2026-12-17T02:53:57.001Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:57.001Z -->

- 2026-12-23T20:46:55.227Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T20:46:55.227Z -->

- 2026-12-23 — task closed by claude
<!-- docket:event id=close-2026-12-23 -->

<!-- docket:task-log:end -->
