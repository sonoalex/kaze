# CLAUDE.md

Guidance for AI agents working on Kaze, a Hono-inspired web micro-framework for Rust built on `hyper` 1.x and `tokio`. The README covers usage; this file covers how the code is put together and the rules it depends on.

## Workspace

| Crate | Path | Role |
|---|---|---|
| `kaze-web` | `crates/kaze-web` | The framework. Package `kaze-web` (the `kaze` name is taken on crates.io), lib name `kaze`, so code uses `kaze::` and workspace deps use `kaze = { ..., package = "kaze-web" }`. **Must not depend on any database** (no `sqlx`). |
| `kaze-testdb` | `crates/kaze-testdb` | Throwaway PostgreSQL database per test (`TestDb::run`) + `Fixture` trait. |
| `users-api` | `examples/users-api` | Example DDD / hexagonal app (lib + bin) with migrations and E2E tests. |
| `kaze-benchmarks` | `benchmarks` | Benchmarks against axum and Hono. **Its own workspace** (`exclude`d from the root), so axum/criterion never enter Kaze's `Cargo.lock`. Not bound by the 1.85 MSRV. Run with `./benchmarks/bench.sh`. |

Shared versions live in `[workspace.dependencies]` and `[workspace.package]` in the root `Cargo.toml`.

## Core modules (`crates/kaze-web/src`)

| File | Responsibility |
|---|---|
| `app.rs` | `App` builder, `compile()` → `CompiledApp`, hyper server loop, `dispatch()`, `not_found` / `on_error`. |
| `router.rs` | `Router` (builder: `Vec<Route>`) and `CompiledRouter` (`matchit` tree + per-path method table). |
| `middleware.rs` | `Next` chain runner, `MiddlewareEntry` (middleware + optional `PathPattern` for `use_at`). |
| `extract.rs` | `FromCtx` trait, extractors (`Path`, `Json`, `Inject`, `Scoped`), `Handler` trait + macro impls. |
| `path_de.rs` | Private serde `Deserializer` behind `Path<T>` (single value / tuple by position / struct by name). |
| `context.rs` | `Ctx` (request parts, buffered body, params, DI scopes), `Response` alias, response helpers (`*_response` free functions, `ctx.html/empty/respond`), `IntoResponse` for `StatusCode`, `String`, `&'static str`, `Html<T>` and `(StatusCode, R)`. |
| `body.rs` | `Body` newtype over `UnsyncBoxBody<Bytes, BoxError>`; `from_stream`, `From<String/Bytes/...>`. |
| `static_files.rs` | Private. `serve_static` backend: path sanitizing, symlink containment, content types, `ETag`/304, chunked file streaming. |
| `streaming.rs` | `StreamWriter`, `SseWriter`, `Event`, `StreamClosed`; channel-backed streaming bodies. |
| `di.rs` | `Container` (TypeId-keyed), `Dependency` descriptor used for startup validation. |
| `module.rs` | `Module` trait (`prefix()` + `configure(&mut App)`). |
| `testing.rs` | In-memory `TestClient` / `TestRequest` / `TestResponse`. |

## Two phases: build, then serve

### Build phase (mutable `App`)
- `app.get/post/...` wraps the handler into `HandlerFn` and records `handler.dependencies()`, i.e. the `Inject<T>` types it needs.
- `use_middleware` / `use_at` push `MiddlewareEntry { pattern, mw }`.
- `mount(prefix, sub_app)` / `import(module)`:
  - prefix every child route's segments;
  - prepend the child's group middleware to each child route;
  - prefix `use_at` patterns too (`MiddlewareEntry::prefixed`), so nested modules work;
  - merge the child's DI container, which **panics on overlap**.

### `App::compile()`, the only place that validates (fail fast, by panicking)
1. Global middleware entries are resolved into `MiddlewareFn`s. Scoped ones become a wrapper that checks `PathPattern::matches(ctx.path())` per request.
2. `Router::compile` panics if any route's dependencies are missing from the container. It lists all of them in one message.
3. It inserts every path into `matchit` and panics on a conflict (e.g. `/users/:id` vs `/users/:user_id`) or on a duplicate method+path.
4. Each route's chain is precomputed once: `Arc<[MiddlewareFn]>` = global ++ group/scoped.
5. The `not_found` handler's dependencies are validated too. Defaults are installed for `not_found` (plain 404) and `on_error` (plain 500).

`serve`, `serve_with_shutdown` and `TestClient::new` all go through `compile()`, so tests catch configuration errors.

### Serve phase (immutable `Arc<AppState>`)
```
TCP accept (errors are logged, never fatal)
 └─ hyper_util auto::Builder (HTTP/1 + HTTP/2, 30 s header read timeout), watched by GracefulShutdown
     └─ handle_incoming: Limited body (max_body_size → 413), 30 s body timeout (→ 408)
         └─ dispatch:
             CompiledRouter::match_route
               - trims trailing '/', matchit lookup
               - HEAD falls back to GET; params are percent-decoded, kept in pattern order
               → Found | MethodNotAllowed (405 + Allow) | NotFound (custom or default; global middleware still runs)
             Ctx::new(parts, body, params, app DI)
             catch_unwind(async { Next::new(chain, handler).run(ctx) })
               - panic → on_error(&ErrorInfo) → if that panics too, plain 500
```
`CompiledApp::handle` is the in-memory entry point used by `TestClient`. It enforces the body limit itself and strips the body of HEAD responses (hyper does that on the real server).

## Rules the design depends on

- **Static routes beat dynamic routes** (matchit semantics). This intentionally differs from Hono's registration order. Do not reintroduce order-dependent matching.
- **Extractors are synchronous**: `FromCtx::from_ctx(&Ctx)`. They run inside `Handler::call` before the handler future is created, and still inside `catch_unwind`, because `dispatch` wraps everything in a lazy async block. A handler takes `Ctx` first plus at most 4 extractors (`impl_handler!` arities T1..T4).
- **`Inject<T>` vs `Scoped<T>`**:
  - `Inject<T>` must be registered on the app and is validated at startup. A per-request `ctx.set` may still override it.
  - `Scoped<T>` is for values that only middleware sets per request. It is not validated.
  - Both resolve the request scope first, then the app container.
- **The DI key is `TypeId::of::<Arc<T>>()`**, so `Arc<dyn Port>` and `Arc<Concrete>` are distinct keys. Use `provide_arc::<dyn Port>(...)` for ports.
- **Duplicate registration panics**; `override_arc` is the explicit escape hatch. Request scope (`Ctx::set` → `Container::set`) overwrites silently by design.
- **Missing-dependency details never reach the client**: a generic 500 goes out and the type name is logged with `tracing::error!`.
- **Streaming**:
  - `spawn_stream` uses an `mpsc::channel(16)` and a spawned task, so a stream needs a Tokio runtime.
  - When the client drops the body, `write` returns `Err(StreamClosed)`, and stream errors that are not `StreamClosed` are logged.
  - Never add a `Connection` header: it is illegal over HTTP/2.
- **Static file security** (`static_files.rs`), each rule covered by a test in `tests/responses.rs`:
  - the root is canonicalized when the app is built, and a missing root panics;
  - the path is sanitized **after** the router percent-decodes it, rejecting `..`, dotfiles and backslashes;
  - the final path is canonicalized again, and anything outside the root is a 404;
  - every rejection is a plain 404, never a 403, so outsiders cannot probe which files exist.
- **`serve_static` registers `GET prefix` and `GET prefix/*path`.** matchit ranks a catch-all below every other route, so `serve_static("/", dir)` coexists with API routes.
- **`Response = http::Response<kaze::Body>`**. Build responses with `ctx.*` helpers, `json_response` or `plain_response`, not with `Full<Bytes>` directly.
- **`kaze` must stay database-agnostic.** DB helpers go in `kaze-testdb` or the example.
- **`TestClient` lives in the core crate on purpose.** If it moved to a separate crate that `kaze` dev-depends on, the tests would end up with two incompatible copies of `kaze`'s types.

## Example app (`examples/users-api`)

Layered as hexagonal architecture inside `src/modules/users/`:
- `domain.rs`: entities, `UserError`, ports (`UserRepository`, `AuditRepository`, `UnitOfWork`, `UnitOfWorkFactory`). No framework imports.
- `application.rs`: `UserService` use cases, unit-tested with in-memory mocks.
- `infrastructure.rs`: sqlx adapters (`PgUnitOfWork` wraps a `Transaction`), `impl IntoResponse for UserError`, HTTP handlers.
- `mod.rs`: `UsersModule` wires ports to adapters and registers routes.

Migrations live in `examples/users-api/migrations`; `sqlx::migrate!` paths are relative to that crate.

## Commands

```bash
cargo test -p kaze-web                   # core only, no database needed
cargo test --workspace                   # needs PostgreSQL (TEST_DATABASE_ADMIN_URL)
cargo fmt --all && cargo clippy --workspace --all-targets
cargo run -p kaze-web --example hello    # minimal demo on :3000
docker compose up --build                # example app + PostgreSQL, hot reload
docker compose exec app cargo test       # full suite inside Docker
```

`TEST_DATABASE_ADMIN_URL` defaults to `postgres://postgres:postgres@localhost:5432/postgres`. It must be able to `CREATE DATABASE`, and query params such as `?sslmode=...` are supported.

## Conventions

- **MSRV is Rust 1.85** (`rust-version` in the workspace, `rust:1.85-slim` in `Dockerfile.dev`). When updating `Cargo.lock`, resolve with `CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS=fallback` so dependencies stay 1.85-compatible.
- Code, comments, docs and user-facing messages are written in **English**.
- **Log with `tracing`**, never `println!`/`eprintln!` in library code. The crate has `#![warn(missing_docs)]`, so every public item needs a doc comment (CI fails on warnings).
- Before committing, `cargo fmt --all --check`, clippy with **zero warnings**, and the full test suite must all pass.
- Every core bug fix gets a regression test in `crates/kaze-web/tests/regressions.rs`. Hono-parity features are tested in `crates/kaze-web/tests/hono_features.rs`, and response helpers / static files in `crates/kaze-web/tests/responses.rs`.
- Startup panics start with `Kaze:` or `Kaze DI:` and tell the user how to fix the problem. Tests match on these substrings via `#[should_panic(expected = ...)]`, so update both together.
- Commit messages: imperative subject line, **no `Co-Authored-By` trailers**.
