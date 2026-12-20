<div align="center">

# 🍃 Kaze

**A Rust web micro-framework with the ergonomics of Hono and the structure of a hexagonal architecture.**

[![CI](https://github.com/sonoalex/kaze/actions/workflows/ci.yml/badge.svg)](https://github.com/sonoalex/kaze/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)
[![Rust 1.85+](https://img.shields.io/badge/rust-1.85%2B-orange.svg)](https://www.rust-lang.org)
[![Status: experimental](https://img.shields.io/badge/status-experimental-yellow.svg)](#project-status)

</div>

---

*Kaze* (風) means "wind" in Japanese, just as *Hono* (炎) means "flame". Kaze takes Hono's small, context-centric API and onion-style middleware. It builds them on top of `hyper` and `tokio`, and adds the checks Rust can run before your app serves its first request.

```rust
use kaze::{App, Ctx, Path, Response};

async fn hello(ctx: Ctx, Path(name): Path<String>) -> Response {
    ctx.json(&serde_json::json!({ "message": format!("Hello, {name}") }))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = App::new();
    app.get("/hello/:name", hello);
    app.serve(([127, 0, 0, 1], 3000)).await
}
```

## Features

- **Hono-style API**: `ctx.json()`, `ctx.text()`, `(ctx, next)` middleware, route groups and `use_at("/api/*", mw)`.
- **Typed extractors**: `Path<T>`, `Json<T>`, `Inject<T>` and `Scoped<T>`. Parsing errors become a 400 with no extra code.
- **Fast, predictable routing** built on [`matchit`](https://github.com/ibraheemdev/matchit):
  - static routes always win over dynamic ones;
  - path parameters are percent-decoded;
  - a wrong method gets a 405 with an `Allow` header;
  - HEAD works automatically wherever GET does.
- **Responses the easy way**: `ctx.html()`, `ctx.empty(204)`, `ctx.respond(status, type, body)`. Handlers can also just return `StatusCode`, `String`, `Json(v)`, `Html(v)` or `(StatusCode, R)`.
- **Static files**: `app.serve_static("/assets", "./public")`, with streaming, `ETag`/304 and protection against path traversal, dotfiles and symlinks.
- **Streaming and Server-Sent Events**: `ctx.stream`, `ctx.stream_text` and `ctx.stream_sse`. A stream notices when the client disconnects.
- **Type-based dependency injection**, with support for `Arc<dyn Trait>` (ports and adapters) and self-contained modules.
- **Fail at startup, not in production**: conflicting routes, missing dependencies and duplicate registrations stop the app while it compiles its routes.
- **Hardened server**:
  - HTTP/1 and HTTP/2;
  - a body size limit (413) and timeouts for headers and body;
  - a panic in a handler becomes a 500;
  - graceful shutdown on SIGTERM.
- **First-class testing**: an in-memory `TestClient` and, with `kaze-testdb`, a throwaway PostgreSQL database for each test.

## Quick start

Kaze will be published on crates.io as **`kaze-web`** (the `kaze` name is taken). The library is still imported as `kaze`, so the code looks the same: `use kaze::{App, Ctx};`. Until the first release, use it from this repository:

```toml
[dependencies]
kaze-web = { path = "../kaze/crates/kaze-web" }
tokio = { version = "1", features = ["full"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
```

To run the bundled example:

```bash
cargo run -p kaze-web --example hello
curl localhost:3000/hello/Ada
curl -N localhost:3000/ticks          # Server-Sent Events
```

## Guide

### Routes and extractors

A handler always takes `Ctx` first, followed by up to four extractors:

```rust
#[derive(Deserialize)]
struct NewUser { name: String }

async fn create(ctx: Ctx, Inject(svc): Inject<UserService>, Json(body): Json<NewUser>) -> Response {
    ctx.status_json(StatusCode::CREATED, &svc.create(body.name).await)
}

app.get("/users/:id", get_user)               // Path<i64>
   .get("/orgs/:org/users/:id", get_member)   // Path<(String, i64)> or Path<MyStruct>
   .post("/users", create)
   .patch("/users/:id", update)
   .delete("/users/:id", remove);
```

A handler can return `Result<Response, E>` when `E: IntoResponse`. That way, domain errors are mapped to HTTP in a single place.

### Responses

Build them on the context:

```rust
ctx.json(&value)                               // application/json
ctx.text("hello")                              // text/plain
ctx.html("<h1>Hi</h1>")                        // text/html
ctx.empty(StatusCode::NO_CONTENT)              // no body
ctx.respond(StatusCode::OK, "text/css", CSS)   // any content type
```

Or return anything that implements `IntoResponse`:

```rust
async fn create(ctx: Ctx, Json(body): Json<NewUser>) -> Result<(StatusCode, Json<User>), AppError> {
    Ok((StatusCode::CREATED, Json(service.create(body).await?)))
}

async fn delete(ctx: Ctx, Path(id): Path<i64>) -> Result<StatusCode, AppError> {
    service.delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}
```

### Static files

```rust
app.serve_static("/assets", "./public");   // /assets/css/app.css -> ./public/css/app.css
app.serve_static("/", "./dist");           // a whole site; your API routes still take priority
```

Responses are streamed with the right `Content-Type`, a `Content-Length` and an `ETag`, so browsers get cheap 304s. Directories serve their `index.html`. Paths containing `..`, dotfiles such as `.env` or `.git`, and symlinks that point outside the directory all get a 404. A missing directory stops the app at startup.

### Middleware

```rust
async fn auth(mut ctx: Ctx, next: Next) -> Response {
    match ctx.header("authorization").and_then(verify) {
        Some(user) => { ctx.set(user); next.run(ctx).await }
        None => ctx.status_text(StatusCode::UNAUTHORIZED, "Unauthorized"),
    }
}

async fn me(ctx: Ctx, Scoped(user): Scoped<User>) -> Response { ctx.json(&*user) }

app.use_middleware(logger)        // every request
   .use_at("/api/*", auth)        // only /api and everything below it
   .get("/api/me", me);
```

### Modules and dependency injection

```rust
pub struct UsersModule { pool: PgPool }

impl Module for UsersModule {
    fn prefix(&self) -> &str { "/api/v1/users" }

    fn configure(&self, app: &mut App) {
        let repo: Arc<dyn UserRepository> = Arc::new(PgUserRepository::new(self.pool.clone()));
        app.provide_arc(repo)
           .provide(UserService::new())
           .get("/:id", get_user)
           .post("/", create_user);
    }
}

app.import(UsersModule { pool });
```

[`examples/users-api`](examples/users-api) contains a complete bounded context: domain, application and infrastructure layers, a Unit of Work over PostgreSQL, unit tests with mocks, and end-to-end tests.

### Streaming and Server-Sent Events

```rust
async fn ticks(ctx: Ctx) -> Response {
    ctx.stream_sse(|s| async move {
        for i in 0.. {
            s.write(Event::new().event("tick").data(i.to_string())).await?; // Err once the client leaves
            s.sleep(Duration::from_secs(1)).await;
        }
        Ok(())
    })
}
```

### 404s and errors

```rust
app.not_found(|ctx: Ctx| async move {
       ctx.status_json(StatusCode::NOT_FOUND, &json!({ "error": "not found" }))
   })
   .on_error(|info| json_response(StatusCode::INTERNAL_SERVER_ERROR, &json!({ "error": "internal" })));
```

### Server configuration

```rust
app.max_body_size(10 * 1024 * 1024);              // default: 2 MiB
app.serve(([0, 0, 0, 0], 3000)).await?;           // stops on Ctrl+C / SIGTERM
app.serve_with_shutdown(addr, my_signal).await?;  // or on your own signal
```

### Logging

Kaze logs through [`tracing`](https://docs.rs/tracing): server start and shutdown, accept errors, caught panics and missing dependencies. Nothing is printed until you install a subscriber, for example with `tracing-subscriber`:

```rust
tracing_subscriber::fmt()
    .with_env_filter(
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
    )
    .init();
```

Then `RUST_LOG=kaze=debug` also shows connection errors, such as clients that disconnect mid-request.

### Testing

```rust
#[tokio::test]
async fn hello_works() {
    let mut app = App::new();
    app.get("/hello/:name", hello);

    let res = TestClient::new(app).get("/hello/Ada").send().await;
    assert_eq!(res.status(), StatusCode::OK);
}
```

With [`kaze-testdb`](crates/kaze-testdb), each test gets its own migrated database. The database is dropped when the test finishes, even if the test fails:

```rust
static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

#[tokio::test]
async fn creates_user() {
    TestDb::run(&MIGRATOR, |pool| async move {
        let mut app = App::new();
        app.import(UsersModule::new(pool.clone()));
        let res = TestClient::new(app).post("/api/v1/users").json(&new_user).send().await;
        assert_eq!(res.status(), StatusCode::CREATED);
    })
    .await;
}
```

## Startup guarantees

`App::compile()` (and therefore `serve` and `TestClient::new`) stops the app if:

- two routes are duplicates or conflict, such as `/users/:id` and `/users/:user_id`;
- a handler uses `Inject<T>` but `T` was never registered with `provide` or `provide_arc`;
- two modules register the same type. If that is intentional, use `override_arc`;
- a `serve_static` directory does not exist.

## Coming from Hono

| Hono | Kaze |
|---|---|
| `app.get('/users/:id', (c) => c.json(...))` | `app.get("/users/:id", handler)` with `ctx.json(&...)` |
| `c.req.param('id')` | `ctx.param("id")` or the `Path<i64>` extractor |
| `app.use(mw)` / `app.use('/api/*', mw)` | `app.use_middleware(mw)` / `app.use_at("/api/*", mw)` |
| `app.route('/v1', sub)` | `app.mount("/v1", sub)` or `app.import(Module)` |
| `c.set('user', u)` / `c.get('user')` | `ctx.set(u)` and the `Scoped<User>` extractor |
| `app.notFound(h)` / `app.onError(h)` | `app.not_found(h)` / `app.on_error(\|info\| ...)` |
| `stream`, `streamText`, `streamSSE` | `ctx.stream`, `ctx.stream_text`, `ctx.stream_sse` |
| `c.html(...)` / `c.body(data, status, headers)` | `ctx.html(...)` / `ctx.respond(status, content_type, body)` |
| `serveStatic({ root: './public' })` | `app.serve_static("/", "./public")` |
| `app.request('/path')` | `TestClient::new(app).get("/path").send().await` |

**One deliberate difference:** Hono evaluates routes in registration order. In Kaze, a static route (`/users/me`) always wins over a dynamic one (`/users/:id`), and conflicting routes stop the app at startup.

## Performance

Kaze is benchmarked against [axum](https://github.com/tokio-rs/axum), which runs on the same hyper/tokio stack, and against Hono on Bun. Time per request inside the framework, with no network (Apple M1, lower is better):

| Scenario | Kaze | axum | Kaze vs axum |
|---|---:|---:|---:|
| `GET` plain text | 564 ns | 533 ns | +6% |
| `GET` JSON | 569 ns | 619 ns | −8% |
| `GET /users/:id` (path param) | 698 ns | 802 ns | −13% |
| `POST` JSON echo | 936 ns | 1,449 ns | −35% |
| 5 middlewares | 779 ns | 1,704 ns | −54% |

Over real HTTP, Kaze and axum handle similar loads, roughly 290k–390k requests per second each on 4 threads. Full results, the HTTP load numbers, and how to reproduce them: [`benchmarks/`](benchmarks/README.md).

## Repository layout

```
crates/kaze-web      Core: router, middleware, DI, extractors, streaming and TestClient
crates/kaze-testdb   Throwaway PostgreSQL databases per test, and the Fixture trait
examples/users-api   Example DDD / hexagonal app backed by PostgreSQL
benchmarks           Benchmarks against axum and Hono (separate workspace)
```

`kaze` itself does not depend on any database. Only `kaze-testdb` and the example use `sqlx`.

## Development

You need Rust 1.85 or newer, or just Docker.

```bash
# Example app with hot reload + PostgreSQL
docker compose up --build

# All tests (unit, regression, and end-to-end with throwaway databases)
docker compose exec app cargo test

# Core only (no PostgreSQL needed)
cargo test -p kaze-web
```

The end-to-end tests read `TEST_DATABASE_ADMIN_URL`: the URL of a PostgreSQL user that can create and drop databases. It defaults to `postgres://postgres:postgres@localhost:5432/postgres`.

## Project status

Kaze is **experimental** (`0.1`). The API may change between minor versions until `1.0`.

**Roadmap**

- [ ] `tower::Service` compatibility, to reuse `tower-http` middleware (CORS, compression, tracing)
- [ ] A validating extractor, `Valid<Json<T>>`, in the spirit of `zValidator`
- [ ] Async extractors
- [ ] WebSockets
- [x] `tracing` instead of `println!`
- [ ] Publish to crates.io

## Contributing

Contributions are welcome: bug reports, docs, examples, benchmarks and code. Issues labelled [`good first issue`](https://github.com/sonoalex/kaze/labels/good%20first%20issue) are a good place to start. For larger changes, please open an issue first to discuss the approach.

Read [CONTRIBUTING.md](CONTRIBUTING.md) for the development setup and the checks a pull request must pass. This project follows a [code of conduct](CODE_OF_CONDUCT.md), and security issues should be reported privately as described in [SECURITY.md](SECURITY.md).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in Kaze by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
