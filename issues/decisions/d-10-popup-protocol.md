---
id: d-10-popup-protocol
title: D-10 Popup protocol
status: ready-for-human
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [decisions, human, ui]
created_at: 2026-12-17
closed_at: null
---

## Context

Open decision 10 in `docs/roadmap.md`. Decide after W2-01, which tries both options.

After: [W2-01](../w2-surfaces-ext/w2-01-port-02-bar-popouts.md) PORT-02 Bar popouts

Tasks waiting at `needs-info`:

- [W2-02](../w2-surfaces-ext/w2-02-popup-commands.md) Popup commands

## Objective

Decide: Popups.

Recommendation from the roadmap: Decided by PORT-02: `xdg_popup` on the layer surface if Blitz clips right, else a layer surface.

## Model routing

- Complexity: human
- Suggested agent: Yago
- Why this rank: a decision only Yago can make
- Verify with: `docs/roadmap.md` records the decision
- Escalate if: not applicable
- Reviewer: Yago

## Constraints

- Only Yago closes this. Agents may add options or evidence as notes.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `d-10-popup-protocol` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] The decision is recorded in `docs/roadmap.md` and in the specs listed below
- [ ] The waiting tasks are updated if the decision differs from the recommendation, then triaged out of `needs-info`

## References

- `docs/architecture.md`
- `docs/services.md`


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:08.646Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:08.646Z -->

- 2026-12-17T02:54:08.698Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:54:08.698Z -->

<!-- docket:task-log:end -->
