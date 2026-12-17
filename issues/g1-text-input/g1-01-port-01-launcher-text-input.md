---
id: g1-01-port-01-launcher-text-input
title: G1-01 PORT-01 Launcher text input
status: in-progress
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [g1-text-input, c3, live-session, ui]
created_at: 2026-12-17
closed_at: null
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

- [ ] Text input accepts typing, backspace, cursor movement and selection
- [ ] Typing filters the fixture results
- [ ] Gaps listed with a rough size for each fix, and upstream issues drafted for review (not filed)
- [ ] Total size of the text input work added to `../blitz-spike/docs/results.md` → How much of Blitz we fix ourselves
- [ ] `cargo test` passes
- [ ] Yago has run it on a live session

## References

- `../blitz-spike/tasks/issues/port/port-01-launcher-text-input-and-ime.md`
- `../blitz-spike/docs/results.md` → Open risks
- `../blitz-spike/docs/spec.md` → Risks


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:53:52.836Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:52.836Z -->

- 2026-12-17T02:53:52.905Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:52.905Z -->

- 2026-12-17T15:58:06.974Z — claude claimed task
<!-- docket:event id=claim-2026-12-17T15:58:06.974Z -->

<!-- docket:task-log:end -->
