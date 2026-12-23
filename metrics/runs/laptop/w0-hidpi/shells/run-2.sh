#!/usr/bin/env bash
set -u
REPO=/home/yago/Projects/personal/incubating/caelestia-zig/splinter-wt/w0-33
S=/tmp/claude-1000/s/541157340561/scratchpad/w033
OUT=$REPO/metrics/runs/laptop/w0-hidpi/raw
restore() { hyprctl eval 'hl.monitor({output="eDP-1", mode="1920x1200@60.003", position="0x0", scale=1})' >/dev/null; hyprctl output remove W033H >/dev/null 2>&1; }
trap restore EXIT INT TERM
cd "$REPO"
run() { local d=$1 shell=$2; rm -rf "$d"; mkdir -p "$d"
  SPLINTER_FRAME_STATS=1 python3 metrics/scripts/collect-metrics.py --out-dir "$d" --duration 20 --command "target/release/splinter-shell $S/$shell" >/dev/null
  grep -h "late" "$d/splinter-shell.log" | sed 's/.*surface{/{/'; grep -c WARN "$d/splinter-shell.log"; }
for scale in 1 1.5 2; do
  hyprctl eval "hl.monitor({output=\"eDP-1\", mode=\"1920x1200@60.003\", position=\"0x0\", scale=$scale})"; sleep 2
  for r in cpu gpu; do run $OUT/scale-$scale/separate-$r separate-$r; done
done
restore; sleep 1
hyprctl output create headless W033H; sleep 1
hyprctl eval 'hl.monitor({output="W033H", mode="3840x2400@60", position="6000x0", scale=2})'; sleep 2
hyprctl monitors | grep -A12 W033H | grep -E "W033H|@|scale"
for sc in drawer full separate; do for r in cpu gpu; do run $OUT/headless-4k-scale-2/$sc-$r $sc-$r-hl; done; done
restore; sleep 1
hyprctl monitors | grep -E "Monitor|@|scale:"
