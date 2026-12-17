---
id: d-09-http-for-shell-typescript
title: D-09 HTTP for shell TypeScript
status: done
priority: P2
owner: yago
owner_type: human
agent_id: null
tags: [decisions, human, ipc, services]
created_at: 2026-12-17
closed_at: 2026-12-17
---

## Context

Open decision 9 in `docs/roadmap.md`. No implementation task exists yet, and no wave in the roadmap names it. If accepted, add one; the dashboard weather tab needs it.

No task waits on this.

## Objective

Decide: HTTP for shell TS (weather).

Recommendation from the roadmap: A host `http.get` command on the bus, GET only, size cap.

## Model routing

- Complexity: human
- Suggested agent: Yago
- Why this rank: a decision only Yago can make
- Verify with: `docs/roadmap.md` records the decision
- Escalate if: not applicable
- Reviewer: Yago

## Constraints

- Only Yago closes this. Agents may add options or evidence as notes.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `d-09-http-for-shell-typescript` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The decision is recorded in `docs/roadmap.md` and in the specs listed below
- [x] A follow-up implementation task exists, or the idea is dropped

## References

- `docs/services.md`
- `docs/sdk.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `d0dbe09e55f1` docs: add the Splinter specs, decisions and workspace scaffold
<!-- docket:commit hash=d0dbe09e55f1d66e0686d25807ef9061535e8afd -->

### Implementation Notes

### History

- 2026-12-17T02:54:08.537Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:08.537Z -->

- 2026-12-17T02:54:08.595Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:54:08.595Z -->

- 2026-12-17T18:32:00.680Z — yago claimed task
<!-- docket:event id=claim-2026-12-17T18:32:00.680Z -->

- 2026-12-17 — task closed by yago
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
