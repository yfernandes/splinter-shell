#!/usr/bin/env python3
from __future__ import annotations

import argparse
import csv
import json
import os
import shlex
import shutil
import signal
import subprocess
import time
from pathlib import Path


def mib(kib: int) -> float:
    return kib / 1024.0


def bytes_to_kib(value: int) -> int:
    return value // 1024


def metric_to_kib(metric: object) -> int:
    if not isinstance(metric, dict):
        return 0
    try:
        value = float(metric.get("value", 0))
    except (TypeError, ValueError):
        return 0
    unit = str(metric.get("unit", "")).lower()
    if unit in ("kib", "kb"):
        return int(value)
    if unit in ("mib", "mb"):
        return int(value * 1024)
    if unit in ("gib", "gb"):
        return int(value * 1024 * 1024)
    if unit in ("b", "byte", "bytes"):
        return int(value / 1024)
    return int(value)


def sample_amdgpu_top() -> tuple[dict[int, dict[str, int]], dict[str, int]]:
    if shutil.which("amdgpu_top") is None:
        return {}, {}
    try:
        result = subprocess.run(
            ["amdgpu_top", "--process", "--json", "-n", "1", "-s", "1000ms"],
            check=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            timeout=4,
        )
        data = json.loads(result.stdout)
    except (OSError, subprocess.SubprocessError, json.JSONDecodeError):
        return {}, {}

    by_pid: dict[int, dict[str, int]] = {}
    global_totals = {
        "amdgpu_global_vram_usage_kib": 0,
        "amdgpu_global_gtt_usage_kib": 0,
        "amdgpu_global_vram_total_kib": 0,
        "amdgpu_global_gtt_total_kib": 0,
    }

    for device in data.get("devices", []):
        if not isinstance(device, dict):
            continue

        vram = device.get("VRAM", {})
        if isinstance(vram, dict):
            global_totals["amdgpu_global_vram_usage_kib"] += metric_to_kib(
                vram.get("Total VRAM Usage")
            )
            global_totals["amdgpu_global_gtt_usage_kib"] += metric_to_kib(
                vram.get("Total GTT Usage")
            )
            global_totals["amdgpu_global_vram_total_kib"] += metric_to_kib(
                vram.get("Total VRAM")
            )
            global_totals["amdgpu_global_gtt_total_kib"] += metric_to_kib(
                vram.get("Total GTT")
            )

        fdinfo = device.get("fdinfo", {})
        if not isinstance(fdinfo, dict):
            continue
        for pid_raw, entry in fdinfo.items():
            try:
                pid = int(pid_raw)
            except ValueError:
                continue
            if not isinstance(entry, dict):
                continue
            usage_outer = entry.get("usage", {})
            if not isinstance(usage_outer, dict):
                continue
            usage = usage_outer.get("usage", usage_outer)
            if not isinstance(usage, dict):
                continue
            vram_kib = metric_to_kib(usage.get("VRAM"))
            gtt_kib = metric_to_kib(usage.get("GTT"))
            by_pid[pid] = {
                "amdgpu_vram_kib": vram_kib,
                "amdgpu_gtt_kib": gtt_kib,
                "amdgpu_total_kib": vram_kib + gtt_kib,
            }

    return by_pid, global_totals


def read_keyed_kib(path: Path, keys: tuple[str, ...]) -> dict[str, int]:
    out = {key: 0 for key in keys}
    try:
        with path.open("r", encoding="utf-8", errors="replace") as f:
            for line in f:
                parts = line.split()
                if len(parts) >= 2:
                    key = parts[0].rstrip(":")
                    if key in out:
                        out[key] = int(parts[1])
    except OSError:
        pass
    return out


def read_proc_status(pid: int) -> dict[str, int | str]:
    out: dict[str, int | str] = {
        "name": "?",
        "ppid": 0,
        "vmrss_kib": 0,
        "vmsize_kib": 0,
        "threads": 0,
    }
    try:
        with Path(f"/proc/{pid}/status").open(
            "r", encoding="utf-8", errors="replace"
        ) as f:
            for line in f:
                parts = line.split()
                if not parts:
                    continue
                key = parts[0].rstrip(":")
                if key == "Name" and len(parts) >= 2:
                    out["name"] = parts[1]
                elif key == "PPid" and len(parts) >= 2:
                    out["ppid"] = int(parts[1])
                elif key == "VmRSS" and len(parts) >= 2:
                    out["vmrss_kib"] = int(parts[1])
                elif key == "VmSize" and len(parts) >= 2:
                    out["vmsize_kib"] = int(parts[1])
                elif key == "Threads" and len(parts) >= 2:
                    out["threads"] = int(parts[1])
    except OSError:
        pass
    return out


def read_smaps_rollup(pid: int) -> dict[str, int]:
    keys = (
        "Rss",
        "Pss",
        "Pss_Dirty",
        "Private_Clean",
        "Private_Dirty",
        "Shared_Clean",
        "Shared_Dirty",
    )
    values = read_keyed_kib(Path(f"/proc/{pid}/smaps_rollup"), keys)
    values["Private"] = values["Private_Clean"] + values["Private_Dirty"]
    values["Shared"] = values["Shared_Clean"] + values["Shared_Dirty"]
    return values


def read_fd_count(pid: int) -> int:
    try:
        return len(list(Path(f"/proc/{pid}/fd").iterdir()))
    except OSError:
        return 0


def parse_drm_fdinfo_value(raw: str) -> int:
    parts = raw.strip().split()
    if not parts:
        return 0
    try:
        value = int(parts[0])
    except ValueError:
        return 0
    unit = parts[1].lower() if len(parts) > 1 else ""
    if unit in ("kib", "kb"):
        return value * 1024
    if unit in ("mib", "mb"):
        return value * 1024 * 1024
    if unit in ("gib", "gb"):
        return value * 1024 * 1024 * 1024
    return value


def read_drm_fdinfo(pid: int) -> dict[str, int]:
    totals = {
        "drm_vram_kib": 0,
        "drm_gtt_kib": 0,
        "drm_cpu_kib": 0,
        "drm_total_kib": 0,
        "drm_fds": 0,
    }
    fdinfo = Path(f"/proc/{pid}/fdinfo")
    try:
        entries = list(fdinfo.iterdir())
    except OSError:
        return totals

    for entry in entries:
        saw_drm = False
        try:
            with entry.open("r", encoding="utf-8", errors="replace") as f:
                for line in f:
                    if ":" not in line:
                        continue
                    key, raw = line.split(":", 1)
                    if key == "drm-memory-vram":
                        totals["drm_vram_kib"] += bytes_to_kib(
                            parse_drm_fdinfo_value(raw)
                        )
                        saw_drm = True
                    elif key == "drm-memory-gtt":
                        totals["drm_gtt_kib"] += bytes_to_kib(
                            parse_drm_fdinfo_value(raw)
                        )
                        saw_drm = True
                    elif key == "drm-memory-cpu":
                        totals["drm_cpu_kib"] += bytes_to_kib(
                            parse_drm_fdinfo_value(raw)
                        )
                        saw_drm = True
        except OSError:
            continue
        if saw_drm:
            totals["drm_fds"] += 1

    totals["drm_total_kib"] = (
        totals["drm_vram_kib"] + totals["drm_gtt_kib"] + totals["drm_cpu_kib"]
    )
    return totals


def read_proc_ticks(pid: int) -> int:
    try:
        text = Path(f"/proc/{pid}/stat").read_text(encoding="utf-8", errors="replace")
        close = text.rfind(")")
        fields = text[close + 2 :].split()
        # After comm/state, utime is field 14 and stime field 15 in proc(5).
        return int(fields[11]) + int(fields[12])
    except (OSError, ValueError, IndexError):
        return 0


def snapshot_process(
    pid: int, amdgpu: dict[str, int] | None = None
) -> dict[str, int | str]:
    status = read_proc_status(pid)
    smaps = read_smaps_rollup(pid)
    drm = read_drm_fdinfo(pid)
    amdgpu = amdgpu or {}
    return {
        "pid": pid,
        "ppid": int(status["ppid"]),
        "name": str(status["name"]),
        "vmrss_kib": int(status["vmrss_kib"]),
        "vmsize_kib": int(status["vmsize_kib"]),
        "threads": int(status["threads"]),
        "fd_count": read_fd_count(pid),
        "cpu_ticks": read_proc_ticks(pid),
        "rss_kib": smaps["Rss"],
        "pss_kib": smaps["Pss"],
        "pss_dirty_kib": smaps["Pss_Dirty"],
        "private_kib": smaps["Private"],
        "shared_kib": smaps["Shared"],
        **drm,
        "amdgpu_vram_kib": amdgpu.get("amdgpu_vram_kib", 0),
        "amdgpu_gtt_kib": amdgpu.get("amdgpu_gtt_kib", 0),
        "amdgpu_total_kib": amdgpu.get("amdgpu_total_kib", 0),
    }


def children_map() -> dict[int, list[int]]:
    mapping: dict[int, list[int]] = {}
    for proc in Path("/proc").iterdir():
        if not proc.name.isdigit():
            continue
        pid = int(proc.name)
        status = read_proc_status(pid)
        ppid = int(status["ppid"])
        mapping.setdefault(ppid, []).append(pid)
    return mapping


def process_tree(root_pid: int) -> list[int]:
    mapping = children_map()
    out: list[int] = []
    queue = [root_pid]
    seen = set()
    while queue:
        pid = queue.pop(0)
        if pid in seen:
            continue
        seen.add(pid)
        if Path(f"/proc/{pid}").exists():
            out.append(pid)
            queue.extend(mapping.get(pid, []))
    return out


def write_meta(
    path: Path, args: argparse.Namespace, root_pid: int, command: list[str]
) -> None:
    with path.open("w", encoding="utf-8") as f:
        f.write(f"root_pid={root_pid}\n")
        f.write(f"command={' '.join(command)}\n")
        f.write(f"interval={args.interval}\n")
        f.write(f"started_at={time.strftime('%Y-%m-%dT%H:%M:%S%z')}\n")


def main() -> int:
    repo = Path(__file__).resolve().parents[2]
    default_out = Path("/tmp/splinter-metrics") / time.strftime("%Y%m%d-%H%M%S")

    parser = argparse.ArgumentParser(
        description="Collect splinter-shell process, RAM, and DRM GPU memory metrics."
    )
    parser.add_argument("--out-dir", default=str(default_out))
    parser.add_argument(
        "--interval", type=float, default=float(os.environ.get("INTERVAL", "1"))
    )
    parser.add_argument(
        "--duration",
        type=float,
        default=0,
        help="Seconds to run; 0 means until Ctrl-C.",
    )
    parser.add_argument("--show-logs", action="store_true")
    parser.add_argument(
        "--command",
        required=True,
        help="Shell-quoted command to run and sample (e.g. 'target/release/splinter-shell <shell>').",
    )
    args = parser.parse_args()

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    log_path = out_dir / "splinter-shell.log"
    log_file = None if args.show_logs else log_path.open("w", encoding="utf-8")
    command = shlex.split(args.command)
    proc = subprocess.Popen(
        command,
        cwd=repo,
        stdout=None if args.show_logs else log_file,
        stderr=None if args.show_logs else subprocess.STDOUT,
        text=True,
    )

    totals_path = out_dir / "samples.csv"
    processes_path = out_dir / "process_samples.csv"
    write_meta(out_dir / "meta.txt", args, proc.pid, command)

    totals_fields = [
        "sample",
        "timestamp_unix",
        "elapsed_s",
        "root_pid",
        "process_count",
        "rss_kib",
        "pss_kib",
        "pss_dirty_kib",
        "private_kib",
        "shared_kib",
        "vmrss_kib",
        "vmsize_kib",
        "drm_vram_kib",
        "drm_gtt_kib",
        "drm_cpu_kib",
        "drm_total_kib",
        "amdgpu_vram_kib",
        "amdgpu_gtt_kib",
        "amdgpu_total_kib",
        "amdgpu_global_vram_usage_kib",
        "amdgpu_global_gtt_usage_kib",
        "amdgpu_global_vram_total_kib",
        "amdgpu_global_gtt_total_kib",
        "threads",
        "fd_count",
        "cpu_ticks",
    ]
    process_fields = [
        "sample",
        "timestamp_unix",
        "elapsed_s",
        "pid",
        "ppid",
        "name",
        "rss_kib",
        "pss_kib",
        "private_kib",
        "shared_kib",
        "vmrss_kib",
        "vmsize_kib",
        "drm_vram_kib",
        "drm_gtt_kib",
        "drm_cpu_kib",
        "drm_total_kib",
        "drm_fds",
        "amdgpu_vram_kib",
        "amdgpu_gtt_kib",
        "amdgpu_total_kib",
        "threads",
        "fd_count",
        "cpu_ticks",
    ]

    start = time.time()
    sample = 0
    print(f"metrics_dir={out_dir}")
    print(f"root_pid={proc.pid}")
    print(f"logs={log_path if not args.show_logs else 'stdout'}")
    print(f"{'time':>8} {'pss':>8} {'gpu':>8} {'vram':>8} {'gtt':>8} {'procs':>5}")

    try:
        with totals_path.open(
            "w", newline="", encoding="utf-8"
        ) as totals_f, processes_path.open(
            "w", newline="", encoding="utf-8"
        ) as processes_f:
            totals_writer = csv.DictWriter(
                totals_f, fieldnames=totals_fields, extrasaction="ignore"
            )
            processes_writer = csv.DictWriter(
                processes_f, fieldnames=process_fields, extrasaction="ignore"
            )
            totals_writer.writeheader()
            processes_writer.writeheader()

            while proc.poll() is None:
                now = time.time()
                elapsed = now - start
                if args.duration > 0 and elapsed >= args.duration:
                    break

                pids = process_tree(proc.pid)
                amdgpu_by_pid, amdgpu_global = sample_amdgpu_top()
                processes = [
                    snapshot_process(pid, amdgpu_by_pid.get(pid)) for pid in pids
                ]
                total: dict[str, int | str] = {
                    "sample": sample,
                    "timestamp_unix": f"{now:.3f}",
                    "elapsed_s": f"{elapsed:.3f}",
                    "root_pid": proc.pid,
                    "process_count": len(processes),
                }
                for field in (
                    "rss_kib",
                    "pss_kib",
                    "pss_dirty_kib",
                    "private_kib",
                    "shared_kib",
                    "vmrss_kib",
                    "vmsize_kib",
                    "drm_vram_kib",
                    "drm_gtt_kib",
                    "drm_cpu_kib",
                    "drm_total_kib",
                    "amdgpu_vram_kib",
                    "amdgpu_gtt_kib",
                    "amdgpu_total_kib",
                    "threads",
                    "fd_count",
                    "cpu_ticks",
                ):
                    total[field] = sum(int(p[field]) for p in processes)
                total.update(amdgpu_global)

                totals_writer.writerow(total)
                for p in processes:
                    row = {
                        "sample": sample,
                        "timestamp_unix": f"{now:.3f}",
                        "elapsed_s": f"{elapsed:.3f}",
                        **p,
                    }
                    processes_writer.writerow(row)
                totals_f.flush()
                processes_f.flush()

                gpu_total_kib = int(total["amdgpu_total_kib"]) or int(
                    total["drm_total_kib"]
                )
                gpu_vram_kib = int(total["amdgpu_vram_kib"]) or int(
                    total["drm_vram_kib"]
                )
                gpu_gtt_kib = int(total["amdgpu_gtt_kib"]) or int(
                    total["drm_gtt_kib"]
                )
                print(
                    f"{time.strftime('%H:%M:%S'):>8} "
                    f"{mib(int(total['pss_kib'])):8.1f} "
                    f"{mib(gpu_total_kib):8.1f} "
                    f"{mib(gpu_vram_kib):8.1f} "
                    f"{mib(gpu_gtt_kib):8.1f} "
                    f"{len(processes):5d}"
                )
                sample += 1
                time.sleep(args.interval)
    except KeyboardInterrupt:
        pass
    finally:
        proc.send_signal(signal.SIGTERM)
        try:
            proc.wait(timeout=3)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
        if log_file is not None:
            log_file.close()

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
