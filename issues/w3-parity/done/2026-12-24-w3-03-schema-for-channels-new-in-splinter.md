---
id: w3-03-schema-for-channels-new-in-splinter
title: W3-03 Schema for channels new in Splinter
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w3-parity, c2, ipc]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W0-03](../w0-runtime/done/2026-12-17-w0-03-schema-registry-and-shell-channels.md) Schema registry and shell channels; [W0-06](../w0-runtime/w0-06-generated-typescript-channel-types.md) Generated TypeScript channel types

Port from:

- `../zig-shell/docs/service-interface-map.md` → Audio, NetworkUsage, `HyprExtras`, `HyprDevices`, `Gpu`

## Objective

Add the payload types and registrations.

Files:

- `crates/splinter-ipc/src/schema/{hyprland,audio,system}.rs`
- `packages/sdk/src/ipc-types.ts` (regenerated)

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: the shapes are not in the frozen reference and have to be designed
- Verify with: `cargo test -p splinter-ipc schema::`
- Escalate if: a payload cannot be written with the W0-03 conventions. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-03-schema-for-channels-new-in-splinter` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] `audio.streams`, `audio.stream.set_volume`, `audio.stream.set_mute`, `hyprland.keyboards`, `hyprland.options`, `system.gpu`, `system.temps`, `system.net_usage` are registered
- [x] Names and units follow the existing channels of the same service
- [x] The proposed shapes are written in the issue notes for review before W3-28 to W3-31 use them
- [x] Types are regenerated and the SDK typechecks
- [x] `cargo test -p splinter-ipc schema::` passes

## References

- `docs/services.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `80ce63f3e585` fix(w3-03): review changes to audio streams, keyboards, options, gpu, temps and net usage
<!-- docket:commit hash=80ce63f3e58537c3a32d4df14719eff0d75db1a0 -->

### Implementation Notes

#### 2026-12-24 18:17 UTC — decision — claude

<!-- docket:note id=note-2026-12-24T18:17:50.760Z kind=decision -->

Yago, 2026-12-24: an opus reviewer may approve the proposed shapes. Write them in these notes; Yago can object later.

#### 2026-12-24 19:18 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T19:18:56.661Z kind=comment -->

Proposed shapes, reviewed by an opus reviewer on 2026-12-24 (approved with 5 changes, all applied). Yago can object later. Exact types with docs: packages/sdk/src/ipc-types.ts.
- audio.streams { streams: [{ id, name, description?, kind: playback|capture, app_name?, app_icon?, binary?, media_name?, volume, muted, target_id? }] }. id is the PipeWire node id, valid while the stream lives. Volume as on audio.sinks. Audio/Internal nodes are left out.
- audio.stream.set_volume { id, volume }, audio.stream.set_mute { id, muted }: reply { ok }.
- hyprland.keyboards { keyboards: [{ name, main, layout, variant, options, active_layout_index, active_keymap, caps_lock, num_lock }] }. Lock state is re-read when the service learns a lock key was used; how is W3-29's decision.
- hyprland.options { options: { name: boolean | number | string } }: every option from one j/descriptions request, on connect and config reload. Vectors are "0 0".
- system.gpu { gpus: [{ id, device?, driver, vendor: amd|nvidia|intel|other, name?, primary, percent?, vram_total_bytes?, vram_used_bytes?, celsius? }] }. Empty list: no GPU. primary: boot_vga, else the first driver with a usage figure, else the first id.
- system.temps { sensors: [{ chip, label?, device?, index, celsius, critical_celsius? }] }.
- system.net_usage { rx_bytes_per_sec, tx_bytes_per_sec, rx_total_bytes, tx_total_bytes, interfaces: [the same per name] }. No interval field: a measured window jitters and defeats publish-on-change.
Beyond the file list: schema/mod.rs (test inspector), interest.rs (tests list the system.* channels), docs/services.md. Outside this issue: Caelestia shows the CPU model name, which system.cpu doesn't have.

### History

- 2026-12-17T02:54:03.658Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:03.658Z -->

- 2026-12-17T02:54:03.714Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:03.714Z -->

- 2026-12-24T18:38:39.857Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T18:38:39.857Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
