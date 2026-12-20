use kaze::{App, Ctx, Next, Response};
use sqlx::postgres::PgPoolOptions;
use std::time::Instant;
use users_api::modules::users::UsersModule;

async fn logger_mw(ctx: Ctx, next: Next) -> Response {
    let start = Instant::now();
    let method = ctx.method().clone();
    let path = ctx.path().to_string();

    let res = next.run(ctx).await;
    tracing::info!(
        "{} {} -> {} ({:?})",
        method,
        path,
        res.status(),
        start.elapsed()
    );
    res
}

async fn health(ctx: Ctx) -> Response {
    ctx.json(&serde_json::json!({ "status": "ok" }))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Kaze logs through `tracing`; RUST_LOG overrides the default level (e.g. RUST_LOG=kaze=debug).
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let database_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:5432/kaze".into());

    let pool = PgPoolOptions::new()
        .max_connections(10)
        .connect(&database_url)
        .await?;

    sqlx::migrate!("./migrations").run(&pool).await?;

    let mut app = App::new();
    app.use_middleware(logger_mw)
        .get("/health", health)
        .import(UsersModule::new(pool.clone()));

    app.serve(([0, 0, 0, 0], 3000)).await
}
