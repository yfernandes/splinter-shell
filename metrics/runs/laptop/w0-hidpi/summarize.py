#!/usr/bin/env python3
"""Summarise W0-33 runs: raw/scale-<s>/<scenario>-<renderer>/{samples.csv,splinter-shell.log} -> results.csv."""
import csv, re, statistics, sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
STAT = re.compile(r"surface\{name=(\w+)[^}]*\}: splinter_ui::surface: (\d+) frames, (\d+) late \(>25 ms\), "
                  r"p50/p95/max ms: interval ([\d.]+)/([\d.]+)/([\d.]+), js \S+, resolve \S+, paint \S+, work ([\d.]+)/([\d.]+)/([\d.]+)")
BUF = re.compile(r"surface\{name=(\w+)[^}]*\}: splinter_ui::surface: first frame after [\d.]+ ms, \S+ at scale \S+ \((\d+x\d+)\)")
# Timeline of the test bundle: idle 0-5 s, animate 5-15 s, idle after.
IDLE, ANIM = (2.5, 5.0), (6.0, 15.0)

def window(rows, key, span):
    vals = [int(r[key]) for r in rows if span[0] <= float(r["elapsed_s"]) <= span[1] and r[key]]
    return vals

rows_out = []
for run in sorted((HERE / "raw").glob("*/*")):
    scale = run.parent.name.replace("headless-4k-scale-", "4k@").removeprefix("scale-")
    scenario, renderer = run.name.rsplit("-", 1)
    samples = list(csv.DictReader((run / "samples.csv").open()))
    mib = lambda v: round(v / 1024, 1)
    pss_idle = window(samples, "pss_kib", IDLE)
    pss_anim = window(samples, "pss_kib", ANIM)
    # collect-metrics.py sums drm-memory-* over every DRM fd, but all fds here belong to one
    # DRM client (same drm-client-id), so divide by the fd count to get the client's memory.
    procs = list(csv.DictReader((run / "process_samples.csv").open()))
    for r in procs:
        r["gpu_kib"] = str(int(r["drm_total_kib"] or 0) // max(int(r["drm_fds"] or 0), 1))
    gpu_idle = window(procs, "gpu_kib", IDLE)
    gpu_anim = window(procs, "gpu_kib", ANIM)
    log = (run / "splinter-shell.log").read_text()
    stats = STAT.findall(log)
    buffers = dict(BUF.findall(log))
    if not stats:
        stats = [("-",) + ("",) * 8]
    for s in stats:
        rows_out.append({
            "scale": scale, "scenario": scenario, "renderer": renderer, "surface": s[0], "buffer_px": buffers.get(s[0], ""),
            "frames": s[1], "late": s[2], "interval_p50": s[3], "interval_p95": s[4], "interval_max": s[5],
            "work_p50": s[6], "work_p95": s[7], "work_max": s[8],
            "pss_idle_mib": mib(statistics.median(pss_idle)) if pss_idle else "",
            "pss_anim_max_mib": mib(max(pss_anim)) if pss_anim else "",
            "gpu_idle_mib": mib(statistics.median(gpu_idle)) if gpu_idle else "",
            "gpu_anim_max_mib": mib(max(gpu_anim)) if gpu_anim else "",
        })

with (HERE / "results.csv").open("w", newline="") as f:
    w = csv.DictWriter(f, fieldnames=list(rows_out[0]))
    w.writeheader(); w.writerows(rows_out)
cols = list(rows_out[0])
print("| " + " | ".join(cols) + " |"); print("|" + "---|" * len(cols))
for r in rows_out:
    print("| " + " | ".join(str(r[c]) for c in cols) + " |")
