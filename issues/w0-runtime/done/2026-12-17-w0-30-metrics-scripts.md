---
id: w0-30-metrics-scripts
title: W0-30 Metrics scripts
status: done
priority: P2
owner: gemini
owner_type: agent
agent_id: gemini
tags: [w0-runtime, c1, docs]
created_at: 2026-12-17
closed_at: 2026-12-17
---

## Context

Port from:

- `../blitz-spike/metrics/scripts/`

## Objective

Copy the measurement scripts and point them at the `splinter-shell` binary.

Files:

- `metrics/scripts/collect-metrics.py`
- `metrics/scripts/run-memory.py`
- `metrics/scripts/measure-wakeups.py`
- `metrics/README.md`

## Model routing

- Complexity: c1
- Suggested agent: Haiku, Gemini Flash or Codex mini
- Why this rank: a copy with renamed commands
- Verify with: `python3 metrics/scripts/run-memory.py summarize ../blitz-spike/metrics/runs/laptop/bs06-1mon`
- Escalate if: the first-frame or process matching no longer works. If a task listed under "After" is not merged yet, release this one instead of stubbing it
- Reviewer: a c3-capable model or Yago reviews the diff

## Constraints

- Do not copy the recorded runs.
- Do not change how PSS is computed.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-30-metrics-scripts` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] `summarize` on the spike run prints the same numbers as the original script
- [x] Run commands use `splinter-shell <shell>` instead of the spike flags
- [x] 20-minute steady run, median of the last 10 minutes, as in the memory gate
- [x] The README says how to run the gate
- [x] `python3 metrics/scripts/run-memory.py summarize ../blitz-spike/metrics/runs/laptop/bs06-1mon` passes

## References

- `docs/roadmap.md` → Memory gate


## Notes

## Task Log

<!-- docket:task-log:start -->

### Commits

- `5e995135390f` feat(w0-30): add the memory and wakeup measurement scripts
<!-- docket:commit hash=5e995135390fc88968611b50b77a9a92df11b89a -->

### Implementation Notes

### History

- 2026-12-17T02:53:57.213Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:57.213Z -->

- 2026-12-17T02:53:57.283Z — task triaged needs-triage -> ready-for-agent
<!-- docket:event id=triage-2026-12-17T02:53:57.283Z -->

- 2026-12-17T20:27:16.359Z — gemini claimed task
<!-- docket:event id=claim-2026-12-17T20:27:16.359Z -->

- 2026-12-17 — task closed by gemini
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
