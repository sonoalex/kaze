#!/usr/bin/env bash
# Runs the benchmarks in Docker and writes benchmarks/results/RESULTS.md.
#
#   ./benchmarks/bench.sh            # everything (about 10 minutes)
#   ./benchmarks/bench.sh load       # HTTP load only
#   ./benchmarks/bench.sh micro      # in-process criterion benchmarks only
#   DURATION=30s CONNECTIONS=128 ./benchmarks/bench.sh load
set -euo pipefail
cd "$(dirname "$0")"

docker build -q -t kaze-bench . >/dev/null
KAZE_REV=$(git -C .. rev-parse --short HEAD 2>/dev/null || echo unknown)
HOST_CPU=$( (sysctl -n machdep.cpu.brand_string 2>/dev/null || grep -m1 'model name' /proc/cpuinfo | cut -d: -f2) | xargs)

docker run --rm \
  -v "$(cd .. && pwd)":/app \
  -v kaze-bench-registry:/usr/local/cargo/registry \
  -v kaze-bench-target:/target \
  -e CARGO_TARGET_DIR=/target \
  -e HOST_CPU="$HOST_CPU" \
  -e KAZE_REV="$KAZE_REV" \
  -e DURATION -e WARMUP -e CONNECTIONS \
  -e SERVER_CORES -e SERVER_CORE_SINGLE -e CLIENT_CORES \
  kaze-bench ./run.sh "${1:-all}"
