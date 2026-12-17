---
id: d-05-github-repository-names
title: D-05 GitHub repository names
status: done
priority: P2
owner: yago
owner_type: human
agent_id: null
tags: [decisions, human, docs]
created_at: 2026-12-17
closed_at: 2026-12-17
---

## Context

Open decision 5 in `docs/roadmap.md`. Today `yfernandes/Splinter` holds zig-shell. Renaming and pushing are Yago's to do.

Tasks waiting at `needs-info`:

- [W4-03](../../w4-release/w4-03-aur-package.md) AUR package

## Objective

Decide: GitHub repo.

Recommendation from the roadmap: Rename the zig repo to `zig-shell`, push this one as `Splinter`.

## Model routing

- Complexity: human
- Suggested agent: Yago
- Why this rank: a decision only Yago can make
- Verify with: `docs/roadmap.md` records the decision
- Escalate if: not applicable
- Reviewer: Yago

## Constraints

- Only Yago closes this. Agents may add options or evidence as notes.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `d-05-github-repository-names` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The decision is recorded in `docs/roadmap.md` and in the specs listed below
- [x] The waiting tasks are updated if the decision differs from the recommendation, then triaged out of `needs-info`

## References

- `docs/migration.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `d0dbe09e55f1` docs: add the Splinter specs, decisions and workspace scaffold
<!-- docket:commit hash=d0dbe09e55f1d66e0686d25807ef9061535e8afd -->

### Implementation Notes

### History

- 2026-12-17T02:54:08.117Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:08.117Z -->

- 2026-12-17T02:54:08.171Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:54:08.171Z -->

- 2026-12-17T18:32:00.170Z — yago claimed task
<!-- docket:event id=claim-2026-12-17T18:32:00.170Z -->

- 2026-12-17 — task closed by yago
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
