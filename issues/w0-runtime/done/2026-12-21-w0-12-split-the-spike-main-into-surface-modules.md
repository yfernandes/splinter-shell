---
id: w0-12-split-the-spike-main-into-surface-modules
title: W0-12 Split the spike main into surface modules
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c3, live-session, ui]
created_at: 2026-12-17
closed_at: 2026-12-21
---

## Context

After: [W0-11](../w0-runtime/w0-11-move-the-js-host-and-renderers-into-splinter-ui.md) Move the JS host and renderers into splinter-ui

Port from:

- `../blitz-spike/src/main.rs`

## Objective

Turn the spike `main.rs` into library modules: SCTK handlers, surface, backend, loop timeout.

Files:

- `crates/splinter-ui/src/app.rs` (SCTK state and handlers)
- `crates/splinter-ui/src/surface.rs`
- `crates/splinter-ui/src/backend.rs`
- `crates/splinter-ui/src/lib.rs`

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: renderer, Wayland surface and document lifetimes are tied together with unsafe handles
- Verify with: `cargo build`, then a live-session run by Yago
- Escalate if: frame pacing or drop order has to change to make the split work. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- No config, bus or CLI code in this crate.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-12-split-the-spike-main-into-surface-modules` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] `splinter-ui` exposes an app that runs on a caller-owned calloop loop
- [x] Surface geometry comes from a plain struct, not from `View`
- [x] Vello CPU by default; `cpu`/`gpu` is a parameter
- [x] The renderer is still dropped before its Wayland surface
- [x] One bar still renders on a live session and idles without frames
- [x] `cargo build` passes
- [x] Yago has run it on a live session

## References

- `docs/architecture.md` → Surfaces


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `b3a667850159` feat(w0-12): run layer-shell surfaces on a caller-owned loop
<!-- docket:commit hash=b3a6678501596a46a70d1ca98007baca5b6123bc -->

### Implementation Notes

#### 2026-12-21 18:49 UTC — comment — human

<!-- docket:note id=note-2026-12-21T18:49:22.367Z kind=comment -->

From W0-11: the host paints no page background any more, so surfaces are transparent unless the shell draws one. The spike's .blitz-input-region selector and View match lived in main.rs and were not ported. Narrow the pub modules in splinter-ui once they are used. Call font_context once and clone it per surface.

#### 2026-12-21 19:09 UTC — comment — claude

<!-- docket:note id=note-2026-12-21T19:09:34.786Z kind=comment -->

Scope addition: a crates/splinter-ui/examples/ program that draws the test fixture's bar, so the split can be run live before W0-19 wires the binary. Yago allowed live testing by agents on 2026-12-21 and is watching remotely. ime.rs is wired to its Wayland object here, as in the spike's main.rs.

#### 2026-12-21 19:54 UTC — comment — claude

<!-- docket:note id=note-2026-12-21T19:54:55.211Z kind=comment -->

Yago ran the fixture example live on 2026-12-21 (rail, osd, search) and all checks passed. Transparent page backgrounds are intended. CPU idle: 0 frames and 0 CPU ticks over 10 s. Two Codex reviews; leftovers are noted on W0-20.

### History

- 2026-12-17T02:53:54.657Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:54.657Z -->

- 2026-12-17T02:53:54.733Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:54.733Z -->

- 2026-12-21T19:09:34.638Z — claude claimed task
<!-- docket:event id=claim-2026-12-21T19:09:34.638Z -->

- 2026-12-21 — task closed by claude
<!-- docket:event id=close-2026-12-21 -->

<!-- docket:task-log:end -->
