//! The Kaze benchmark app.

use kaze::{App, Ctx, Json, Next, Path, Response};
use crate::{Message, Payload, User, HELLO};

async fn plaintext(_ctx: Ctx) -> &'static str {
    HELLO
}

async fn json(ctx: Ctx) -> Response {
    ctx.json(&Message { message: HELLO })
}

async fn user(ctx: Ctx, Path(id): Path<u64>) -> Response {
    ctx.json(&User { id, name: "Ada" })
}

async fn echo(_ctx: Ctx, Json(payload): Json<Payload>) -> Json<Payload> {
    Json(payload)
}

async fn passthrough(ctx: Ctx, next: Next) -> Response {
    next.run(ctx).await
}

pub fn app() -> App {
    let mut app = App::new();
    app.get("/plaintext", plaintext)
        .get("/json", json)
        .get("/users/:id", user)
        .post("/echo", echo)
        .get("/mw/hello", plaintext);
    for _ in 0..5 {
        app.use_at("/mw/*", passthrough);
    }
    app
}
