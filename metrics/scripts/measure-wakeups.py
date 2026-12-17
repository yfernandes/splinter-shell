#!/usr/bin/env python3
"""CPU time and wakeups of the release build of splinter-shell at idle.

    measure-wakeups.py --shell <shell> --out metrics/runs/laptop/wakeups-2mon

Brings the shell up on the live desktop, settles first, then reads counters at the
start and end of one window:
  cpu_pct      user + system time of the process, 100% = one core
  wakeups_s    voluntary context switches of all threads per second (each is a sleep, so
               about one wakeup)
  preempted_s  involuntary context switches per second
GPU memory counts each DRM client once. The compositor's own work is not included.
"""

import argparse
import importlib.util
import json
import os
import subprocess
import time
from pathlib import Path

spec = importlib.util.spec_from_file_location("run_memory", Path(__file__).with_name("run-memory.py"))
run_memory = importlib.util.module_from_spec(spec)
spec.loader.exec_module(run_memory)


def counters(pid: int) -> dict[str, float]:
    fields = Path(f"/proc/{pid}/stat").read_text().rpartition(")")[2].split()
    total = {"cpu_s": (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")}
    total |= {"voluntary": 0, "nonvoluntary": 0}
    for status in Path(f"/proc/{pid}/task").glob("*/status"):
        for line in status.read_text().splitlines():
            key, _, value = line.partition("_ctxt_switches:")
            if value:
                total[key] += int(value)
    return total


def measure(binary: Path, shell: str, settle: float, window: float) -> dict[str, float]:
    proc = subprocess.Popen([binary, shell], stderr=subprocess.DEVNULL)
    try:
        time.sleep(settle)
        before, start = counters(proc.pid), time.monotonic()
        time.sleep(window)
        after, elapsed = counters(proc.pid), time.monotonic() - start
        drm = run_memory.drm_clients(proc.pid)
        assert proc.poll() is None
    finally:
        proc.terminate()
        proc.wait()
    return {
        "window_s": round(elapsed, 1),
        "cpu_pct": round(100 * (after["cpu_s"] - before["cpu_s"]) / elapsed, 3),
        "wakeups_s": round((after["voluntary"] - before["voluntary"]) / elapsed, 2),
        "preempted_s": round((after["nonvoluntary"] - before["nonvoluntary"]) / elapsed, 2),
        "drm_clients": drm["clients"],
        "gpu_mib": round((drm["vram_kib"] + drm["gtt_kib"]) / 1024, 1),
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--shell", required=True, help="Shell dir, shell.toml path, or app_id")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--binary", type=Path, default=run_memory.REPO / "target/release/splinter-shell")
    parser.add_argument("--label", default="idle", help="Case label in wakeups.json")
    parser.add_argument("--settle", type=float, default=15, help="Seconds")
    parser.add_argument("--window", type=float, default=120, help="Seconds")
    args = parser.parse_args()
    args.out.mkdir(parents=True)  # never mix two runs
    results = {
        "machine": run_memory.machine_info(args.binary),
        "cases": {
            args.label: measure(args.binary, args.shell, args.settle, args.window),
        },
    }
    print(args.label, results["cases"][args.label], flush=True)
    (args.out / "wakeups.json").write_text(json.dumps(results, indent=2) + "\n")


if __name__ == "__main__":
    main()
