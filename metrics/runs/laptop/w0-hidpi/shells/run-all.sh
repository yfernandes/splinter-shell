#!/usr/bin/env bash
set -u
REPO=/home/yago/Projects/personal/incubating/caelestia-zig/splinter-wt/w0-33
S=/tmp/claude-1000/s/541157340561/scratchpad/w033
OUT=$REPO/metrics/runs/laptop/w0-hidpi/raw
restore() { hyprctl eval 'hl.monitor({output="eDP-1", mode="1920x1200@60.003", position="0x0", scale=1})' >/dev/null; }
trap restore EXIT INT TERM
cd "$REPO"
for scale in 1 1.5 2; do
  hyprctl eval "hl.monitor({output=\"eDP-1\", mode=\"1920x1200@60.003\", position=\"0x0\", scale=$scale})"
  sleep 2
  hyprctl monitors | grep -E "scale:" | head -1
  for sc in drawer full separate; do for r in cpu gpu; do
    d=$OUT/scale-$scale/$sc-$r; mkdir -p "$d"
    SPLINTER_FRAME_STATS=1 python3 metrics/scripts/collect-metrics.py --out-dir "$d" --duration 20 \
      --command "target/release/splinter-shell $S/$sc-$r" >/dev/null
    grep -h "late" "$d/splinter-shell.log" | sed 's/.*surface{/{/' 
  done; done
done
restore
hyprctl monitors | grep -E "@|scale:"
