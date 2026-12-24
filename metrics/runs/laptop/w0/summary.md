# Wave 0 exit and memory gate (W0-34)

Run 2026-12-23 on the laptop (Ryzen 7 5825U, 14.5 GiB RAM, kernel 7.3.6-3-cachyos, Mesa 26.3.2),
Hyprland 0.57, release build of splinter at `c72edf8` (binary sha256 in
`memory-2mon/machine.json`). Shell: svelte-shell bar + OSD from its `shell.toml` (copy with
`app_id = "caelestia-w034"` and `renderer = "cpu"`, `dist/` built the same day).

## Result

| Criterion | Result | Pass |
| --- | --- | --- |
| Bar and OSD from `shell.toml` on every monitor | `hyprctl layers` shows a bar (48 px, exclusive zone) and an OSD (68x404) surface on both eDP-1 and W034; first frames 260-420 ms; `ui.set osd true/false` via `splinter-shell ctl` returned `{"ok":true}` | yes (OSD visibility toggle confirmed by command result only, not by eye) |
| <= 230 MB PSS, 2 monitors, Vello CPU | median PSS over the last 10 min: **60.7 MiB** (range 60.5 to 61.2 MiB); RSS median 67.5 MiB | yes (about 26% of budget) |
| Idle wakeups near zero | 2.17 voluntary switches/s, 0.17 preempted/s, 0.125% of one core over 120 s (after a 15 s settle) | yes, with a note below |

GPU memory is 0 (Vello CPU, `wl_shm`; no DRM client). `drm_clients.csv` counts each DRM client
once; the run recorded 0 clients and 0 swap, so the PSS reading is not deflated by swapping. The
`collect-metrics.py` per-fd overcount does not affect this run: `run-memory.py` summarizes from
`drm_clients.csv` (already deduplicated) and `measure-wakeups.py` calls the same deduplicating
`drm_clients()`.

Wakeup note: a 20 s per-thread check showed all of the ~2/s on the main `splinter-shell` thread
(JS/UI thread); every other thread was silent. The source (a shell timer or a Splinter tick) was
not tracked down. It costs about 0.1% CPU, so it meets "near zero", but it is not exactly zero.

## Method

- `metrics/scripts/run-memory.py run --machine laptop/w0 --shell <copy>`: 20 min at 5 s samples,
  median PSS of the last 10 min (`memory-2mon/cpu-steady/`).
- `metrics/scripts/measure-wakeups.py --shell <copy> --out metrics/runs/laptop/w0/wakeups-2mon`
  (`wakeups-2mon/wakeups.json`).
- Layer check, per-thread wakeup check and OSD toggle ran in separate short sessions outside the
  measurement windows.

## Limits

- The second monitor is a Hyprland headless output (`W034`, 1920x1080@60, scale 1) next to the
  laptop panel eDP-1 (1920x1200@60, scale 1). It is a real wl_output with a real layer-shell
  surface, but no scanout, so it exercises per-output surfaces and buffers, not a second panel's
  presentation timing. The headless output was removed afterwards.
- Fixture data only (live services arrive in Wave 1); the gate is re-measured there.
- Compositor-side cost is not included. One run, no repeat.
