//! The same app in axum.

use axum::extract::{Path, Request};
use axum::middleware::{from_fn, Next};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use crate::{Message, Payload, User, HELLO};

async fn plaintext() -> &'static str {
    HELLO
}

async fn json() -> Json<Message> {
    Json(Message { message: HELLO })
}

async fn user(Path(id): Path<u64>) -> Json<User> {
    Json(User { id, name: "Ada" })
}

async fn echo(Json(payload): Json<Payload>) -> Json<Payload> {
    Json(payload)
}

async fn passthrough(req: Request, next: Next) -> Response {
    next.run(req).await
}

pub fn app() -> Router {
    let mut mw = Router::new().route("/mw/hello", get(plaintext));
    for _ in 0..5 {
        mw = mw.route_layer(from_fn(passthrough));
    }
    Router::new()
        .route("/plaintext", get(plaintext))
        .route("/json", get(json))
        .route("/users/{id}", get(user))
        .route("/echo", post(echo))
        .merge(mw)
}
