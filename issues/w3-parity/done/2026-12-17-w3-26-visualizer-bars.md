---
id: w3-26-visualizer-bars
title: W3-26 Visualizer bars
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

After: [W3-25](../w3-parity/w3-25-audio-capture-stream.md) Audio capture stream

**Needs info:** the specs do not say where the bar count comes from (zig used a config field that is now shell-owned `settings.bar_count`).

Port from:

- `../zig-shell/src/services/audio/cava_service.zig`
- `../zig-shell/src/services/audio/cava.c` (wrapper only; the algorithm is in upstream cava `cavacore.c`)

## Objective

Turn captured samples into smoothed bars with `rustfft`.

Files:

- `crates/splinter-services/src/audio/bars.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| visualizer | `audio.bars` | | P→S | pipewire capture + rustfft | 3 |

Owns: `audio.bars`

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: signal processing to port from upstream, judged by eye
- Verify with: `cargo build && cargo test -p splinter-services audio::`, then a live-session run by Yago
- Escalate if: the result needs per-device tuning. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-26-visualizer-bars` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] Tests with sine waves put the energy in the right bar
- [ ] Silence settles to `settled: true` and publishing stops
- [ ] FFT and smoothing are pure functions
- [ ] Looks comparable to cava side by side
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

- 2026-12-17T02:54:06.056Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:06.056Z -->

- 2026-12-17T02:54:06.112Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:54:06.112Z -->

- 2026-12-17T17:56:32.042Z — task triaged needs-info -> wontfix
<!-- docket:event id=triage-2026-12-17T17:56:32.042Z -->

- 2026-12-17T18:32:01.472Z — wontfix reason: D-13: not a core feature; shells that want it use a plugin
<!-- docket:event id=wontfix-2026-12-17T18:32:01.472Z -->

- 2026-12-17 — task closed by human
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
