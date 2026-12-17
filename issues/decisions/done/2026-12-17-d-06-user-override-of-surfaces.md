---
id: d-06-user-override-of-surfaces
title: D-06 User override of surfaces
status: done
priority: P2
owner: yago
owner_type: human
agent_id: null
tags: [decisions, human, config]
created_at: 2026-12-17
closed_at: 2026-12-17
---

## Context

Open decision 6 in `docs/roadmap.md`. 

Tasks waiting at `needs-info`:

- [W0-17](../../w0-runtime/w0-17-config-layering-and-merge.md) Config layering and merge

## Objective

Decide: User override of `[[surfaces]]`.

Recommendation from the roadmap: Merge by `name`, not replace. Small code, much nicer for ricers.

## Model routing

- Complexity: human
- Suggested agent: Yago
- Why this rank: a decision only Yago can make
- Verify with: `docs/roadmap.md` records the decision
- Escalate if: not applicable
- Reviewer: Yago

## Constraints

- Only Yago closes this. Agents may add options or evidence as notes.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `d-06-user-override-of-surfaces` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The decision is recorded in `docs/roadmap.md` and in the specs listed below
- [x] The waiting tasks are updated if the decision differs from the recommendation, then triaged out of `needs-info`

## References

- `docs/config.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `d0dbe09e55f1` docs: add the Splinter specs, decisions and workspace scaffold
<!-- docket:commit hash=d0dbe09e55f1d66e0686d25807ef9061535e8afd -->

### Implementation Notes

### History

- 2026-12-17T02:54:08.225Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:08.225Z -->

- 2026-12-17T02:54:08.276Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:54:08.276Z -->

- 2026-12-17T18:32:00.299Z — yago claimed task
<!-- docket:event id=claim-2026-12-17T18:32:00.299Z -->

- 2026-12-17 — task closed by yago
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
