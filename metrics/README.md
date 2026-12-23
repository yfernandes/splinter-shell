# Metrics

Measurement scripts for `splinter-shell`, ported from `../blitz-spike/metrics/scripts/`.

## Scripts

- [`collect-metrics.py`](scripts/collect-metrics.py): runs a command and samples process-tree RAM (`pss_kib`, `rss_kib`, private/shared), DRM/amdgpu GPU memory, threads, FDs, and CPU ticks into `samples.csv` and `process_samples.csv`.
- [`run-memory.py`](scripts/run-memory.py): runs the 20-minute steady-state memory measurement (`5 s` sampling, median PSS over the last 10 minutes), writes deduplicated per-client GPU memory to `drm_clients.csv` and host metadata to `machine.json`, and prints a Markdown summary via `summarize`.
- [`measure-wakeups.py`](scripts/measure-wakeups.py): measures idle CPU usage, voluntary context switches (`wakeups_s`), involuntary context switches (`preempted_s`), and DRM GPU memory over a settle + measurement window.

## Memory gate

Target (`docs/roadmap.md`): **≤ 230 MB PSS** with **2 monitors** on **Vello CPU**, measured on a **release build** over a **20-minute run** (median of the last 10 minutes), with idle CPU wakeups near zero.

Vello CPU is the default renderer (`renderer = "cpu"` in `shell.toml`). Build the release binary and run on a 2-monitor Hyprland session:

```sh
cargo build --release
python3 metrics/scripts/run-memory.py run --machine <machine> --shell <shell>
python3 metrics/scripts/measure-wakeups.py --shell <shell> --out metrics/runs/<machine>/wakeups-2mon
```

Summarize any run directory (including `../blitz-spike/metrics/runs/*`):

```sh
python3 metrics/scripts/run-memory.py summarize <run-dir>
```

## Frame stats

Set `SPLINTER_FRAME_STATS=1` to have each surface log a summary when an animation ends (the
surface goes idle after a run of at least 10 back-to-back frames):

```text
surface{name=drawer output=eDP-1}: 167 frames, 160 late (>25 ms), p50/p95/max ms: interval …, js …, resolve …, paint …, work …
```

`interval` is the gap between frame callbacks, `late` counts intervals over 1.5 periods of a
60 Hz output (at least one missed vblank), and `work` is js + resolve + paint. A surface that is
still animating at shutdown logs nothing, so test bundles should stop animating before they exit.
Use it with `collect-metrics.py` for memory; see `runs/laptop/w0-hidpi/` (W0-33).

## Notes

- The spike's `--cpu`, `--osd-demo`, and `--no-osd` flags do not exist in `splinter-shell`. Renderer selection comes from `shell.toml` (`renderer = "cpu" | "gpu"`).
- OSD animation peak and no-OSD wakeup cases are omitted from `run-memory.py` and `measure-wakeups.py` until an OSD demo can be driven through Splinter.
- Startup first-frame timing (`--launches`) defaults to `0` (skipped) until `splinter-shell` emits surface first-frame logs.
