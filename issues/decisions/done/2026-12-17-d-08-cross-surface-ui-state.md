---
id: d-08-cross-surface-ui-state
title: D-08 Cross-surface UI state
status: done
priority: P2
owner: yago
owner_type: human
agent_id: null
tags: [decisions, human, ipc, ui]
created_at: 2026-12-17
closed_at: 2026-12-17
---

## Context

Open decision 8 in `docs/roadmap.md`. No implementation task exists yet. If accepted, add one for the `ui.*` channel; it is useful from wave 2, when popouts and drawers have to coordinate.

No task waits on this.

## Objective

Decide: Cross-surface UI state.

Recommendation from the roadmap: A `ui.*` key-value channel owned by the shell; no shared JS heap.

## Model routing

- Complexity: human
- Suggested agent: Yago
- Why this rank: a decision only Yago can make
- Verify with: `docs/roadmap.md` records the decision
- Escalate if: not applicable
- Reviewer: Yago

## Constraints

- Only Yago closes this. Agents may add options or evidence as notes.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `d-08-cross-surface-ui-state` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The decision is recorded in `docs/roadmap.md` and in the specs listed below
- [x] A follow-up implementation task exists, or the idea is dropped

## References

- `docs/architecture.md`
- `docs/services.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `d0dbe09e55f1` docs: add the Splinter specs, decisions and workspace scaffold
<!-- docket:commit hash=d0dbe09e55f1d66e0686d25807ef9061535e8afd -->

### Implementation Notes

### History

- 2026-12-17T02:54:08.435Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:08.435Z -->

- 2026-12-17T02:54:08.488Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:54:08.488Z -->

- 2026-12-17T18:32:00.552Z — yago claimed task
<!-- docket:event id=claim-2026-12-17T18:32:00.552Z -->

- 2026-12-17 — task closed by yago
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
