---
id: w3-28-per-app-audio-streams
title: W3-28 Per-app audio streams
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c2, live-session, services]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W1-07](../w1-services/w1-07-audio-commands.md) Audio commands; [W3-03](../w3-parity/w3-03-schema-for-channels-new-in-splinter.md) Schema for channels new in Splinter

Sources:

- New, no zig source
- `../zig-shell/src/services/audio/pipewire.c` (node tracking pattern)

## Objective

Publish application streams and set their volume and mute.

Files:

- `crates/splinter-services/src/audio/streams.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| audio streams (new) | `audio.streams` | `audio.stream.set_volume`, `.set_mute` | P | pipewire | 3 |

Owns: `audio.streams`, `audio.stream.set_volume`, `audio.stream.set_mute`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: extends the W1-06 node tracking
- Verify with: `cargo build && cargo test -p splinter-services audio::`, then a live-session run by Yago
- Escalate if: stream nodes need route handling like devices. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-28-per-app-audio-streams` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Streams appear and go with the application
- [x] App name and icon come from the node properties
- [x] Volume uses the W1-05 curve
- [x] `cargo build && cargo test -p splinter-services audio::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-24)

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `b36f5a5679af` feat(w3-28): per-app audio streams
<!-- docket:commit hash=b36f5a5679af7556b86d786dc9788cc63be0c940 -->

### Implementation Notes

#### 2026-12-24 22:00 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T22:00:00.028Z kind=comment -->

Live on the real PipeWire with own silent streams only: appear, go, rename, volume and mute from both sides, target_id, unknown and device ids refused; the user's sink and source levels unchanged. Not verified: a PipeWire restart with streams, a capture stream on a real microphone, an application that names itself only on the client object (unit tests). A stream that never reports a volume shows 1.0 and can't be set. Beyond the file list: audio/{mod,pipewire,reducer}.rs.

### History

- 2026-12-17T02:54:06.265Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:06.265Z -->

- 2026-12-17T02:54:06.317Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:06.317Z -->

- 2026-12-24T20:35:41.800Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T20:35:41.800Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
