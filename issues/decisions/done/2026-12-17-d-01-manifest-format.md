---
id: d-01-manifest-format
title: D-01 Manifest format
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

Open decision 1 in `docs/roadmap.md`. 

Tasks waiting at `needs-info`:

- [W0-16](../../w0-runtime/w0-16-manifest-file-loading.md) Manifest file loading

## Objective

Decide: Manifest format.

Recommendation from the roadmap: TOML. `serde_yaml` is deprecated; `toml` is already picked.

## Model routing

- Complexity: human
- Suggested agent: Yago
- Why this rank: a decision only Yago can make
- Verify with: `docs/roadmap.md` records the decision
- Escalate if: not applicable
- Reviewer: Yago

## Constraints

- Only Yago closes this. Agents may add options or evidence as notes.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `d-01-manifest-format` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The decision is recorded in `docs/roadmap.md` and in the specs listed below
- [x] The waiting tasks are updated if the decision differs from the recommendation, then triaged out of `needs-info`

## References

- `docs/config.md`
- `docs/roadmap.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `d0dbe09e55f1` docs: add the Splinter specs, decisions and workspace scaffold
<!-- docket:commit hash=d0dbe09e55f1d66e0686d25807ef9061535e8afd -->

### Implementation Notes

### History

- 2026-12-17T02:54:07.812Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:07.812Z -->

- 2026-12-17T02:54:07.861Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:54:07.861Z -->

- 2026-12-17T18:31:59.656Z — yago claimed task
<!-- docket:event id=claim-2026-12-17T18:31:59.656Z -->

- 2026-12-17 — task closed by yago
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
