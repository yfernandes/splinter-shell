---
id: w0-11-move-the-js-host-and-renderers-into-splinter-ui
title: W0-11 Move the JS host and renderers into splinter-ui
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, c3, ui]
created_at: 2026-12-17
closed_at: 2026-12-21
---

## Context

After: [W0-01](../w0-runtime/done/2026-12-17-w0-01-workspace-dependencies-and-crate-scaffolding.md) Workspace dependencies and crate scaffolding

Port from:

- `../blitz-spike/src/js.rs`
- `../blitz-spike/src/input.rs`
- `../blitz-spike/src/frames.rs`
- `../blitz-spike/src/shm.rs`
- `../blitz-spike/src/page.rs` (`new_document`)

## Objective

Move the spike modules that do not depend on SCTK state, with their tests.

Files:

- `crates/splinter-ui/src/js/` (split `js.rs`: bundle, host functions, events, page)
- `crates/splinter-ui/src/input.rs`, `frames.rs`, `shm.rs`
- `crates/splinter-ui/tests/fixture/` (a small built bundle for the tests)

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: 1,500 lines of QuickJS and Blitz glue whose tests assume the spike bundle
- Verify with: `cargo test -p splinter-ui`
- Escalate if: a moved test only passes with svelte-shell sources present. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Move first, then split; keep behaviour the same.
- Exact pins stay.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-11-move-the-js-host-and-renderers-into-splinter-ui` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The non-profiling tests from `js.rs`, `input.rs` and `shm.rs` pass, or a dropped one is named with a reason
- [x] Evaluates an ES module and calls `start({ root, surface, output })`
- [x] The `View` enum, demo flags and `page.rs` demos are gone
- [x] CSS and fonts come from the caller, not from a fixed bundle directory
- [x] `cargo test -p splinter-ui` passes

## References

- `docs/migration.md` → Where things come from
- `docs/sdk.md` → Shell entry contract


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `75d072e21a23` feat(w0-11): move the JS host from blitz-spike into splinter-ui
<!-- docket:commit hash=75d072e21a23307f2dcf39c8564f4bb2210e611b -->

### Implementation Notes

#### 2026-12-21 18:39 UTC — comment — claude

<!-- docket:note id=note-2026-12-21T18:39:09.259Z kind=comment -->

Scope addition: js.rs now uses crate::ime (Edit, Field) from G1-02, so ../blitz-spike/src/ime.rs moves to crates/splinter-ui/src/ime.rs with its tests. page.rs contributes new_document plus the attr_qual and qual helpers. Prerequisite manifest changes in crates/splinter-ui/Cargo.toml and lib.rs mod lines are in scope.

#### 2026-12-21 19:07 UTC — comment — claude

<!-- docket:note id=note-2026-12-21T19:07:18.265Z kind=comment -->

Dropped tests. js.rs: dump_launcher, profile_osd_slide, profile_rail_hover (ignored dump and profiles); the window title, compact-rail, Tailwind and "No results" assertions (svelte-shell content). page.rs, all with the demo page: style_text_added_through_mutator_becomes_author_stylesheet and style_rules_reach_computed_style (covered by caller_css_applies...), click_on_counter_changes_its_text and click_elsewhere_leaves_counter_alone (covered through JS), pointer_move_applies_hover_style (replaced by css_hover_repaints_on_enter_and_leave_only), keys_reach_the_focused_counter (click-to-focus on a tabindex element is now untested), editing_style_text_later_restyles (the host never edits its stylesheet). shm.rs had no tests. Reviewed by a separate Opus reviewer; 58 tests pass. Deliberate change: the host paints no page background.

### History

- 2026-12-17T02:53:54.518Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:54.518Z -->

- 2026-12-17T02:53:54.590Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:54.590Z -->

- 2026-12-21T18:39:09.206Z — claude claimed task
<!-- docket:event id=claim-2026-12-21T18:39:09.206Z -->

- 2026-12-21 — task closed by claude
<!-- docket:event id=close-2026-12-21 -->

<!-- docket:task-log:end -->
