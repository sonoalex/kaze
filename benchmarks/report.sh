#!/usr/bin/env bash
# Builds results/RESULTS.md from results/summary.tsv (load) and results/micro.txt (criterion).
set -euo pipefail
OUT=results
REPORT="$OUT/RESULTS.md"

{
  echo "# Kaze benchmarks"
  echo
  echo "Generated $(date -u +'%Y-%m-%d %H:%M UTC') with \`benchmarks/bench.sh\`."
  echo
  echo "| Environment | |"
  echo "|---|---|"
  echo "| CPU | ${HOST_CPU:-unknown} (Docker: $(nproc) CPUs) |"
  echo "| Kernel | $(uname -sr) $(uname -m) |"
  echo "| Rust | $(rustc --version | cut -d' ' -f2) |"
  echo "| Bun | $(bun --version) |"
  echo "| Kaze | ${KAZE_REV:-unknown} |"
  echo "| axum / hono | $(grep -A1 'name = "axum"' Cargo.lock | grep version | cut -d'"' -f2) / $(jq -r .version hono/node_modules/hono/package.json 2>/dev/null || echo '?') |"
  echo "| oha | $(oha --version | cut -d' ' -f2) |"

  if [[ -f "$OUT/summary.tsv" ]]; then
    echo
    echo "## HTTP load"
    echo
    echo "${CONNECTIONS:-64} connections for ${DURATION:-10s} per scenario, after a ${WARMUP:-3s} warm-up."
    echo "The server runs on cores ${SERVER_CORES:-0-3} (or core ${SERVER_CORE_SINGLE:-0} for 1-thread runs) and the load generator on cores ${CLIENT_CORES:-4-7}."
    echo "\"vs axum\" compares against axum with the same number of threads."
    awk -F'\t' '
      NR == 1 { next }
      {
        key = $2 SUBSEP $1
        rps[key] = $3; p50[key] = $4; p99[key] = $5; bad[key] = $6
        if (!($2 in seen)) { seen[$2] = 1; order[++n] = $2 }
        if (!(($1) in sseen)) { sseen[$1] = 1; servers[++m] = $1 }
      }
      END {
        for (i = 1; i <= n; i++) {
          s = order[i]
          printf "\n### %s\n\n| Server | req/s | p50 | p99 | vs axum |\n|---|---:|---:|---:|---:|\n", s
          for (j = 1; j <= m; j++) {
            srv = servers[j]; key = s SUBSEP srv
            if (!(key in rps)) continue
            ref = (srv ~ /4 threads/) ? "axum (4 threads)" : "axum (1 thread)"
            base = rps[s SUBSEP ref]
            rel = (srv ~ /^axum/ || base == 0) ? "-" : sprintf("%+.1f%%", (rps[key] / base - 1) * 100)
            warn = (bad[key] > 0) ? sprintf(" (%d non-2xx!)", bad[key]) : ""
            printf "| %s | %\047d%s | %.2f ms | %.2f ms | %s |\n", srv, rps[key], warn, p50[key], p99[key], rel
          }
        }
      }' "$OUT/summary.tsv"
  fi

  if [[ -f "$OUT/micro.txt" ]]; then
    echo
    echo "## In-process dispatch (criterion)"
    echo
    echo "Time per request with no network: build the request, dispatch it, read the body. Lower is better."
    echo
    echo "| Scenario | kaze | axum | kaze vs axum |"
    echo "|---|---:|---:|---:|"
    # Criterion line: "<group>/<fw>  time:   [low est high]" (sometimes wrapped onto the next line).
    tr '\n' ' ' < "$OUT/micro.txt" \
      | grep -oE '[a-z0-9_]+/(kaze|axum)[[:space:]]+time:[[:space:]]+\[[^]]+\]' \
      | awk '
        function ns(v, u) { return u == "ns" ? v : u == "µs" ? v * 1e3 : u == "ms" ? v * 1e6 : v * 1e9 }
        {
          split($1, id, "/"); est = ns($5, $6)
          t[id[1], id[2]] = est; label[id[1], id[2]] = $5 " " $6
          if (!(id[1] in seen)) { seen[id[1]] = 1; order[++n] = id[1] }
        }
        END {
          for (i = 1; i <= n; i++) {
            g = order[i]
            printf "| %s | %s | %s | %+.1f%% |\n", g, label[g, "kaze"], label[g, "axum"], (t[g, "kaze"] / t[g, "axum"] - 1) * 100
          }
        }'
  fi
} > "$REPORT"

echo "==> Report: benchmarks/$REPORT"
