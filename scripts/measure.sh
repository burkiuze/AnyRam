#!/usr/bin/env bash
# Measure the CLI sampler's own cost on Linux: 3 runs x 60 s of
# `anyram monitor --record --interval 2s`; prints CPU (% of one core over
# the last 60 s), resident memory and database size per run.
# Usage: scripts/measure.sh [path/to/anyram]   (build with --release first)
set -euo pipefail
BIN=${1:-target/release/anyram}
command -v bc >/dev/null || { echo "needs bc"; exit 1; }
[[ -r /proc/self/stat ]] || { echo "Linux only"; exit 1; }
TCK=$(getconf CLK_TCK)
for run in 1 2 3; do
  D=$(mktemp -d)
  ANYRAM_DATA_DIR=$D ANYRAM_CONFIG_DIR=$D "$BIN" monitor --record --interval 2s >/dev/null 2>&1 &
  PID=$!
  sleep 5
  A=$(awk '{print $14+$15}' /proc/$PID/stat)
  sleep 60
  B=$(awk '{print $14+$15}' /proc/$PID/stat)
  RSS=$(awk '/VmRSS/{print $2}' /proc/$PID/status)
  HWM=$(awk '/VmHWM/{print $2}' /proc/$PID/status)
  kill -INT $PID; wait $PID || true
  DB=$(du -cb "$D"/history.db* | tail -1 | cut -f1)
  echo "run=$run cpu_core_pct=$(echo "scale=3; ($B-$A)*100/$TCK/60" | bc) rss_kib=$RSS peak_rss_kib=$HWM db_bytes=$DB"
  rm -rf "$D"
done
