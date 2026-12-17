---
id: d-03-typescript-type-generation
title: D-03 TypeScript type generation
status: done
priority: P2
owner: yago
owner_type: human
agent_id: null
tags: [decisions, human, ipc, sdk]
created_at: 2026-12-17
closed_at: 2026-12-17
---

## Context

Open decision 3 in `docs/roadmap.md`. Also settle how it runs: `cargo xtask ipc-types` or a build step. `docs/sdk.md` leaves that open too.

Tasks waiting at `needs-info`:

- [W0-06](../../w0-runtime/w0-06-generated-typescript-channel-types.md) Generated TypeScript channel types

## Objective

Decide: TS type generation.

Recommendation from the roadmap: `ts-rs` (derive per type, mature). `specta` if we want a registry later.

## Model routing

- Complexity: human
- Suggested agent: Yago
- Why this rank: a decision only Yago can make
- Verify with: `docs/roadmap.md` records the decision
- Escalate if: not applicable
- Reviewer: Yago

## Constraints

- Only Yago closes this. Agents may add options or evidence as notes.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `d-03-typescript-type-generation` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The decision is recorded in `docs/roadmap.md` and in the specs listed below
- [x] The waiting tasks are updated if the decision differs from the recommendation, then triaged out of `needs-info`

## References

- `docs/sdk.md`
- `docs/dependencies.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `d0dbe09e55f1` docs: add the Splinter specs, decisions and workspace scaffold
<!-- docket:commit hash=d0dbe09e55f1d66e0686d25807ef9061535e8afd -->

### Implementation Notes

### History

- 2026-12-17T02:53:24.693Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:24.693Z -->

- 2026-12-17T02:53:24.764Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:53:24.764Z -->

- 2026-12-17T18:31:59.915Z — yago claimed task
<!-- docket:event id=claim-2026-12-17T18:31:59.915Z -->

- 2026-12-17 — task closed by yago
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
