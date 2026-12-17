---
id: w0-33-large-and-scaled-surface-check
title: W0-33 Large and scaled surface check
status: ready-for-human
priority: P2
owner: human
owner_type: human
agent_id: null
tags: [w0-runtime, human, live-session, ui]
created_at: 2026-12-17
closed_at: null
---

## Context

After: [W0-23](../w0-runtime/w0-23-output-scale-support.md) Output scale support; [W0-30](../w0-runtime/w0-30-metrics-scripts.md) Metrics scripts; [W0-32](../w0-runtime/w0-32-run-the-svelte-shell-bar-and-osd.md) Run the svelte-shell bar and OSD

## Objective

Measure a full-screen drawer on Vello CPU at scale 1.5 and 2.

Files:

- `metrics/runs/<machine>/w0-hidpi/`

## Model routing

- Complexity: human
- Suggested agent: Yago
- Why this rank: needs real displays and a judgement on smoothness
- Verify with: manual: full-screen drawer open and close with frame stats, at scale 1.5 and 2
- Escalate if: not applicable
- Reviewer: Yago

## Constraints

- Run on a live session by Yago; an agent may prepare the commands.

## Acceptance Criteria

- [ ] Frame intervals and memory recorded for both scales
- [ ] A verdict on whether Vello CPU is good enough for large drawers

## References

- `docs/roadmap.md` → Risks 3


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

### Implementation Notes

### History

- 2026-12-17T02:53:57.640Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:57.640Z -->

- 2026-12-17T02:53:57.708Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:53:57.708Z -->

<!-- docket:task-log:end -->
