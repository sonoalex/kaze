# Benchmarks

Measures Kaze against [axum](https://github.com/tokio-rs/axum) (the reference Rust framework on the same hyper/tokio stack) and [Hono](https://hono.dev) on Bun (the framework Kaze is modelled on). Latest results: [`results/RESULTS.md`](results/RESULTS.md).

```bash
./benchmarks/bench.sh            # everything, about 10 minutes
./benchmarks/bench.sh micro      # in-process only
./benchmarks/bench.sh load       # HTTP load only
DURATION=30s CONNECTIONS=128 ./benchmarks/bench.sh load
```

Only Docker is needed. Everything runs inside the `kaze-bench` image (Rust, [oha](https://github.com/hatoo/oha), Bun, jq).

## What is measured

All three frameworks serve the same app (`src/apps/`, `hono/server.ts`):

| Scenario | Request | Exercises |
|---|---|---|
| `plaintext` | `GET /plaintext` | routing and response building |
| `json` | `GET /json` | JSON serialization |
| `path_param` | `GET /users/42` | path parameter extraction and decoding |
| `json_echo` | `POST /echo` (≈100 B JSON) | body reading, JSON parsing and serialization |
| `5_middlewares` | `GET /mw/hello` | five pass-through middlewares |

There are two kinds of measurement:

- **In-process (`benches/dispatch.rs`, criterion).** Requests go straight into `CompiledApp::handle` (Kaze) and `Router::oneshot` (axum), with no sockets. It isolates the framework's own cost and is the best signal for regressions inside Kaze. Hono is not included because it runs in another language and runtime.
- **HTTP load (`load.sh`, oha).** Real TCP over loopback, with keep-alive. The server and the load generator are pinned to separate cores with `taskset`. Rust servers run with 4 Tokio worker threads and again with 1, so they can be compared fairly with Bun, which is single-threaded.

## Reading the results

- The numbers depend on the machine. Compare frameworks within one run, not across machines.
- On Docker Desktop / OrbStack the servers run inside a Linux VM, so absolute numbers are lower than on bare-metal Linux.
- Loopback load tests at this scale partly measure the kernel and the load generator, so the gaps between Rust frameworks are smaller than in-process numbers suggest.
- A short run varies by a few percent from one run to the next. Treat differences under ~5% as noise.
- Bun is pinned to a single core, but it also runs helper threads (garbage collector, JIT) that then compete for that same core. Under sustained load this costs Bun more than it costs the Rust servers, so its numbers here are a lower bound, not Bun's best case.
