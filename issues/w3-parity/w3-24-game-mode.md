---
id: w3-24-game-mode
title: W3-24 Game mode
status: ready-for-agent
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w3-parity, c2, live-session, services]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W1-04](../w1-services/w1-04-hyprland-service.md) Hyprland service; [W3-02](../w3-parity/w3-02-schema-for-desktop-and-media-services.md) Schema for desktop and media services

Port from:

- `../zig-shell/src/services/game_mode/service.zig`

## Objective

Switch Hyprland effects off and on, and register with Feral GameMode when it runs.

Files:

- `crates/splinter-services/src/game_mode/mod.rs`
- `crates/splinter-services/src/game_mode/feral.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Spec rows from `docs/services.md`:

| Module | Events | Commands | Thread | Crate | Wave |
| --- | --- | --- | --- | --- | --- |
| gameMode | `gameMode.state` | `gameMode.enable`, `.disable`, `.toggle` | S | hand (Hyprland keywords + Feral GameMode proxy) | 3 |

Owns: `gameMode.state`, `gameMode.enable`, `gameMode.disable`, `gameMode.toggle`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: restoring saved options reliably
- Verify with: `cargo build && cargo test -p splinter-services game_mode::`, then a live-session run by Yago
- Escalate if: the `keyword` request fails on Hyprland 0.55 and later. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the glue. Anything worth testing goes in the pure file.
- Generate proxies with `zbus-xmlgen` from live introspection and commit them; do not write them by hand.

## Acceptance Criteria

- [ ] Previous option values are restored on disable
- [ ] Starting with the preset already active reports enabled
- [ ] Works without the Feral daemon
- [ ] Not on Hyprland: commands reply with an error
- [ ] `cargo build && cargo test -p splinter-services game_mode::` passes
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

- 2026-12-17T02:54:05.843Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:05.843Z -->

- 2026-12-17T02:54:05.894Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:05.894Z -->

<!-- docket:task-log:end -->
