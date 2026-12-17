---
id: w3-25-audio-capture-stream
title: W3-25 Audio capture stream
status: wontfix
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w3-parity, c3, live-session, services]
created_at: 2026-12-17
closed_at: 2026-12-17
---

## Context

After: [W1-06](../w1-services/w1-06-pipewire-thread-and-audio-state.md) PipeWire thread and audio state; [W3-02](../w3-parity/w3-02-schema-for-desktop-and-media-services.md) Schema for desktop and media services

Owns no channels; W3-26 and W3-27 publish.

Port from:

- `../zig-shell/src/services/audio/capture.c`
- `../zig-shell/src/services/audio/capture_service.zig`
- `../zig-shell/src/services/audio/capture_buf.zig`

## Objective

Capture the default sink's monitor while someone needs it, and hand samples to the analysis code.

Files:

- `crates/splinter-services/src/audio/capture.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| visualizer | `audio.bars` | | P→S | pipewire capture + rustfft | 3 |
| beat | `audio.beat` | | P→S | hand (spectral flux on the same FFT frames) | 3 |

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: a realtime callback feeding another thread
- Verify with: `cargo build && cargo test -p splinter-services audio::`, then a live-session run by Yago
- Escalate if: samples drop under load. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-25-audio-capture-stream` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] Runs only while `audio.bars` or `audio.beat` has a subscriber
- [ ] Follows a default sink change
- [ ] No locks or allocation in the PipeWire callback
- [ ] The buffer handoff is tested (the 5 `capture_buf.zig` tests, where they still apply)
- [ ] `cargo build && cargo test -p splinter-services audio::` passes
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

- 2026-12-17T02:54:05.948Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:05.948Z -->

- 2026-12-17T02:54:06.003Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:06.003Z -->

- 2026-12-17T17:56:31.988Z — task triaged ready-for-agent -> wontfix
<!-- docket:event id=triage-2026-12-17T17:56:31.988Z -->

- 2026-12-17T18:32:01.411Z — wontfix reason: D-13: not a core feature; shells that want it use a plugin
<!-- docket:event id=wontfix-2026-12-17T18:32:01.411Z -->

- 2026-12-17 — task closed by human
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
