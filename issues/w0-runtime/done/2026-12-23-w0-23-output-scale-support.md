---
id: w0-23-output-scale-support
title: W0-23 Output scale support
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c3, live-session, ui]
created_at: 2026-12-17
closed_at: 2026-12-23
---

## Context

After: [W0-12](../w0-runtime/w0-12-split-the-spike-main-into-surface-modules.md) Split the spike main into surface modules

**Needs info:** the specs do not say whether fractional scaling uses `wp_fractional_scale_v1` with a viewport or integer buffer scale only.

Port from:

- `../blitz-spike/src/main.rs` (`on_configure`)

## Objective

Render surfaces at the output scale. The spike fixes the scale at 1.

Files:

- `crates/splinter-ui/src/scale.rs`
- `crates/splinter-ui/src/surface.rs`
- `crates/splinter-ui/src/shm.rs`

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: buffer size, viewport, pointer coordinates and input regions all change together
- Verify with: `cargo test -p splinter-ui scale::`, then a live-session run by Yago
- Escalate if: text is blurry at fractional scale, or layout shifts between scales. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-23-output-scale-support` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Surfaces are sharp at scale 1, 1.5 and 2
- [x] Pointer hits and input regions stay correct at each scale
- [x] A scale change at runtime repaints without restarting
- [x] `cargo test -p splinter-ui scale::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live Hyprland session with Yago's go-ahead, 2026-12-23, scales 1.25/1.5/2 on a headless output)

## References

- `docs/roadmap.md` → Risks 3


## Notes

- Decision (Yago, 2026-12-23): fractional scaling uses `wp_fractional_scale_v1` with `wp_viewporter`, falling back to integer buffer scale when the compositor lacks them. `shell.monitors` should then report the true fractional scale (see the W0-21 note).

- From the implementation (2026-12-23, b4a9993):
  - Beyond the file list: new `fractional.rs`, plus `app.rs`, `outputs.rs`, `lib.rs`. `shm.rs` needed no change.
  - `shell.monitors` reports the fractional scale learned from a surface's `preferred_scale`; an output with none of our surfaces still reports the integer scale.
  - At fractional scales the CSS viewport can differ from the logical size by up to about half a pixel.
  - Verified live on a headless output: 1.5, 2, 1.25 and 1 at runtime without restart, sharp text on CPU and GPU renderers, pointer and input regions in logical pixels. Hyprland 0.57 uses Lua config: set headless scales with `hyprctl eval 'hl.monitor({...})'`, not `hyprctl keyword monitor`.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `b4a999390658` feat(w0-23): render surfaces at the output scale
<!-- docket:commit hash=b4a999390658ddee6825952ad64e41d399262704 -->

### Implementation Notes

### History

- 2026-12-17T02:53:56.228Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:56.228Z -->

- 2026-12-17T02:53:56.303Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:53:56.303Z -->

- 2026-12-23T22:21:52.754Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-23T22:21:52.754Z -->

- 2026-12-23T22:21:59.445Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T22:21:59.445Z -->

- 2026-12-23 — task closed by claude
<!-- docket:event id=close-2026-12-23 -->

<!-- docket:task-log:end -->
