---
id: w3-29-hyprland-keyboards-and-options
title: W3-29 Hyprland keyboards and options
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

After: [W1-04](../w1-services/w1-04-hyprland-service.md) Hyprland service; [W3-03](../w3-parity/w3-03-schema-for-channels-new-in-splinter.md) Schema for channels new in Splinter

Sources:

- New, no zig source
- `../zig-shell/docs/service-interface-map.md` → `HyprExtras`, `HyprDevices`

## Objective

Publish keyboard layout and lock state, and selected Hyprland options.

Files:

- `crates/splinter-services/src/hyprland/extras.rs`
- `crates/splinter-services/src/lib.rs` (one `mod` line and registration)

Owns: `hyprland.keyboards`, `hyprland.options`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: lock state has no Hyprland event
- Verify with: `cargo build && cargo test -p splinter-services hyprland::`, then a live-session run by Yago
- Escalate if: lock state would need polling: stop and ask. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Snapshots only: publish whole state, and only when it changed.
- No backend: keep the process alive. Publish `available: false` where the payload has that field; otherwise publish the empty snapshot and log once. Do not add fields to the frozen v1 payloads.
- No wakeups at idle: react to signals, do not poll.
- Do not unit-test the D-Bus, Wayland or PipeWire calls themselves. Put the logic the acceptance criteria test in plain functions.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-29-hyprland-keyboards-and-options` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] Layout changes come from events
- [ ] Caps and num lock are correct after a change
- [ ] Parsing of `j/devices` is tested on recorded JSON
- [ ] Options refresh after a Hyprland config reload
- [ ] `cargo build && cargo test -p splinter-services hyprland::` passes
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

- 2026-12-17T02:54:06.367Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:06.367Z -->

- 2026-12-17T02:54:06.415Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:54:06.415Z -->

<!-- docket:task-log:end -->
