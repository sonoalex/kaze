//! Minimal example: `cargo run -p kaze-web --example hello`
//!
//! curl localhost:3000/
//! curl localhost:3000/hello/Ada
//! curl -X POST -H 'x-api-key: secret' -H 'content-type: application/json' -d '{"a":2,"b":3}' localhost:3000/api/sum
//! curl -N localhost:3000/ticks

use kaze::{App, Ctx, Event, Json, Next, Path, Response};
use serde::Deserialize;
use std::time::{Duration, Instant};

async fn index(ctx: Ctx) -> Response {
    ctx.text("Hello from Kaze 🍃")
}

async fn hello(ctx: Ctx, Path(name): Path<String>) -> Response {
    ctx.json(&serde_json::json!({ "message": format!("Hello, {name}") }))
}

#[derive(Deserialize)]
struct Sum {
    a: i64,
    b: i64,
}

async fn sum(ctx: Ctx, Json(body): Json<Sum>) -> Response {
    ctx.json(&serde_json::json!({ "result": body.a + body.b }))
}

async fn ticks(ctx: Ctx) -> Response {
    ctx.stream_sse(|s| async move {
        for i in 1..=5 {
            s.write(Event::new().event("tick").data(i.to_string()))
                .await?;
            s.sleep(Duration::from_secs(1)).await;
        }
        Ok(())
    })
}

async fn logger(ctx: Ctx, next: Next) -> Response {
    let start = Instant::now();
    let (method, path) = (ctx.method().clone(), ctx.path().to_string());
    let res = next.run(ctx).await;
    tracing::info!(
        "{method} {path} -> {} ({:?})",
        res.status(),
        start.elapsed()
    );
    res
}

async fn api_key(ctx: Ctx, next: Next) -> Response {
    match ctx.header("x-api-key") {
        Some("secret") => next.run(ctx).await,
        _ => ctx.status_text(http::StatusCode::UNAUTHORIZED, "Unauthorized"),
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Kaze logs through `tracing`; RUST_LOG overrides the default level (e.g. RUST_LOG=kaze=debug).
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let mut app = App::new();
    app.use_middleware(logger)
        .use_at("/api/*", api_key)
        .get("/", index)
        .get("/hello/:name", hello)
        .post("/api/sum", sum)
        .get("/ticks", ticks);

    app.serve(([127, 0, 0, 1], 3000)).await
}
