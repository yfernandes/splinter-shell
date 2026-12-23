---
id: w0-23-output-scale-support
title: W0-23 Output scale support
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c3, live-session, ui]
created_at: 2026-12-17
closed_at: null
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

- [ ] Surfaces are sharp at scale 1, 1.5 and 2
- [ ] Pointer hits and input regions stay correct at each scale
- [ ] A scale change at runtime repaints without restarting
- [ ] `cargo test -p splinter-ui scale::` passes
- [ ] Yago has run it on a live session

## References

- `docs/roadmap.md` → Risks 3


## Notes

- Decision (Yago, 2026-12-23): fractional scaling uses `wp_fractional_scale_v1` with `wp_viewporter`, falling back to integer buffer scale when the compositor lacks them. `shell.monitors` should then report the true fractional scale (see the W0-21 note).

## Task Log

<!-- docket:task-log:start -->

### Commits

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

<!-- docket:task-log:end -->
