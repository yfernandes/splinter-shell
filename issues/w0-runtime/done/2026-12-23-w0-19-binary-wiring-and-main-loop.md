---
id: w0-19-binary-wiring-and-main-loop
title: W0-19 Binary wiring and main loop
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c3, live-session, config, ipc]
created_at: 2026-12-17
closed_at: 2026-12-23
---

## Context

After: [W0-12](../w0-runtime/w0-12-split-the-spike-main-into-surface-modules.md) Split the spike main into surface modules; [W0-13](../w0-runtime/w0-13-bus-bridge-in-the-js-host.md) Bus bridge in the JS host; [W0-16](../w0-runtime/w0-16-manifest-file-loading.md) Manifest file loading; [W0-17](../w0-runtime/w0-17-config-layering-and-merge.md) Config layering and merge; [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx

## Objective

Make `splinter-shell [SHELL]` load the config, start the broker, services thread and UI on one calloop loop, and shut down cleanly.

Files:

- `crates/splinter/src/main.rs`
- `crates/splinter/src/cli.rs`
- `crates/splinter/src/run.rs`

Owns: `config.settings`

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: startup and shutdown order across threads, JS contexts and Wayland
- Verify with: `cargo test -p splinter cli::`, then a live-session run by Yago
- Escalate if: shutdown hangs or needs a forced exit. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-19-binary-wiring-and-main-loop` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] `splinter-shell [SHELL]` resolves the shell through W0-15
- [x] A missing bundle or invalid config fails before any Wayland connection, with a clear message
- [x] `config.settings` is published at startup
- [x] SIGTERM and SIGINT stop services, remove surfaces and exit 0
- [x] A JS exception is logged with the surface name and the surface keeps its last frame
- [x] `cargo test -p splinter cli::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live Hyprland session with Yago's go-ahead, 2026-12-23)

## References

- `docs/architecture.md`
- `docs/sdk.md` → CLI
- `docs/config.md` → Reload


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `7281c7b9688b` feat(w0-19): wire the binary and main loop
<!-- docket:commit hash=7281c7b9688ba42c79e73982daf3767bcd0cec4c -->

### Implementation Notes

### History

- 2026-12-17T02:53:55.657Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:55.657Z -->

- 2026-12-17T02:53:55.723Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:55.723Z -->

- 2026-12-22T16:40:06.900Z — claude claimed task
<!-- docket:event id=claim-2026-12-22T16:40:06.900Z -->

- 2026-12-23T19:21:42.108Z — claude claim expired
<!-- docket:event id=expiry-2026-12-22T20:40:06.891Z -->

- 2026-12-23T19:21:57.321Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T19:21:57.321Z -->

- 2026-12-23 — task closed by claude
<!-- docket:event id=close-2026-12-23 -->

<!-- docket:task-log:end -->
