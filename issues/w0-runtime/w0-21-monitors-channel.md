---
id: w0-21-monitors-channel
title: W0-21 Monitors channel
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c2, live-session, ui, ipc]
created_at: 2026-12-17
closed_at: null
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

- [ ] Publishes at startup and on every output change
- [ ] Payload matches the reference: id, connector, position, size, scale
- [ ] Building the payload from output records is pure and tested
- [ ] Seen live with two monitors, one unplugged and replugged
- [ ] `cargo test -p splinter-ui outputs::` passes
- [ ] Yago has run it on a live session

## References

- `docs/reference/zig-shell-ipc.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:53:55.938Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:55.938Z -->

- 2026-12-17T02:53:56.007Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:56.007Z -->

- 2026-12-23T19:35:57.033Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T19:35:57.033Z -->

<!-- docket:task-log:end -->
