---
id: w3-23-screen-recorder
title: W3-23 Screen recorder
status: wontfix
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w3-parity, c2, live-session, services]
created_at: 2026-12-17
closed_at: 2026-12-17
---

## Context

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W3-02](../w3-parity/w3-02-schema-for-desktop-and-media-services.md) Schema for desktop and media services

Port from:

- `../zig-shell/src/services/recorder/service.zig`

## Objective

Run a recorder process and report its state.

Files:

- `crates/splinter-services/src/recorder/mod.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| recorder | `recorder.state` | `recorder.start`, `.stop`, `.toggle_pause` | S | hand (tokio::process, wf-recorder or gpu-screen-recorder) | 3 |

Owns: `recorder.state`, `recorder.start`, `recorder.stop`, `recorder.toggle_pause`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: signals and pause differ per backend
- Verify with: `cargo build && cargo test -p splinter-services recorder::`, then a live-session run by Yago
- Escalate if: pause is not supported by one backend. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- zig falls back to ffmpeg; the spec replaces it with gpu-screen-recorder.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-23-screen-recorder` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] wf-recorder or gpu-screen-recorder, whichever is installed; neither gives `available: false`
- [ ] Stop finalises the file, with a kill after 3 s
- [ ] A recorder that dies returns to idle
- [ ] State changes are tested with a fake recorder script
- [ ] `cargo build && cargo test -p splinter-services recorder::` passes
- [ ] Yago has run it on a live session

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:05.741Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:05.741Z -->

- 2026-12-17T02:54:05.795Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:05.795Z -->

- 2026-12-17T17:56:31.879Z — task triaged ready-for-agent -> wontfix
<!-- docket:event id=triage-2026-12-17T17:56:31.879Z -->

- 2026-12-17T18:32:01.297Z — wontfix reason: D-13: not a core feature; shells that want it use a plugin
<!-- docket:event id=wontfix-2026-12-17T18:32:01.297Z -->

- 2026-12-17 — task closed by human
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
