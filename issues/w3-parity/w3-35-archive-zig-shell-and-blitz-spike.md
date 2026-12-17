---
id: w3-35-archive-zig-shell-and-blitz-spike
title: W3-35 Archive zig-shell and blitz-spike
status: ready-for-human
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w3-parity, human, docs]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W3-34](../w3-parity/w3-34-wave-3-exit-and-memory-gate.md) Wave 3 exit and memory gate; [D-05](../decisions/done/2026-12-17-d-05-github-repository-names.md) GitHub repository names

## Objective

Retire the two source projects.

Files:

- `../zig-shell/README.md` (archive note)
- `../blitz-spike/README.md` (archive note)

## Model routing

- Complexity: human
- Suggested agent: Yago
- Why this rank: an outward-facing, hard to reverse step
- Verify with: manual: both repositories show the note and are archived
- Escalate if: not applicable
- Reviewer: Yago

## Constraints

- Done by Yago; an agent may prepare it.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w3-35-archive-zig-shell-and-blitz-spike` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [ ] README notes point to Splinter
- [ ] The GitHub repositories that exist are archived
- [ ] Splinter docs link to the spike's `docs/results.md` and metrics

## References

- `docs/migration.md` → zig-shell and blitz-spike


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:54:06.975Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:06.975Z -->

- 2026-12-17T02:54:07.027Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:54:07.027Z -->

<!-- docket:task-log:end -->
