#!/usr/bin/env bash
# Entry point inside the kaze-bench container. Usage: run.sh [all|load|micro]
set -euo pipefail
MODE=${1:-all}
mkdir -p results

if [[ "$MODE" == all || "$MODE" == micro ]]; then
  echo "==> In-process benchmarks (criterion)"
  cargo bench --quiet --bench dispatch 2>&1 | tee results/micro.txt | grep -E 'time:' || true
fi

if [[ "$MODE" == all || "$MODE" == load ]]; then
  ./load.sh
fi

./report.sh
