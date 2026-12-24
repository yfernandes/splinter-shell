---
id: w2-14-merged-shape-element
title: W2-14 Merged shape element
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext, c3, live-session, ui]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W0-12](../w0-runtime/w0-12-split-the-spike-main-into-surface-modules.md) Split the spike main into surface modules; [W0-33](../w0-runtime/w0-33-large-and-scaled-surface-check.md) Large and scaled surface check

Decided in D-12: Caelestia's metaball must be possible in Splinter. The prototype in `docs/reference/merged-shape-prototype/` shows the approach works outside Blitz.

Port from:

- `docs/reference/merged-shape-prototype/src/main.rs`
- `../svelte-shell/src/lib/blob/` (`shader.ts` has the formula, `README.md` the behaviour)

## Objective

Add an element that fills the merged outline of a set of panels, following them as they move.

Files:

- `crates/splinter-ui/src/merged_shape.rs` (element, member tracking)
- `crates/splinter-ui/src/outline.rs` (pure outline maths)

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: it joins Blitz's custom widget hook, transformed panel geometry and per-frame maths
- Verify with: `cargo test -p splinter-ui outline::`, then a live-session run by Yago
- Escalate if: the custom widget hook cannot draw a path behind its siblings on Vello CPU, or a frame takes over 10 ms at 1920×1200. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Stay within the files above. A needed change elsewhere is a note on this issue first.
- Generic: no Caelestia names, sizes or colours.
- Members must be in the same surface.
- If Vello CPU is too slow, record the numbers and stop. The fallback is the GPU renderer, opted into by the shell or user, and is Yago's call.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w2-14-merged-shape-element` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] A shell sets members, blend radius, colour and an optional inverted frame; panel positions are read in Rust, with transforms, and no JS runs per frame
- [ ] Panels merge with each other and the frame, with per-corner radii, exclusion masks, and squash and stretch
- [ ] The outline is tested against the per-pixel formula on fixed scenes
- [ ] Nothing is computed while the members don't move, or when no shell uses the element
- [ ] Frame times recorded with real panel content in a full-screen surface
- [ ] `cargo test -p splinter-ui outline::` passes
- [ ] Yago has run it on a live session

## References

- `docs/architecture.md` → Surfaces

## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T18:19:31.633Z — task created by human
<!-- docket:event id=create-2026-12-17T18:19:31.633Z -->

- 2026-12-17T18:19:32.010Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T18:19:32.010Z -->

- 2026-12-24T11:24:45.164Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T11:24:45.164Z -->

<!-- docket:task-log:end -->
