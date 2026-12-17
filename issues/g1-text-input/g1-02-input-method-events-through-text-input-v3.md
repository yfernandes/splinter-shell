---
id: g1-02-input-method-events-through-text-input-v3
title: G1-02 Input method events through text-input-v3
status: needs-info
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [g1-text-input, c3, live-session, ui]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [G1-01](../g1-text-input/g1-01-port-01-launcher-text-input.md) PORT-01 Launcher text input

**Needs info:** G1-01 has to show what Blitz supports and how large this is.

The spike only handles `wl_keyboard`. PORT-01 asks for IME with compose and CJK input.

Port from:

- `../blitz-spike/src/input.rs`
- `../blitz-spike/src/main.rs` (`KeyboardHandler`)

## Objective

Deliver compositor IME events (preedit, commit, delete surrounding text) to the focused Blitz text field, and report the cursor rectangle back.

Files:

- `../blitz-spike/src/ime.rs` (or `crates/splinter-ui/src/ime.rs` if W0-11 has landed)
- `../blitz-spike/src/main.rs` (bind the manager, focus enter and leave)

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: the Wayland text-input protocol has to be joined to Blitz text editing, and neither side is proven
- Verify with: `cargo test`, then a live-session run by Yago
- Escalate if: Blitz has no preedit support, or the patch is over a day: record the size and stop. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Look up the IME event types for the pinned Blitz and SCTK versions first; they were not checked while writing this issue.

## Acceptance Criteria

- [ ] `zwp_text_input_v3` is enabled only while a text field has focus
- [ ] Preedit shows inline and commit replaces it
- [ ] The cursor rectangle is sent so the candidate window sits next to the field
- [ ] Gaps and sizes added to the G1-01 list
- [ ] `cargo test` passes
- [ ] Yago has run it on a live session

## References

- `../blitz-spike/tasks/issues/port/port-01-launcher-text-input-and-ime.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:53:52.977Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:52.977Z -->

- 2026-12-17T02:53:53.054Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:53:53.054Z -->

<!-- docket:task-log:end -->
