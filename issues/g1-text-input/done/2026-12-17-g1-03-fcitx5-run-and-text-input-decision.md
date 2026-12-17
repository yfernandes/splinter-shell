---
id: g1-03-fcitx5-run-and-text-input-decision
title: G1-03 Fcitx5 run and text input decision
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [g1-text-input, human, live-session, ui]
created_at: 2026-12-17
closed_at: 2026-12-17
---

## Context

After: [G1-01](../g1-text-input/done/2026-12-17-g1-01-port-01-launcher-text-input.md) PORT-01 Launcher text input; [G1-02](../g1-text-input/done/2026-12-17-g1-02-input-method-events-through-text-input-v3.md) Input method events through text-input-v3

## Objective

Test IME on a live session and choose what happens to each gap over a day: patch Blitz, wait for upstream, or GPUI.

Files:

- `../blitz-spike/docs/results.md` (results and the decision)

## Model routing

- Complexity: human
- Suggested agent: Yago
- Why this rank: needs fcitx5, a live compositor and a go/no-go decision
- Verify with: manual: fcitx5 with a compose sequence and one CJK input method
- Escalate if: not applicable
- Reviewer: Yago

## Constraints

- Run on a live session by Yago; an agent may prepare the commands.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `g1-03-fcitx5-run-and-text-input-decision` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] IME (for example fcitx5 with a compose or CJK input) tested and the result recorded
- [x] Total size of the text input and IME work added to `docs/results.md` → How much of Blitz we fix ourselves
- [x] If any fix is over about a day, Yago has chosen between patching, waiting for upstream and GPUI

## References

- `../blitz-spike/tasks/issues/port/done/2026-12-17-port-01-launcher-text-input-and-ime.md`
- `docs/roadmap.md` → Gate G1


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `7f437afc1938` G1-03: record the IME run and the text input decision
<!-- docket:commit hash=7f437afc19381ca1acc39b1c62660a03a6797d00 -->

### Implementation Notes

#### 2026-12-17 19:51 UTC — verification — claude

<!-- docket:note id=note-2026-12-17T19:51:09.482Z kind=verification -->

Yago ran the launcher live on 2026-12-17: Japanese input through fcitx5 and Mozc works (confirmed in the logs), and Yago reports dead-key accents work. Text input and IME patches total about 4.5 days, none over a day and none needed for the launcher. Decision by Yago: do without undo, the only gap over a day, and wait for upstream. GPUI is not needed. The upstream drafts in blitz-spike/docs/upstream-drafts.md are not filed; Yago reviews them first.

### History

- 2026-12-17T02:53:53.128Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:53.128Z -->

- 2026-12-17T02:53:53.197Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:53:53.197Z -->

- 2026-12-17T19:51:09.432Z — claude claimed task
<!-- docket:event id=claim-2026-12-17T19:51:09.432Z -->

- 2026-12-17 — task closed by claude
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
