---
id: w0-20-surfaces-from-config-on-every-output
title: W0-20 Surfaces from config on every output
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c3, live-session, ui, config]
created_at: 2026-12-17
closed_at: 2026-12-23
---

## Context

After: [W0-12](../w0-runtime/w0-12-split-the-spike-main-into-surface-modules.md) Split the spike main into surface modules; [W0-14](../w0-runtime/w0-14-config-structs-and-validation.md) Config structs and validation

Port from:

- `../zig-shell/src/core/output/manager.zig`
- `../blitz-spike/src/main.rs` (`OutputHandler`)

## Objective

Create the configured layer surfaces on each matching output and follow hotplug.

Files:

- `crates/splinter-ui/src/surfaces.rs`
- `crates/splinter-ui/src/app.rs`

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: output hotplug, surface lifetime and per-surface JS contexts interact
- Verify with: `cargo test -p splinter-ui surfaces::`, then a live-session run by Yago
- Escalate if: an output disappearing mid-frame crashes or leaks a context. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-20-surfaces-from-config-on-every-output` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Layer, anchor, size, exclusive zone, keyboard, input, `visible`, `monitors` and `singleton` follow `docs/config.md`
- [x] Surfaces with `enabled = false` are never created; the rest are created by `order`, then name (pure, tested)
- [x] The layer namespace uses `app_id`
- [x] Which surface goes on which output is a pure, tested function
- [x] Unplugging an output drops its surfaces; plugging it back recreates them
- [x] `start` receives the surface name and the output connector
- [x] `cargo test -p splinter-ui surfaces::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live Hyprland session with a headless output for hotplug, with Yago's go-ahead, 2026-12-23)

## References

- `docs/config.md` → shell.toml
- `docs/architecture.md` → Surfaces


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `03584ed6f802` feat(w0-20): surfaces from config on every output
<!-- docket:commit hash=03584ed6f802d22f41796c9f92cb278cf0c5484b -->

### Implementation Notes

#### 2026-12-21 19:19 UTC — comment — human

<!-- docket:note id=note-2026-12-21T19:19:21.076Z kind=comment -->

From W0-12: App::new_output is an empty hook, so this task owns creating surfaces on discovered and hotplugged outputs. Pass the WlOutput to add_surface so start gets the connector name. A surface added before its output's metadata arrives keeps output = null. Two GPU-only gaps: anyrender_vello skips a present silently on timeout or occlusion, which can stall redraws because the frame callback is never committed, and a GPU init failure panics.

#### 2026-12-21 19:26 UTC — comment — human

<!-- docket:note id=note-2026-12-21T19:26:04.171Z kind=comment -->

Input device gaps left by W0-12, rare hotplug cases found in review: (1) a keyboard unplugged while a key is held can leave SCTK 0.21.1's repeat timer running, waking the loop and possibly repeating into the next focused surface; SCTK has no public cancel, so this needs our own repeat timer. (2) When the first seat goes away, a second seat's existing devices are not picked up. (3) Removed seats are not released (wl_seat v5+). (4) Many unreleased 8K buffers could overflow the shm pool size.

### History

- 2026-12-17T02:53:55.797Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:55.797Z -->

- 2026-12-17T02:53:55.864Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:55.864Z -->

- 2026-12-23T19:25:25.235Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T19:25:25.235Z -->

- 2026-12-23 — task closed by claude
<!-- docket:event id=close-2026-12-23 -->

<!-- docket:task-log:end -->
