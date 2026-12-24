---
id: w0-33-large-and-scaled-surface-check
title: W0-33 Large and scaled surface check
status: done
priority: P2
owner: claude
owner_type: agent
agent_id: claude
tags: [w0-runtime, human, live-session, ui]
created_at: 2026-12-17
closed_at: 2026-12-24
---

## Context

After: [W0-23](../w0-runtime/w0-23-output-scale-support.md) Output scale support; [W0-30](../w0-runtime/done/2026-12-17-w0-30-metrics-scripts.md) Metrics scripts; [W0-32](../w0-runtime/w0-32-run-the-svelte-shell-bar-and-osd.md) Run the svelte-shell bar and OSD

## Objective

Measure a full-screen drawer on Vello CPU at scale 1.5 and 2, and one full-screen surface per monitor as an alternative to many small ones.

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
- To close: claim with `--worktree <absolute path of the repository you commit to>` and put `w0-33-large-and-scaled-surface-check` in the commit message. Docket does not recognise the short key.

## Acceptance Criteria

- [x] Frame intervals and memory recorded for both scales
- [x] The same numbers for a permanent full-screen surface holding the bar and OSD, with an input region, idle and animating, against separate surfaces
- [x] The result is noted on D-12, since the metaball blob may need it
- [x] The same full-screen case on `anyrender_vello_gpu` (formerly vello_hybrid, now Blitz's default), which the spike never measured: frame time, PSS and graphics memory
- [x] A verdict on whether Vello CPU is good enough for large drawers

## References

- `docs/roadmap.md` → Risks 3


## Notes

- Measured by Claude on Yago's real screen with Yago's go-ahead (2026-12-23, ba74e04 and 44792e3, merged c72edf8). Results: `metrics/runs/laptop/w0-hidpi/summary.md`.
  - The laptop panel is 1920x1200 at every scale, so 1.5 and 2 didn't make buffers bigger; a headless 3840x2400 output at scale 2 stood in for the large-buffer case (render cost real, scan-out not).
  - Draft verdict for Yago: single-threaded Vello CPU isn't good enough for large animated drawers (about 20 fps at 1200p at every scale, about 6 fps at 4K). Fine for bars, OSDs and still full-screen surfaces. Options: `renderer = "gpu"`, vello_cpu `multithreading`, damage-limited repaint, compositor-side transforms. Re-measure with `multithreading` before choosing.
  - `collect-metrics.py` counts GPU memory three times (once per DRM fd sharing one client id); `summarize.py` corrects for it, the W0-30 script doesn't yet.
  - Open: Yago's smoothness judgement and the verdict criterion.

- Yago's verdict (2026-12-23): GPU at about 90 MiB PSS plus about 305 MiB graphics memory is reasonable. Optimizing rendering isn't where time should go now. Yago saw some stutter in early sliding animations (likely CPU). For simple setups CPU is the best call; large animated surfaces should use the GPU renderer. Try vello_cpu `multithreading` if cheap, otherwise defer to a later wave.

- vello_cpu `multithreading` (2026-12-23, 0c14f11, `metrics/runs/laptop/w0-hidpi/multithreading/`): one Cargo feature, no init code, 8 worker threads, no runtime knob. Drawer at scale 1 went from about 20 fps (46 ms work) to about 56 fps (14.9 ms p50, 17.1 ms p95, 4 of 559 frames over 25 ms) at about 3.9 cores while animating. Bar+OSD full surface: 7.1 to 5.7 ms work, CPU 44% to 98%. Idle stays at 0 wakeups (workers park). Not enabled: binary-wide switch, high CPU cost, and the GPU renderer already holds 60 fps. Revisit as an opt-in feature alongside damage-limited repaint.
- Verdict: CPU renderer by default for simple setups; GPU renderer for large animated surfaces; rendering optimization deferred to a later wave.

## Task Log

<!-- docket:task-log:start -->

### Commits

- `0c14f11cedd8` chore(w0-33): measure vello_cpu multithreading
<!-- docket:commit hash=0c14f11cedd8f0bd7f6d7ea5f7db7ee2ddc4f914 -->

### Implementation Notes

### History

- 2026-12-17T02:53:57.640Z — task created by human
<!-- docket:event id=create-2026-12-17T02:53:57.640Z -->

- 2026-12-17T02:53:57.708Z — task triaged needs-triage -> ready-for-human
<!-- docket:event id=triage-2026-12-17T02:53:57.708Z -->

- 2026-12-23T23:07:16.269Z — claude claimed task
<!-- docket:event id=claim-2026-12-23T23:07:16.269Z -->

- 2026-12-23T23:36:06.145Z — claude released task
<!-- docket:event id=release-2026-12-23T23:36:06.145Z -->

- 2026-12-24T00:23:22.058Z — claude claimed task
<!-- docket:event id=claim-2026-12-24T00:23:22.058Z -->

- 2026-12-24 — task closed by claude
<!-- docket:event id=close-2026-12-24 -->

<!-- docket:task-log:end -->
