---
id: w1-07-audio-commands
title: W1-07 Audio commands
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w1-services, c3, live-session, services]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W1-06](../w1-services/w1-06-pipewire-thread-and-audio-state.md) PipeWire thread and audio state

Port from:

- `../zig-shell/src/services/audio/pipewire.c`
- `../zig-shell/src/services/audio/service.zig` (`handleSetVolume`, `handleSetMute`, `handleSetDefault`)

## Objective

Set volume, mute and the default device.

Files:

- `crates/splinter-services/src/audio/commands.rs`
- `crates/splinter-services/src/audio/pipewire.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| audio | `audio.sinks`, `.sources`, `.default`, `.sink.default` | `audio.set_volume`, `.set_mute`, `.set_default` | P | pipewire | 1 |

Owns: `audio.set_volume`, `audio.set_mute`, `audio.set_default`

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: writing SPA pods and device routes is easy to get subtly wrong
- Verify with: `cargo build && cargo test -p splinter-services audio::`, then a live-session run by Yago
- Escalate if: volume only changes on the node and not on the device route. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-07-audio-commands` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Volume uses the perceptual curve from W1-05 and keeps the channel balance
- [x] Setting the default survives a reconnect
- [x] The new state comes back through the normal events
- [x] An unknown id replies `ok: false`
- [x] `cargo build && cargo test -p splinter-services audio::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-23)

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `87c700f20e38` feat(w1-07): set volume, mute and the default device
<!-- docket:commit hash=87c700f20e384a6b836abc9ba0b6c6d62697906c -->

### Implementation Notes

#### 2026-12-24 01:45 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T01:45:22.380Z kind=comment -->

Also edits audio/mod.rs (command declarations). A volume or mute goes to the active device route (save: true) when the node has one, else to the node's Props. Live on Yago's session: volume and mute changed the speaker route and were restored; default switched to a temporary null sink and back; balance kept on the null sink, also through 0. Default surviving a reconnect was tested with an isolated PipeWire and WirePlumber. ok: true means PipeWire was asked; a later refusal is only in the debug log. set_volume does not unmute. Not verified: Bluetooth routes, switching profile or port while running, hardware sources.

### History

- 2026-12-17T02:53:58.631Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:58.631Z -->

- 2026-12-17T02:53:58.701Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:58.701Z -->

- 2026-12-24T01:28:00.962Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T01:28:00.962Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
