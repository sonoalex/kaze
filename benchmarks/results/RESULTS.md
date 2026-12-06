# Kaze benchmarks

Generated 2026-12-06 22:14 UTC with `benchmarks/bench.sh`.

| Environment | |
|---|---|
| CPU | Apple M1 (Docker: 8 CPUs) |
| Kernel | Linux 7.0.14-orbstack-00380-ga7e0a2dc9535 aarch64 |
| Rust | 1.100.1 |
| Bun | 1.4.5 |
| Kaze | 83982bf |
| axum / hono | 0.8.9 / 4.13.23 |
| oha | 1.17.0 |

## HTTP load

64 connections for 10s per scenario, after a 3s warm-up.
The server runs on cores 0-3 (or core 0 for 1-thread runs) and the load generator on cores 4-7.
"vs axum" compares against axum with the same number of threads.

### plaintext

| Server | req/s | p50 | p99 | vs axum |
|---|---:|---:|---:|---:|
| kaze (4 threads) | 390453 | 0.17 ms | 0.42 ms | -1.6% |
| axum (4 threads) | 396996 | 0.16 ms | 0.49 ms | - |
| kaze (1 thread) | 317540 | 0.20 ms | 0.34 ms | +4.7% |
| axum (1 thread) | 303141 | 0.20 ms | 0.67 ms | - |
| hono on bun (1 thread) | 263245 | 0.21 ms | 0.65 ms | -13.2% |

### json

| Server | req/s | p50 | p99 | vs axum |
|---|---:|---:|---:|---:|
| kaze (4 threads) | 337041 | 0.18 ms | 0.62 ms | -12.8% |
| axum (4 threads) | 386574 | 0.17 ms | 0.47 ms | - |
| kaze (1 thread) | 323347 | 0.06 ms | 6.04 ms | +9.4% |
| axum (1 thread) | 295545 | 0.05 ms | 9.05 ms | - |
| hono on bun (1 thread) | 83866 | 0.63 ms | 3.15 ms | -71.6% |

### path_param

| Server | req/s | p50 | p99 | vs axum |
|---|---:|---:|---:|---:|
| kaze (4 threads) | 330476 | 0.18 ms | 0.73 ms | -13.0% |
| axum (4 threads) | 379989 | 0.17 ms | 0.48 ms | - |
| kaze (1 thread) | 306649 | 0.20 ms | 0.44 ms | +6.7% |
| axum (1 thread) | 287364 | 0.22 ms | 0.58 ms | - |
| hono on bun (1 thread) | 70521 | 0.61 ms | 4.52 ms | -75.5% |

### json_echo

| Server | req/s | p50 | p99 | vs axum |
|---|---:|---:|---:|---:|
| kaze (4 threads) | 290809 | 0.13 ms | 2.11 ms | -9.5% |
| axum (4 threads) | 321376 | 0.17 ms | 0.59 ms | - |
| kaze (1 thread) | 244421 | 0.23 ms | 0.59 ms | +16.0% |
| axum (1 thread) | 210693 | 0.27 ms | 0.77 ms | - |
| hono on bun (1 thread) | 52554 | 0.74 ms | 6.42 ms | -75.1% |

### 5_middlewares

| Server | req/s | p50 | p99 | vs axum |
|---|---:|---:|---:|---:|
| kaze (4 threads) | 364390 | 0.18 ms | 0.45 ms | +14.0% |
| axum (4 threads) | 319606 | 0.18 ms | 0.51 ms | - |
| kaze (1 thread) | 248112 | 0.24 ms | 0.78 ms | +5.1% |
| axum (1 thread) | 236155 | 0.27 ms | 0.43 ms | - |
| hono on bun (1 thread) | 80775 | 0.56 ms | 3.56 ms | -65.8% |

## In-process dispatch (criterion)

Time per request with no network: build the request, dispatch it, read the body. Lower is better.

| Scenario | kaze | axum | kaze vs axum |
|---|---:|---:|---:|
| plaintext | 563.98 ns | 532.95 ns | +5.8% |
| json | 568.58 ns | 619.15 ns | -8.2% |
| path_param | 697.89 ns | 801.65 ns | -12.9% |
| json_echo | 936.13 ns | 1.4487 µs | -35.4% |
| 5_middlewares | 779.01 ns | 1.7042 µs | -54.3% |
