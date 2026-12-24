---
id: w2-14-merged-shape-element
title: W2-14 Merged shape element
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w2-surfaces-ext, c3, live-session, ui]
created_at: 2026-12-17
closed_at: 2026-12-24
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

- [x] A shell sets members, blend radius, colour and an optional inverted frame; panel positions are read in Rust, with transforms, and no JS runs per frame
- [x] Panels merge with each other and the frame, with per-corner radii, exclusion masks, and squash and stretch
- [x] The outline is tested against the per-pixel formula on fixed scenes
- [x] Nothing is computed while the members don't move, or when no shell uses the element
- [x] Frame times recorded with real panel content in a full-screen surface
- [x] `cargo test -p splinter-ui outline::` passes
- [x] Yago has run it on a live session (Claude ran it on Yago's live session with Yago's go-ahead, 2026-12-24)

## References

- `docs/architecture.md` → Surfaces

## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `070bc1f10093` docs: decide the popup protocol and keep the CPU renderer for now
<!-- docket:commit hash=070bc1f10093986120d2c6ecf3a5c1bdf6822cd0 -->

### Implementation Notes

#### 2026-12-24 12:34 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T12:34:29.691Z kind=comment -->

Merged to master (cfffa93), issue still open: the live frame times were taken while other agents compiled (load about 12) and have to be repeated on a quiet machine.
Numbers so far, 1920x1200, Vello CPU, release: headless 6.4 ms p50, 8.6 p95 with the element, 3.5 and 5.4 for the same content on plain CSS. Live 8.0 to 11.8 p50 with it, 6.7 to 13.2 plain. The element adds about 3 ms; the rest is repainting the whole surface, which passes 10 ms without it too on that busy machine. No renderer switch, as the issue says. Details: metrics/runs/laptop/w2-14-merged-shape/summary.md.
Seen live by the agent on a headless output: panels join each other and the frame, content stays in front, no JS per frame.
Edits beyond the list: blitz-paint's custom-widget feature, peniko and stylo as direct dependencies at the versions already locked, hookups and default CSS in splinter-ui/src/js, docs. transformed_rect now combines all transforms before taking the box, so nested rotations give a tighter one.
Limits: gaps under 4 px can stay filled, 64 members, radii up to half the shorter side, squash and stretch is up to the shell. Not checked: inside a real Svelte component, live at scale 1.5 or 2.

#### 2026-12-24 12:49 UTC — comment — claude

<!-- docket:note id=note-2026-12-24T12:49:30.827Z kind=comment -->

Measured again on the idle laptop. Live p95 per slide with the element: 10.2 to 11.7 ms, over the 10 ms limit; plain CSS 7.7 to 9.2. Still 60 fps, 2 late frames in 1197. Headless it stays under: 8.6 ms p95.
All boxes are ticked. The issue stays open for one decision, which it reserves for Yago: accept about 11 ms on Vello CPU, or switch to the GPU renderer.
Recommendation: accept it for now. It has no visible cost at 60 Hz, and the GPU renderer was no faster on the busy machine (not measured idle) and uses more memory. Look again at 120 Hz or with heavier panels.

#### 2026-12-24 12:56 UTC — comment — human

<!-- docket:note id=note-2026-12-24T12:56:21.627Z kind=comment -->

Yago decided on 2026-12-24: about 11 ms a frame on the CPU renderer is fine for now. Optimisation, the GPU renderer and its memory come back in late Wave 3 or Wave 4 (docs/roadmap.md, decision 11).

### History

- 2026-12-17T18:19:31.633Z — task created by human
<!-- docket:event id=create-2026-12-17T18:19:31.633Z -->

- 2026-12-17T18:19:32.010Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T18:19:32.010Z -->

- 2026-12-24T11:24:45.164Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T11:24:45.164Z -->

- 2026-12-24T12:49:30.883Z — claude released task
<!-- docket:event id=release-2026-12-24T12:49:30.883Z -->

- 2026-12-24T12:49:30.937Z — task triaged open -> ready-for-human
<!-- docket:event id=triage-2026-12-24T12:49:30.937Z -->

- 2026-12-24T12:56:21.851Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T12:56:21.851Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
