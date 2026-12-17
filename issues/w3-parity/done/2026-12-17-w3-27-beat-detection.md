---
id: w3-27-beat-detection
title: W3-27 Beat detection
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

After: [W3-26](../w3-parity/w3-26-visualizer-bars.md) Visualizer bars

**Needs info:** the accuracy target and the meaning of each event (per beat, or per tempo change) need a short spec; the BPM figures above are a proposal.

Port from:

- `../zig-shell/src/services/audio/beat_service.zig`
- `../zig-shell/src/services/audio/beat.c` (aubio wrapper, dropped)

## Objective

Estimate the tempo from spectral flux on the visualizer's FFT frames.

Files:

- `crates/splinter-services/src/audio/beat.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| beat | `audio.beat` | | P→S | hand (spectral flux on the same FFT frames) | 3 |

Owns: `audio.beat`

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: an algorithm with no source to port
- Verify with: `cargo build && cargo test -p splinter-services audio::`, then a live-session run by Yago
- Escalate if: accuracy on real music is clearly worse than aubio. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-27-beat-detection` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] Synthetic click tracks at 90, 120 and 150 BPM are detected within 3%
- [ ] Silence publishes no beats
- [ ] Shares the FFT with W3-26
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

- 2026-12-17T02:54:06.163Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:06.163Z -->

- 2026-12-17T02:54:06.217Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:54:06.217Z -->

- 2026-12-17T17:56:32.091Z — task triaged needs-info -> wontfix
<!-- docket:event id=triage-2026-12-17T17:56:32.091Z -->

- 2026-12-17T18:32:01.530Z — wontfix reason: D-13: not a core feature; shells that want it use a plugin
<!-- docket:event id=wontfix-2026-12-17T18:32:01.530Z -->

- 2026-12-17 — task closed by human
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
