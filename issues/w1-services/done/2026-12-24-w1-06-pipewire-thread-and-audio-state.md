---
id: w1-06-pipewire-thread-and-audio-state
title: W1-06 PipeWire thread and audio state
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

After: [W0-18](../w0-runtime/w0-18-services-thread-and-servicectx.md) Services thread and ServiceCtx; [W1-05](../w1-services/w1-05-audio-volume-and-node-state.md) Audio volume and node state

Port from:

- `../zig-shell/src/services/audio/pipewire.c`
- `../zig-shell/src/services/audio/pipewire.h`
- `../zig-shell/src/services/audio/service.zig`

## Objective

Run the PipeWire main loop on its own thread and publish sinks, sources and defaults.

Files:

- `crates/splinter-services/src/audio/mod.rs`
- `crates/splinter-services/src/audio/pipewire.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| audio | `audio.sinks`, `.sources`, `.default`, `.sink.default` | `audio.set_volume`, `.set_mute`, `.set_default` | P | pipewire | 1 |

Owns: `audio.sinks`, `audio.sources`, `audio.default`, `audio.sink.default`

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: a third event loop, with object lifetimes and SPA pods
- Verify with: `cargo build && cargo test -p splinter-services audio::`, then a live-session run by Yago
- Escalate if: a listener has to outlive its proxy in a way the crate does not allow. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w1-06-pipewire-thread-and-audio-state` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Nodes, volumes, mutes and defaults follow changes made in another mixer
- [x] Commands reach the thread over `pipewire::channel`
- [x] Survives a PipeWire restart
- [x] The thread stops cleanly on shutdown
- [x] `cargo build && cargo test -p splinter-services audio::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-23)

## References

- `docs/reference/zig-shell-ipc.md`
- `docs/services.md` → Module contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `b011fb4e57a4` feat(w1-06): follow PipeWire sinks, sources and defaults
<!-- docket:commit hash=b011fb4e57a4100d07a48a9583e385dc2ac40356 -->

### Implementation Notes

#### 2026-12-21 19:26 UTC — comment — human

<!-- docket:note id=note-2026-12-21T19:26:04.230Z kind=comment -->

From W0-18: pipewire::channel holds its mutex while the receiver callback runs, so keep that callback short; a slow one blocks whoever sends to it. A panic inside a callback called from C aborts the process and the runtime cannot catch it.

#### 2026-12-24 01:26 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T01:26:26.564Z kind=comment -->

Also edits crates/splinter/src/run.rs (registration). Listeners only queue events; binding, proxy drops, decoding and publishing happen between loop turns. Live on Yago's session: volume, mic mute and default changes from wpctl and pactl came through; a temporary null sink was added, made default and removed. The PipeWire restart was tested on an isolated instance (kill -9 twice), not on Yago's. 1 context switch in 10 s at idle. Commands travel over pipewire::channel (proven with a throwaway build) but none is declared until W1-07. Caveats: pipewire-rs unwraps UTF-8 on core error text and type names inside C callbacks, so a non-UTF-8 string from the server aborts the process. Not tested: systemd holding the socket while the daemon never answers.

### History

- 2026-12-17T02:53:24.566Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:24.566Z -->

- 2026-12-17T02:53:24.627Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:24.627Z -->

- 2026-12-24T00:57:50.966Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T00:57:50.966Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
