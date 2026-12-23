---
id: w0-22-surface-control-commands
title: W0-22 Surface control commands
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

After: [W0-20](../w0-runtime/w0-20-surfaces-from-config-on-every-output.md) Surfaces from config on every output; [W0-03](../w0-runtime/done/2026-12-17-w0-03-schema-registry-and-shell-channels.md) Schema registry and shell channels

Port from:

- `../zig-shell/src/core/output/manager.zig` (`handleSetExclusiveZone`, `handleSetInputRegion`)
- `../blitz-spike/src/main.rs` (`update_input_region`)

## Objective

Let the UI change a surface at runtime: exclusive zone, input region, keyboard mode, visibility.

Files:

- `crates/splinter-ui/src/surface_commands.rs`

Spec rows from `docs/services.md`:

| Module | Events | Commands | Wave |
| --- | --- | --- | --- |
| surfaces | | `shell.surface.set_exclusive_zone`, `.set_input_region`, `.claim_edge`, `.set_keyboard_mode` (new), `.set_visible` (new) | 0–2 |

Owns: `shell.surface.set_exclusive_zone`, `shell.surface.set_input_region`, `shell.surface.set_keyboard_mode`, `shell.surface.set_visible`

## Model routing

- Complexity: c2
- Suggested agent: Sonnet, Codex or Gemini Pro
- Why this rank: hiding a layer surface and showing it again has to keep its document and JS state
- Verify with: `cargo test -p splinter-ui surface_commands::`, then a live-session run by Yago
- Escalate if: hiding needs the surface destroyed. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- `shell.surface.claim_edge` is W2-03.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-22-surface-control-commands` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Each command finds surfaces by name, and by monitor where the args have one
- [x] An unknown surface replies `ok: false`
- [x] Input rects are applied after CSS transforms and clipped to the surface
- [x] A hidden surface requests no frames and takes no input
- [x] `cargo test -p splinter-ui surface_commands::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live Hyprland session with Yago's go-ahead, 2026-12-23; pointer and keyboard on a hidden surface not exercised by hand)

## References

- `docs/architecture.md` → Surfaces


## Notes

- From W0-20 (2026-12-23): a `visible = false` surface gets no instance or JS context at all until shown. `shell.surface.set_visible` has to create the instance on demand through `App` placement, not just map an existing surface.

- From the implementation (2026-12-23, e72aef0):
  - set_exclusive_zone, set_input_region and set_keyboard_mode change live instances only. A surface created later (hotplug, shown on demand) starts from its config; only set_visible without a monitor updates the config.
  - set_visible(true) does not recreate an instance the shell or compositor dismissed.
  - Show relies on the compositor firing a frame callback requested before unmap (Hyprland does).
  - Unmap and remap were tested on the CPU renderer only.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `e72aef0060ea` feat(w0-22): shell.surface set_exclusive_zone, set_input_region, set_keyboard_mode, set_visible
<!-- docket:commit hash=e72aef0060ea26c32c823d61383d75bd86d36056 -->

### Implementation Notes

### History

- 2026-12-17T02:53:56.079Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:56.079Z -->

- 2026-12-17T02:53:56.153Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:56.153Z -->

- 2026-12-23T19:49:08.653Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T19:49:08.653Z -->

- 2026-12-23 — task closed by claude
<!-- docket:event id=close-2026-12-23 -->

<!-- docket:task-log:end -->
