#!/usr/bin/env python3
"""Measure the release build of splinter-shell on this machine.

    run-memory.py run --machine laptop --shell <shell>
    run-memory.py summarize ../blitz-spike/metrics/runs/laptop/bs06-1mon

`run` brings the shell up on the live desktop and runs:
  steady   20 min at 5 s samples -> median PSS over the last 10 min

collect-metrics.py does the sampling. It adds up DRM memory over every fd, so clients
with several fds are counted several times. This script therefore also writes
drm_clients.csv, with each DRM client counted once; use that for GPU memory. The same
file records the process's swap: swapped pages leave PSS, so a run with swap reads low.
"""

from __future__ import annotations

import argparse
import csv
import hashlib
import json
import re
import shlex
import statistics
import subprocess
import sys
import threading
import time
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
COLLECTOR = Path(__file__).with_name("collect-metrics.py")
BACKENDS = ("gpu", "cpu")
FIRST_FRAME = re.compile(r"first frame presented in ([\d.]+) ms \((\w+)")
DRM_FIELDS = ["elapsed_s", "clients", "vram_kib", "gtt_kib", "cpu_kib", "swap_kib"]
# Ignore the launch itself when looking for the animation peak.
WARMUP_S = 5


def output_of(*command: str) -> str:
    try:
        return subprocess.run(
            command, cwd=REPO, capture_output=True, text=True, check=True
        ).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return "unknown"


def drm_clients(pid: int) -> dict[str, int]:
    """DRM memory of `pid`, counting each (device, client) once."""
    clients: dict[tuple[str, str], dict[str, str]] = {}
    try:
        entries = list(Path(f"/proc/{pid}/fdinfo").iterdir())
    except OSError:
        entries = []
    for entry in entries:
        try:
            lines = entry.read_text().splitlines()
        except OSError:
            continue
        info = dict(line.split(":", 1) for line in lines if ":" in line)
        if "drm-client-id" in info:
            key = (info.get("drm-pdev", "").strip(), info["drm-client-id"].strip())
            clients[key] = info
    totals = {"clients": len(clients)}
    for region in ("vram", "gtt", "cpu"):
        # amdgpu reports "<n> KiB".
        totals[f"{region}_kib"] = sum(
            int(info.get(f"drm-memory-{region}", "0").split()[0])
            for info in clients.values()
        )
    return totals


def swap_kib(pid: int) -> int:
    try:
        status = Path(f"/proc/{pid}/status").read_text()
    except OSError:
        return 0
    m = re.search(r"VmSwap:\s*(\d+)", status)
    return int(m[1]) if m else 0


def sample_drm(out: Path, interval: float, stop: threading.Event) -> None:
    meta = out / "meta.txt"
    started = time.monotonic()
    pid = None
    while pid is None:
        if stop.wait(0.1):
            return
        if meta.exists() and (m := re.match(r"root_pid=(\d+)\n", meta.read_text())):
            pid = int(m[1])
    with (out / "drm_clients.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=DRM_FIELDS)
        writer.writeheader()
        while Path(f"/proc/{pid}").exists():
            elapsed = f"{time.monotonic() - started:.3f}"
            row = {"elapsed_s": elapsed, **drm_clients(pid), "swap_kib": swap_kib(pid)}
            writer.writerow(row)
            f.flush()
            if stop.wait(interval):
                return


def collect(out: Path, command: list[str], duration: float, interval: float) -> None:
    out.mkdir(parents=True)  # never mix two runs
    print(f"== {out.name}: {duration:.0f} s", flush=True)
    stop = threading.Event()
    sidecar = threading.Thread(target=sample_drm, args=(out, interval, stop))
    sidecar.start()
    started = time.monotonic()
    try:
        subprocess.run(
            [sys.executable, str(COLLECTOR), "--out-dir", str(out)]
            + ["--interval", str(interval), "--duration", str(duration)]
            + ["--command", shlex.join(command)],
            check=True,
            stdout=subprocess.DEVNULL,
        )
    finally:
        stop.set()
        sidecar.join()
    if time.monotonic() - started < duration:
        sys.exit(f"{out.name}: the binary exited early, see {out / 'splinter-shell.log'}")


def startup(command: list[str], launches: int) -> list[dict[str, float]]:
    """First-frame times per surface, for a few launches."""
    results = []
    for _ in range(launches):
        proc = subprocess.Popen(command, stderr=subprocess.PIPE, text=True)
        watchdog = threading.Timer(15, proc.kill)
        watchdog.start()
        frames: dict[str, float] = {}
        assert proc.stderr
        for line in proc.stderr:
            if m := FIRST_FRAME.search(line):
                frames.setdefault(m[2].lower(), float(m[1]))
            if len(frames) == 2:  # bar and OSD
                break
        watchdog.cancel()
        proc.terminate()
        proc.wait()
        if len(frames) != 2:
            sys.exit(f"startup: expected a bar and an OSD frame, got {frames}")
        results.append(frames)
        time.sleep(1)
    return results


def column(path: Path, name: str, since: float) -> list[int]:
    with path.open() as f:
        return [int(r[name]) for r in csv.DictReader(f) if float(r["elapsed_s"]) >= since]


def summarize(root: Path) -> str:
    rows = [
        "| Backend | Steady PSS | OSD peak PSS | Steady VRAM | Steady GTT | OSD peak VRAM+GTT | First frame: bar / OSD |",
        "| --- | --- | --- | --- | --- | --- | --- |",
    ]

    def mib(kib: float) -> str:
        return f"{kib / 1024:.1f} MiB"

    warnings = []
    for backend in BACKENDS:
        steady, osd = root / f"{backend}-steady", root / f"{backend}-osd"
        times_path = root / f"{backend}-startup.json"
        if not steady.exists():
            continue
        with (steady / "samples.csv").open() as f:
            half = float(list(csv.DictReader(f))[-1]["elapsed_s"]) / 2
        median = lambda file, name: statistics.median(column(steady / file, name, half))
        pss = column(steady / "samples.csv", "pss_kib", WARMUP_S)
        if max(pss) > 1.1 * min(pss):
            warnings.append(
                f"WARNING: {backend}-steady PSS ranged {mib(min(pss))} to {mib(max(pss))}; "
                "check for swapping before using its median."
            )
        if osd.exists():
            osd_peak_pss = mib(max(column(osd / "samples.csv", "pss_kib", WARMUP_S)))
            gpu_peak = mib(
                max(
                    map(
                        sum,
                        zip(
                            column(osd / "drm_clients.csv", "vram_kib", WARMUP_S),
                            column(osd / "drm_clients.csv", "gtt_kib", WARMUP_S),
                        ),
                    )
                )
            )
        else:
            osd_peak_pss = "—"
            gpu_peak = "—"
        if times_path.exists():
            times = json.loads(times_path.read_text())
            first = " / ".join(
                f"{statistics.median(t[view] for t in times):.0f} ms" for view in ("bar", "osd")
            )
        else:
            first = "—"
        cells = [
            f"Vello {backend.upper()}",
            mib(median("samples.csv", "pss_kib")),
            osd_peak_pss,
            mib(median("drm_clients.csv", "vram_kib")),
            mib(median("drm_clients.csv", "gtt_kib")),
            gpu_peak,
            first,
        ]
        rows.append(f"| {' | '.join(cells)} |")
    return "\n".join([*rows, *([""] if warnings else []), *warnings])


def machine_info(binary: Path) -> dict[str, object]:
    cpu = re.search(r"model name\s*: (.*)", Path("/proc/cpuinfo").read_text())
    ram = re.search(r"MemTotal:\s*(\d+)", Path("/proc/meminfo").read_text())
    try:
        monitors = [
            f"{m['name']} {m['width']}x{m['height']}@{m['refreshRate']:.0f} scale {m['scale']}"
            for m in json.loads(output_of("hyprctl", "monitors", "-j"))
        ]
    except json.JSONDecodeError:
        monitors = []
    return {
        "cpu": cpu[1] if cpu else "unknown",
        "ram_mib": int(ram[1]) // 1024 if ram else 0,
        "kernel": output_of("uname", "-r"),
        "mesa": output_of("pacman", "-Q", "mesa", "vulkan-radeon"),
        "monitors": monitors,
        "commit": output_of("git", "rev-parse", "HEAD"),
        "modified": output_of("git", "status", "--short", "--untracked-files=no"),
        "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="action", required=True)
    run = commands.add_parser("run")
    run.add_argument("--machine", required=True, help="Directory under metrics/runs/")
    run.add_argument("--shell", required=True, help="Shell dir, shell.toml path, or app_id")
    run.add_argument("--runs-dir", type=Path, default=REPO / "metrics/runs")
    run.add_argument("--binary", type=Path, default=REPO / "target/release/splinter-shell")
    run.add_argument("--steady", type=float, default=1200, help="Seconds")
    run.add_argument(
        "--backend",
        choices=BACKENDS,
        default="cpu",
        help="Renderer label for the run directory (configured in shell.toml; default cpu)",
    )
    run.add_argument("--suffix", default="", help="Appended to the run directory name")
    run.add_argument("--launches", type=int, default=0, help="Startup launches to time (0 to skip)")
    show = commands.add_parser("summarize")
    show.add_argument("root", type=Path)
    args = parser.parse_args()

    if args.action == "summarize":
        print(summarize(args.root))
        return

    info = machine_info(args.binary)
    monitors = len(info["monitors"])
    if not monitors:
        sys.exit("hyprctl reports no monitors")
    root = args.runs_dir / args.machine / f"memory-{monitors}mon{args.suffix}"
    root.mkdir(parents=True)
    (root / "machine.json").write_text(json.dumps(info, indent=2) + "\n")
    command = [str(args.binary.resolve()), args.shell]
    collect(root / f"{args.backend}-steady", command, args.steady, 5)
    if args.launches > 0:
        times = startup(command, args.launches)
        (root / f"{args.backend}-startup.json").write_text(json.dumps(times, indent=2) + "\n")
    print(summarize(root))


if __name__ == "__main__":
    main()
