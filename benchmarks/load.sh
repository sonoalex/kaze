#!/usr/bin/env bash
# HTTP load benchmark. Runs inside the kaze-bench container (see ./bench.sh).
#
# Server and load generator are pinned to separate CPU cores so they do not compete.
# Rust servers run twice: with 4 worker threads, and with 1 thread for a fair
# comparison against Bun, which is single-threaded.
set -euo pipefail

DURATION=${DURATION:-10s}
WARMUP=${WARMUP:-3s}
CONNECTIONS=${CONNECTIONS:-64}
SERVER_CORES=${SERVER_CORES:-0-3}
SERVER_CORE_SINGLE=${SERVER_CORE_SINGLE:-0}
CLIENT_CORES=${CLIENT_CORES:-4-7}
PORT=3000
URL="http://127.0.0.1:${PORT}"
TARGET=${CARGO_TARGET_DIR:-target}
OUT=results
ECHO_BODY='{"name":"kaze","tags":["fast","small","safe"],"count":42,"nested":{"ok":true,"ratio":0.5}}'

mkdir -p "$OUT/raw"
echo "==> Building servers (release)"
cargo build --release --quiet --bin kaze_server --bin axum_server
(cd hono && bun install --silent)

# name|cores|tokio workers|command
CONFIGS=(
  "kaze (4 threads)|$SERVER_CORES|4|$TARGET/release/kaze_server"
  "axum (4 threads)|$SERVER_CORES|4|$TARGET/release/axum_server"
  "kaze (1 thread)|$SERVER_CORE_SINGLE|1|$TARGET/release/kaze_server"
  "axum (1 thread)|$SERVER_CORE_SINGLE|1|$TARGET/release/axum_server"
  "hono on bun (1 thread)|$SERVER_CORE_SINGLE|1|bun run hono/server.ts"
)

# name|method|path|body
SCENARIOS=(
  "plaintext|GET|/plaintext|"
  "json|GET|/json|"
  "path_param|GET|/users/42|"
  "json_echo|POST|/echo|$ECHO_BODY"
  "5_middlewares|GET|/mw/hello|"
)

load() { # method path body seconds -> oha JSON on stdout
  local args=(-z "$4" -c "$CONNECTIONS" --no-tui --output-format json -m "$1")
  [[ -n "$3" ]] && args+=(-T application/json -d "$3")
  taskset -c "$CLIENT_CORES" oha "${args[@]}" "${URL}$2"
}

wait_ready() {
  for _ in $(seq 1 100); do
    curl -fs "${URL}/plaintext" >/dev/null 2>&1 && return 0
    sleep 0.1
  done
  echo "server did not start" >&2
  return 1
}

printf "server\tscenario\trps\tp50_ms\tp99_ms\tnon_2xx\n" > "$OUT/summary.tsv"

for config in "${CONFIGS[@]}"; do
  IFS='|' read -r name cores workers cmd <<< "$config"
  echo "==> $name"
  TOKIO_WORKER_THREADS=$workers PORT=$PORT taskset -c "$cores" $cmd >/dev/null 2>&1 &
  pid=$!
  wait_ready
  load GET /plaintext "" "$WARMUP" >/dev/null

  for scenario in "${SCENARIOS[@]}"; do
    IFS='|' read -r sname method path body <<< "$scenario"
    raw="$OUT/raw/$(echo "$name" | tr -c 'a-z0-9\n' '_')-$sname.json"
    load "$method" "$path" "$body" "$DURATION" > "$raw"
    jq -r --arg server "$name" --arg scenario "$sname" '
      [ $server, $scenario,
        (.summary.requestsPerSec | floor),
        (.latencyPercentiles.p50 * 1000 * 1000 | round / 1000),
        (.latencyPercentiles.p99 * 1000 * 1000 | round / 1000),
        ([.statusCodeDistribution | to_entries[] | select(.key | startswith("2") | not) | .value] | add // 0)
          + ([.errorDistribution // {} | to_entries[] | select(.key != "aborted due to deadline") | .value] | add // 0)
      ] | @tsv' "$raw" >> "$OUT/summary.tsv"
    printf "    %-14s %s\n" "$sname" "$(tail -1 "$OUT/summary.tsv" | cut -f3) req/s"
  done

  kill "$pid" && wait "$pid" 2>/dev/null || true
  sleep 1
done

echo "==> Done: $OUT/summary.tsv"
