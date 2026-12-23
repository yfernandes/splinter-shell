---
id: d-12-metaball-blob
title: D-12 Metaball blob
status: done
priority: P2
owner: yago
owner_type: human
agent_id: null
tags: [decisions, human, ui]
created_at: 2026-12-17
closed_at: 2026-12-17
---

## Context

Open decision 12 in `docs/roadmap.md`. Cosmetic; nothing waits on this. The work is listed as Later.

No task waits on this.

## Objective

Decide: Metaball blob.

Recommendation from the roadmap: Custom Vello paint, after wave 1; drop if it costs more than a few days.

## Model routing

- Complexity: human
- Suggested agent: Yago
- Why this rank: a decision only Yago can make
- Verify with: `docs/roadmap.md` records the decision
- Escalate if: not applicable
- Reviewer: Yago

## Constraints

- Only Yago closes this. Agents may add options or evidence as notes.
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `d-12-metaball-blob` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] The decision is recorded in `docs/roadmap.md` and in the specs listed below

## References

- `docs/migration.md`


## Notes

- W0-33 (2026-12-23, laptop, `metrics/runs/laptop/w0-hidpi/`): one full-screen surface per monitor holding the bar and OSD with an input region is viable on Vello CPU at 1200p (60 fps, 7 ms per frame, +3 MiB PSS against separate surfaces). Splinter repaints the whole surface every frame, so even a small animation costs the full surface: 24 ms per frame at 4K (30 fps). Full-screen animated content such as a drawer or the metaball blob costs about 46 ms per frame at 1200p and 150 ms at 4K on single-threaded Vello CPU, so it can't hold 60 fps. `anyrender_vello_gpu` holds 60 fps at 1200p (7-10 ms) and is borderline at 4K (p50 17.9 ms), for about 300-360 MiB GPU memory per process. A blob on a shared full-screen surface needs the GPU renderer, damage-limited repaint or multithreaded vello_cpu; re-check after any of these lands.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `d0dbe09e55f1` docs: add the Splinter specs, decisions and workspace scaffold
<!-- docket:commit hash=d0dbe09e55f1d66e0686d25807ef9061535e8afd -->

### Implementation Notes

### History

- 2026-12-17T02:54:08.848Z — task created by human
<!-- docket:event id=create-2026-12-17T02:54:08.848Z -->

- 2026-12-17T02:54:08.903Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:54:08.903Z -->

- 2026-12-17T18:32:00.937Z — yago claimed task
<!-- docket:event id=claim-2026-12-17T18:32:00.937Z -->

- 2026-12-17 — task closed by yago
<!-- docket:event id=close-2026-12-17 -->

<!-- docket:task-log:end -->
