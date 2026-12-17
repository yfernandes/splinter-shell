---
id: g1-01-port-01-launcher-text-input
title: G1-01 PORT-01 Launcher text input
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

Gate G1, first in the roadmap. Lock screen, greeter and launcher depend on it. Copied from blitz-spike PORT-01, which is split here: typing (this issue), IME wiring (G1-02), live fcitx5 run and the fix decision (G1-03). Together the three carry all of its acceptance criteria.

Port from:

- `../svelte-shell/src/lib/modules/launcher/`
- `../blitz-spike/src/input.rs` (`key_event`, `key_from_keysym`)

## Objective

Port enough of `../svelte-shell/src/lib/modules/launcher` to type a query and filter fixture results, and list every text-input gap found on the way.

Files:

- `../blitz-spike/js/src/FixtureLauncher.svelte` and a `launcher` view in `../blitz-spike/js/src/main.ts`
- `../blitz-spike/src/main.rs`, `src/js.rs`, `src/input.rs` (launcher surface, `input` events)
- If W0-11 and W0-12 have already landed, do it in `crates/splinter-ui/src/` and `examples/launcher-input/` instead

## Model routing

- Complexity: c3
- Suggested agent: Opus or Yago
- Why this rank: Blitz's text editing internals are its weakest area and untested here
- Verify with: `cargo test`, then a live-session run by Yago
- Escalate if: a single Blitz fix looks like more than a day: stop, record the size, hand it to Yago. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: Yago

## Constraints

- Use explicit `oninput` handlers (no `bind:value`).
- Enable layer-shell keyboard interactivity for this surface only.
- Use Vello CPU, the default backend.
- If the Blitz fixes look too big, stop and compare with the fallback, GPUI.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `g1-01-port-01-launcher-text-input` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Text input accepts typing, backspace, cursor movement and selection
- [x] Typing filters the fixture results
- [x] Gaps listed with a rough size for each fix, and upstream issues drafted for review (not filed)
- [x] Total size of the text input work added to `../blitz-spike/docs/results.md` → How much of Blitz we fix ourselves
- [x] `cargo test` passes
- [x] Yago has run it on a live session

## References

- `../blitz-spike/tasks/issues/port/done/2026-12-17-port-01-launcher-text-input-and-ime.md`
- `../blitz-spike/docs/results.md` → Open risks
- `../blitz-spike/docs/spec.md` → Risks


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `f8fe5b92dcb8` G1-01: type in the launcher and list the text input gaps
<!-- docket:commit hash=f8fe5b92dcb8d744e560645c1e73bd98ed300865 -->

### Implementation Notes

#### 2026-12-17 16:02 UTC — implementation — claude

<!-- docket:note id=note-2026-12-17T16:02:59.075Z kind=implementation -->

Code is in blitz-spike, uncommitted and waiting for review. Run `--launcher` for the live check; that is the only open criterion. Headless tests cover typing, caret, selection, filtering, compose and prevented keys (44 pass). Blitz's input is a full parley editor, so most fixes were in our host. Remaining Blitz gaps total about 3 days, or 4-5 with undo, the only one over a day. Gap table: blitz-spike/docs/results.md, Text input. Drafts: blitz-spike/docs/upstream-drafts.md. For G1-02: Blitz has preedit and commit events, but reports the whole field as the cursor area, and only on focus.

#### 2026-12-17 16:22 UTC — verification — claude

<!-- docket:note id=note-2026-12-17T16:22:43.874Z kind=verification -->

Yago ran --launcher on a live Hyprland session on 2026-12-17 and reported everything felt great.

### History

- 2026-12-17T02:53:52.836Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:52.836Z -->

- 2026-12-17T02:53:52.905Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:52.905Z -->

- 2026-12-17T15:58:06.974Z — claude claimed task
<!-- docket:event id=claim-2026-12-17T15:58:06.974Z -->

- 2026-12-17 — task closed by claude
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
