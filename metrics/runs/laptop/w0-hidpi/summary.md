# W0-33: large and scaled surfaces (laptop, 2026-12-23)

Task `w0-33-large-and-scaled-surface-check`. Release build of `splinter-shell` from branch
`w0-33-hidpi-metrics`, `SPLINTER_FRAME_STATS=1`, sampled by `metrics/scripts/collect-metrics.py`
(1 s interval). Raw data in `raw/`, the table below in `results.csv` (`python3 summarize.py`),
test shells and run scripts in `shells/`.

## Machine

- Ryzen 7 5825U (8C/16T), Radeon Barcelo iGPU (amdgpu), 14 GiB RAM, CachyOS kernel 7.3.6.
- Hyprland 0.57.2 (Lua config), eDP-1 1920x1200@60.003, one monitor (a top bar reserves 35 px).
- `4k@2` rows: a Hyprland headless output, 3840x2400@60 at scale 2, created for the run and
  removed afterwards. It is composited but not scanned out.

## Scenarios

One raw bundle (`shells/app.js`, host functions only), timeline per run: idle 0-5 s, animate
5-15 s, idle 15-20 s, then SIGTERM.

- **drawer**: one overlay surface anchored to all edges (`input = "none"`) holding a panel with a
  gradient, rounded corners and 48 tiles (shadow, radial-gradient icon, text). Animation: the
  whole panel's `transform: translateY` and `opacity`, 1.2 s open / 1.2 s close, continuous.
- **full**: one permanent overlay surface anchored to all edges holding a 48 px bar and a 68x404
  OSD, with `shell.surface.set_input_region` covering only those two. Animation: the bar's
  indicator slides, the OSD slides, fades and fills.
- **separate**: the same bar (top layer, 48 px) and OSD (overlay, 68x404) as two surfaces.

Columns: `frames` and `late` (intervals > 25 ms, at least one missed 60 Hz vblank) cover the
10 s animation; interval = time between frame callbacks; work = JS + style/layout + paint
(paint includes the renderer and present). PSS idle = median of 2.5-5 s; anim = max of 6-15 s
(whole process). GPU = amdgpu `drm-memory-vram + drm-memory-gtt` (resident) of the process's one
DRM client. Vello CPU allocates no GPU memory; its wl_shm buffers are in PSS.

## Results

Frame interval and work in ms (p50 / p95 / max).

### Full-screen drawer

| output | renderer | buffer | frames | late | interval | work | PSS idle / anim MiB | GPU MiB |
|---|---|---|---|---|---|---|---|---|
| eDP-1 @1 | cpu | 1920x1165 | 179 | 174 | 50.4 / 67.2 / 84.9 | 46.4 / 61.8 / 64.6 | 31.8 / 32.6 | 0 |
| eDP-1 @1 | gpu | 1920x1165 | 601 | 0 | 16.7 / 17.2 / 17.9 | 9.5 / 11.7 / 15.1 | 94.3 / 95.9 | 303 |
| eDP-1 @1.5 | cpu | 1920x1148 | 221 | 214 | 49.8 / 66.8 / 70.2 | 37.7 / 57.1 / 59.7 | 30.9 / 31.8 | 0 |
| eDP-1 @1.5 | gpu | 1920x1148 | 600 | 1 | 16.7 / 17.2 / 32.5 | 8.3 / 10.6 / 16.2 | 89.8 / 96.6 | 301 |
| eDP-1 @2 | cpu | 1920x1130 | 216 | 209 | 49.8 / 66.2 / 67.2 | 35.9 / 49.0 / 53.2 | 29.9 / 30.6 | 0 |
| eDP-1 @2 | gpu | 1920x1130 | 601 | 0 | 16.7 / 17.2 / 18.1 | 7.4 / 9.1 / 10.6 | 90.5 / 91.7 | 301 |
| 4k@2 | cpu | 3840x2330 | 61 | 61 | 157.6 / 222.1 / 230.0 | 150.1 / 212.8 / 218.0 | 45.1 / 48.0 | 0 |
| 4k@2 | gpu | 3840x2330 | 488 | 109 | 17.9 / 27.9 / 39.3 | 16.7 / 25.9 / 34.1 | 90.4 / 91.7 | 354 |

### Permanent full-screen surface (bar + OSD, input region)

| output | renderer | buffer | frames | late | interval | work | PSS idle / anim MiB | GPU MiB |
|---|---|---|---|---|---|---|---|---|
| eDP-1 @1 | cpu | 1920x1165 | 600 | 1 | 16.7 / 17.3 / 38.3 | 7.1 / 8.1 / 11.5 | 29.6 / 30.0 | 0 |
| eDP-1 @1 | gpu | 1920x1165 | 601 | 0 | 16.7 / 17.1 / 17.9 | 4.8 / 5.7 / 8.5 | 90.9 / 91.3 | 306 |
| eDP-1 @1.5 | cpu | 1920x1148 | 599 | 2 | 16.7 / 17.3 / 37.8 | 7.1 / 8.3 / 10.0 | 29.8 / 30.2 | 0 |
| eDP-1 @1.5 | gpu | 1920x1148 | 601 | 0 | 16.7 / 17.2 / 18.1 | 4.8 / 6.0 / 7.8 | 90.6 / 91.0 | 304 |
| eDP-1 @2 | cpu | 1920x1130 | 599 | 2 | 16.7 / 17.2 / 37.9 | 7.2 / 8.5 / 11.3 | 29.8 / 30.1 | 0 |
| eDP-1 @2 | gpu | 1920x1130 | 601 | 0 | 16.7 / 17.2 / 17.8 | 4.9 / 6.4 / 7.5 | 91.0 / 91.3 | 304 |
| 4k@2 | cpu | 3840x2330 | 326 | 325 | 30.1 / 38.6 / 57.3 | 23.7 / 27.3 / 44.6 | 42.4 / 42.8 | 0 |
| 4k@2 | gpu | 3840x2330 | 599 | 0 | 16.7 / 17.1 / 21.0 | 12.5 / 14.5 / 19.7 | 90.2 / 90.7 | 357 |

### Separate bar and OSD surfaces

| output | renderer | bar work | OSD work | late (bar/OSD) | PSS idle / anim MiB | GPU MiB |
|---|---|---|---|---|---|---|
| eDP-1 @1 | cpu | 0.8 / 1.1 / 2.2 | 0.6 / 0.8 / 1.1 | 0 / 0 | 26.4 / 26.9 | 0 |
| eDP-1 @1 | gpu | 2.6 / 3.4 / 5.5 | 2.2 / 4.2 / 5.7 | 0 / 0 | 102.6 / 107.1 | 413 |
| eDP-1 @1.5 | cpu | 1.1 / 1.5 / 2.0 | 0.8 / 1.1 / 1.7 | 0 / 0 | 26.7 / 27.2 | 0 |
| eDP-1 @1.5 | gpu | 2.4 / 2.9 / 4.2 | 2.1 / 2.6 / 3.6 | 0 / 0 | 102.6 / 104.9 | 413 |
| eDP-1 @2 | cpu | 1.0 / 1.4 / 2.2 | 0.9 / 1.3 / 1.8 | 0 / 0 | 26.5 / 27.2 | 0 |
| eDP-1 @2 | gpu | 2.3 / 2.8 / 3.8 | 2.2 / 2.8 / 4.0 | 0 / 0 | 103.6 / 105.6 | 414 |
| 4k@2 | cpu | 1.4 / 1.7 / 2.6 | 0.9 / 1.3 / 1.6 | 0 / 0 | 27.0 / 27.6 | 0 |
| 4k@2 | gpu | 2.5 / 3.1 / 8.2 | 2.2 / 3.0 / 7.0 | 0 / 0 | 103.3 / 105.8 | 416 |

All separate-surface runs held 16.7 ms p50 intervals (p95 ≤ 17.6 ms, 600-601 frames each).

## Reading

- **Scale does not change the pixel count on this laptop.** The panel is 1920x1200 whatever the
  scale, so the buffers at 1.5 and 2 are the same size as at 1 (fractional scale renders at
  device pixels through the viewport, as W0-23 intended). Work even falls slightly at higher
  scales because less content fits. Cost tracks device pixels and content; the 4K headless
  output is the case that quadruples pixels.
- **Vello CPU cannot animate a full-screen drawer.** About 46 ms per frame at 1920x1165
  (~20 fps, 97% of frames late) at every scale, 150 ms at 3840x2330 (~6 fps). Time is all in
  paint; JS and layout stay under 1 ms. `anyrender_vello_cpu` is built without its
  `multithreading` feature, so this is one core.
- **A permanent full-screen surface is fine on CPU at 1200p but not at 4K.** Splinter repaints the
  whole surface each frame (no damage), so animating a 68 px OSD costs 7 ms at 1920x1165 against
  under 1 ms for the separate surfaces, and 24 ms (30 fps) at 4K. Memory is similar (+3 MiB PSS
  at 1200p, +15 MiB at 4K over separate surfaces).
- **`anyrender_vello_gpu` holds 60 fps** for the drawer at 1200p (7-10 ms) and for the full
  surface at 4K, and is borderline for the 4K drawer (p50 17.9 ms, 22% late). It costs about
  +60 MiB PSS and 300-415 MiB resident GPU memory (VRAM carve-out + GTT on this APU) for the
  first surface, versus 0 for CPU. Separate surfaces cost more GPU memory than one big surface
  (413 against 304 MiB): it is per-surface swapchain and pipeline state, not per pixel.

## Draft verdict

Vello CPU (single-threaded, as built today) is **not good enough for large animated drawers**:
it misses vblank on two of every three frames on a 1200p panel and is unusable at 4K. It stays
the right default for bars, OSDs and other small surfaces (≤ 3 ms at every scale), and for a
full-screen surface that stays still. For a full-screen drawer, either the shell uses
`renderer = "gpu"` or Splinter needs one of: vello_cpu `multithreading`, damage-limited repaint
(would fix the full-surface case, not a whole-panel transform), or compositing the drawer's
transform/opacity instead of repainting it. Re-measure with `multithreading` before choosing.

## Limits of this measurement

- One machine, one 1200p panel; 4K was a headless output (render cost and buffer memory are real,
  scan-out is not).
- Synthetic bundles, not svelte-shell; the drawer's content (48 tiles with shadows and gradients)
  is a guess at a launcher, and paint cost depends on it.
- 20 s runs, single sample each; memory is not a 20-minute steady state.
- GPU memory is amdgpu's resident `drm-memory-*` for the process's one client.
  `collect-metrics.py` adds it once per DRM fd (three fds share one client here), so its raw
  `drm_total_kib` is 3x; `summarize.py` divides by `drm_fds`.
- The runs shared the machine with the normal desktop session; other load was not controlled.
