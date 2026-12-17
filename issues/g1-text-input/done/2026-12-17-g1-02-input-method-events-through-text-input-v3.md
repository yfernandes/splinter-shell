---
id: g1-02-input-method-events-through-text-input-v3
title: G1-02 Input method events through text-input-v3
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [g1-text-input, c3, live-session, ui]
created_at: 2026-12-17
closed_at: 2026-12-17
---

## Context

After: [G1-01](../g1-text-input/done/2026-12-17-g1-01-port-01-launcher-text-input.md) PORT-01 Launcher text input

G1-01 answered what this was waiting for (read from the pinned sources, not yet run):

- **Blitz handles** `UiEventData::Ime` with `Preedit` (and its cursor), `Commit` and `Disabled`. It applies them to the focused input, and `input` events follow a commit.
- **Blitz ignores** `DeleteSurrounding`: `apply_ime_event` in `blitz-dom/src/node/text.rs` has a `TODO`. Do it in the host through `BaseDocument::with_text_input`, or record it as a gap with a size.
- **On and off:** Blitz calls `ShellProvider::set_ime_enabled` on focus and blur. `ShellBridge` in `src/input.rs` doesn't implement it yet.
- **Cursor rectangle:** `set_ime_cursor_area` is called only on focus, with the whole field. Compute it in the host instead, from parley's public `PlainEditor::ime_cursor_area()`, the input's content box and `scroll_offset`.
- **SCTK 0.21.1 has no text-input-v3 client.** Bind the raw protocol from `smithay_client_toolkit::reexports::protocols::wp::text_input::zv3`.
- **Test bed:** `cargo run --release -- --launcher` in blitz-spike, and the `Launcher` helper in the `src/js.rs` tests. Ask Yago before running the binary.
- The gap table to extend is in `../blitz-spike/docs/results.md` → Text input (G1-01). Drafts go in `docs/upstream-drafts.md` there.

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

- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `g1-02-input-method-events-through-text-input-v3` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] `zwp_text_input_v3` is enabled only while a text field has focus
- [x] Preedit shows inline and commit replaces it
- [x] The cursor rectangle is sent so the candidate window sits next to the field
- [x] Gaps and sizes added to the G1-01 list
- [x] `cargo test` passes
- [x] Yago has run it on a live session

## References

- `../blitz-spike/tasks/issues/port/done/2026-12-17-port-01-launcher-text-input-and-ime.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `1dc714825855` G1-02: support input methods through text-input-v3
<!-- docket:commit hash=1dc714825855fc262af65c66ff59dc32be37f15a -->

### Implementation Notes

#### 2026-12-17 16:50 UTC — implementation — claude

<!-- docket:note id=note-2026-12-17T16:50:27.008Z kind=implementation -->

Built in blitz-spike, uncommitted: src/ime.rs (protocol state, pure), JsPage::apply_ime / text_field in src/js.rs, and the zwp_text_input_v3 glue in src/main.rs. cargo test passes (60) and clippy is clean. Gaps and sizes are in blitz-spike/docs/results.md -> Input methods (G1-02), with upstream drafts. No Blitz patch needed.
Not done: the run on a live session. The Wayland glue has never talked to a compositor, and fcitx5 is not installed on Dragonair.

#### 2026-12-17 19:46 UTC — verification — claude

<!-- docket:note id=note-2026-12-17T19:46:24.920Z kind=verification -->

Yago ran --launcher with fcitx5 5.1.25 and Mozc on a live Hyprland 0.57.2 session on 2026-12-17. The WAYLAND_DEBUG logs confirm inline preedit, conversion to 日本語, a single commit, working input after focus leaves and returns, focus kept with the pointer resting at y=54, and a click mid-composition keeping the text once. The first attempt found two bugs, fixed in the same commit (1dc7148): the shrinking input region lost focus, and Hyprland did not reactivate the input method after a re-enter. Not run live: compose sequences and delete-surrounding-text (unit tests only). Those and the gap decision belong to G1-03.

### History

- 2026-12-17T02:53:52.977Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:52.977Z -->

- 2026-12-17T02:53:53.054Z — task triaged needs-triage -> needs-info
<!-- docket:event id=triage-2026-12-17T02:53:53.054Z -->

- 2026-12-17T16:25:22.074Z — task triaged needs-info -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T16:25:22.074Z -->

- 2026-12-17T16:42:05.534Z — claude claimed task
<!-- docket:event id=claim-2026-12-17T16:42:05.534Z -->

- 2026-12-17 — task closed by claude
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
