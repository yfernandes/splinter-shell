# W0-33 follow-up: vello_cpu multithreading (laptop, 2026-12-23)

Branch `w0-33-vello-mt`. Only change tested: `anyrender_vello_cpu = { version = "=0.20.0", features = ["softbuffer_window_renderer", "multithreading"] }`
in the workspace `Cargo.toml` (forwards to `vello_cpu/multithreading`). No init code: `vello_cpu::RenderSettings::default()`
picks `min(available_parallelism - 1, 8)` = 8 worker threads. anyrender 0.20.0 calls `RenderContext::new`, so the thread
count is not configurable from Splinter without an anyrender change. The Cargo change was reverted; only metrics are committed.

Same harness and bundles as `../shells/`, app_id `splinter-w033mt-*`, eDP-1 1920x1200 at scale 1 (not changed), release
build, `SPLINTER_FRAME_STATS=1`, 80 s runs (idle 0-5 s, animate 5-15 s, idle after). Single sample each.
Raw data in `raw/scale-1/`.

## Results (scale 1, CPU renderer, 1920x1165 buffer)

| scenario | build | frames/10 s | late (>25 ms) | interval p50/p95/max ms | work p50/p95/max ms | PSS idle / anim MiB | CPU during animation |
|---|---|---|---|---|---|---|---|
| full-screen drawer | single-thread | 179 | 174 | 50.4 / 67.2 / 84.9 | 46.4 / 61.8 / 64.6 | 31.8 / 32.6 | 83% of one core |
| full-screen drawer | multithreading | 559 | 4 | 17.4 / 21.1 / 53.0 | 14.9 / 17.1 / 20.3 | 34.3 / 37.9 | 391% (~3.9 cores) |
| full surface bar+OSD | single-thread | 600 | 1 | 16.7 / 17.3 / 38.3 | 7.1 / 8.1 / 11.5 | 29.6 / 30.0 | 44% of one core |
| full surface bar+OSD | multithreading | 599 | 1 | 16.7 / 17.1 / 37.8 | 5.7 / 7.1 / 7.7 | 31.0 / 32.1 | 98% (~1 core) |

CPU = utime+stime ticks of the process over 6-14 s divided by wall time (100% = one core). The single-thread
numbers come from the existing raw runs, same method.

Idle (20-79 s, after the animation): 0.00% CPU and 0 voluntary plus involuntary context switches on any of the
10 threads over a separate 60 s window (25-85 s) of the drawer bundle. Workers park, nothing spins at idle.
Thread count: 10 (was 2).

## Reading

- The drawer goes from ~20 fps to ~56 fps (3.3x faster, 46 to 15 ms work). Only 4 frames exceed 25 ms, but p95 work
  (17.1 ms) is above one 16.7 ms vblank, so about 7% of frames miss a vblank (559 frames of a possible 600, interval
  p50 17.4 ms). It is close to 60 fps, not locked; GPU renderer stays locked at 9.5 ms work.
- It costs ~3.9 cores while animating (vs 0.8). On an 8C/16T laptop that is affordable for a transient drawer, but
  it is battery and thermal cost and would contend with a busy desktop.
- The always-present full surface case gets only 20% faster (7.1 to 5.7 ms) yet doubles CPU (44% to 98%), because
  workers are woken for a repaint that did not need them. For small surfaces (bar, OSD at 1-3 ms) threading is
  overhead with no benefit; not measured separately here.
- +2.5 to 5 MiB PSS (worker stacks, per-thread scratch).

## Recommendation

Do not enable by default. It is a binary-wide switch (build feature, no runtime knob in anyrender 0.20.0), and
its benefit is confined to full-screen animated surfaces, which are also where `renderer = "gpu"` already holds
60 fps with much more headroom. The CPU renderer with multithreading is a plausible fallback for a drawer on
machines without a usable GPU, but at 1200p it only reaches ~56 fps and at 4K (not measured) it would still need
~4x the work. Keep it as an opt-in Cargo feature if wanted, and revisit alongside damage-limited repaint.

## Limits

One sample per scenario, scale 1 only (scales 1.5/2 and 4K headless not run, per the run constraints), shared
desktop session, and the 1 s sampler. CPU % is process-wide, not per-core.
