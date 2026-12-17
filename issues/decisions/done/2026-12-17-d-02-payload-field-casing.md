---
id: d-02-payload-field-casing
title: D-02 Payload field casing
status: done
priority: P2
owner: yago
owner_type: human
agent_id: null
tags: [decisions, human, ipc]
created_at: 2026-12-17
closed_at: 2026-12-17
---

## Context

Open decision 2 in `docs/roadmap.md`. Affects every channel, all UI code and the fixtures, so it is expensive to change later.

Tasks waiting at `needs-info`:

- [W0-03](../../w0-runtime/done/2026-12-17-w0-03-schema-registry-and-shell-channels.md) Schema registry and shell channels

## Objective

Decide: Payload field casing (zig mixes `bus_name` and `busName`).

Recommendation from the roadmap: Normalize to camelCase now (`serde(rename_all)`). svelte-shell has to port anyway, and TS errors find every site.

## Model routing

- Complexity: human
- Suggested agent: Yago
- Why this rank: a decision only Yago can make
- Verify with: `docs/roadmap.md` records the decision
- Escalate if: not applicable
- Reviewer: Yago

## Constraints

- Only Yago closes this. Agents may add options or evidence as notes.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `d-02-payload-field-casing` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The decision is recorded in `docs/roadmap.md` and in the specs listed below
- [x] The waiting tasks are updated if the decision differs from the recommendation, then triaged out of `needs-info`

## References

- `docs/services.md`
- `docs/roadmap.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `d0dbe09e55f1` docs: add the Splinter specs, decisions and workspace scaffold
<!-- docket:commit hash=d0dbe09e55f1d66e0686d25807ef9061535e8afd -->

### Implementation Notes

### History

- 2026-12-17T02:54:07.912Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:07.912Z -->

- 2026-12-17T02:54:07.961Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:54:07.961Z -->

- 2026-12-17T18:31:59.785Z — yago claimed task
<!-- docket:event id=claim-2026-12-17T18:31:59.785Z -->

- 2026-12-17 — task closed by yago
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
