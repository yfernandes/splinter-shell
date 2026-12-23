---
id: w0-21-monitors-channel
title: W0-21 Monitors channel
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c2, live-session, ui, ipc]
created_at: 2026-12-17
closed_at: 2026-12-23
---

## Context

After: [W0-03](../w0-runtime/done/2026-12-17-w0-03-schema-registry-and-shell-channels.md) Schema registry and shell channels; [W0-19](../w0-runtime/w0-19-binary-wiring-and-main-loop.md) Binary wiring and main loop; [W0-20](../w0-runtime/w0-20-surfaces-from-config-on-every-output.md) Surfaces from config on every output

Port from:

- `../zig-shell/src/core/output/manager.zig` (`buildMonitorPayload`)

## Objective

Publish the connected outputs.

Files:

- `crates/splinter-ui/src/outputs.rs`

Spec rows from `docs/services.md`:

| Module | Events | Commands | Wave |
| --- | --- | --- | --- |
| outputs | `shell.monitors` | | 0 |

Owns: `shell.monitors`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: SCTK output info arrives in several events
- Verify with: `cargo test -p splinter-ui outputs::`, then a live-session run by Yago
- Escalate if: connector names are missing on some compositor. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-21-monitors-channel` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Publishes at startup and on every output change
- [x] Payload matches the reference: id, connector, position, size, scale
- [x] Building the payload from output records is pure and tested
- [x] Seen live with two monitors, one unplugged and replugged (eDP-1 plus a headless output, added and removed twice)
- [x] `cargo test -p splinter-ui outputs::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live Hyprland session with Yago's go-ahead, 2026-12-23)

## References

- `docs/reference/zig-shell-ipc.md`


## Notes

- 2026-12-23: `scale` comes from the integer `wl_output.scale`, so a fractional Hyprland scale (1.25) shows as 1 or 2. A true value needs `wp_fractional_scale` or Hyprland IPC; follow-up if a shell needs it. Ids are `wl_output` global names and change when an output is re-created.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `ebcd1e9c554b` feat(w0-21): publish shell.monitors from the connected outputs
<!-- docket:commit hash=ebcd1e9c554bfe28ab44dc243bd51eea86d02954 -->

### Implementation Notes

### History

- 2026-12-17T02:53:55.938Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:55.938Z -->

- 2026-12-17T02:53:56.007Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:56.007Z -->

- 2026-12-23T19:35:57.033Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T19:35:57.033Z -->

- 2026-12-23 — task closed by claude
<!-- docket:event id=close-2026-12-23 -->

<!-- docket:task-log:end -->
