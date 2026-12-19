//! Regression tests for the HTTP core (no database needed).

use http::StatusCode;
use kaze::testing::TestClient;
use kaze::{App, Ctx, Json, Path, Response};
use serde::Deserialize;

async fn echo(ctx: Ctx, Path(v): Path<String>) -> Response {
    ctx.text(v)
}
async fn me(ctx: Ctx) -> Response {
    ctx.text("me")
}
async fn by_id(ctx: Ctx, Path(id): Path<i64>) -> Response {
    ctx.text(id.to_string())
}
async fn tuple(ctx: Ctx, Path((org, user)): Path<(String, i64)>) -> Response {
    ctx.text(format!("{org}/{user}"))
}
#[derive(Deserialize)]
struct OrgUser {
    user: i64,
    org: String,
}
async fn by_struct(ctx: Ctx, Path(p): Path<OrgUser>) -> Response {
    ctx.text(format!("{}/{}", p.org, p.user))
}
async fn panics(_ctx: Ctx) -> Response {
    panic!("boom")
}
async fn json_len(ctx: Ctx, Json(v): Json<serde_json::Value>) -> Response {
    ctx.text(v.to_string().len().to_string())
}

#[tokio::test]
async fn path_with_one_param_but_route_has_two_is_rejected_not_random() {
    let mut app = App::new();
    app.get("/orgs/:org/users/:user", echo);
    let c = TestClient::new(app);
    let res = c.get("/orgs/acme/users/bob").send().await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn path_tuple_is_by_order_and_struct_is_by_name() {
    let mut app = App::new();
    app.get("/a/:org/users/:user", tuple)
        .get("/b/:org/users/:user", by_struct);
    let c = TestClient::new(app);
    assert_eq!(
        c.get("/a/acme/users/42").send().await.text().await,
        "acme/42"
    );
    assert_eq!(
        c.get("/b/acme/users/42").send().await.text().await,
        "acme/42"
    );
}

#[tokio::test]
async fn path_param_with_wrong_type_is_400() {
    let mut app = App::new();
    app.get("/users/:id", by_id);
    let c = TestClient::new(app);
    assert_eq!(
        c.get("/users/abc").send().await.status(),
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn static_route_wins_over_param_route_regardless_of_order() {
    let mut app = App::new();
    app.get("/users/:id", by_id).get("/users/me", me);
    let c = TestClient::new(app);
    assert_eq!(c.get("/users/me").send().await.text().await, "me");
    assert_eq!(c.get("/users/7").send().await.text().await, "7");
}

#[tokio::test]
async fn trailing_slash_is_tolerated() {
    let mut app = App::new();
    app.get("/users/me", me);
    let c = TestClient::new(app);
    assert_eq!(c.get("/users/me/").send().await.status(), StatusCode::OK);
}

#[tokio::test]
async fn wrong_method_returns_405_with_allow_header() {
    let mut app = App::new();
    app.get("/users/me", me).post("/users/me", me);
    let c = TestClient::new(app);
    let res = c.delete("/users/me").send().await;
    assert_eq!(res.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(res.header("allow").as_deref(), Some("GET, POST, HEAD"));
    assert_eq!(c.get("/nope").send().await.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn path_params_are_percent_decoded() {
    let mut app = App::new();
    app.get("/tags/:t", echo);
    let c = TestClient::new(app);
    assert_eq!(
        c.get("/tags/caf%C3%A9%20bar").send().await.text().await,
        "café bar"
    );
}

#[tokio::test]
async fn panic_in_handler_becomes_500() {
    let mut app = App::new();
    app.get("/p", panics);
    let c = TestClient::new(app);
    assert_eq!(
        c.get("/p").send().await.status(),
        StatusCode::INTERNAL_SERVER_ERROR
    );
}

#[tokio::test]
async fn body_over_limit_is_413() {
    let mut app = App::new();
    app.max_body_size(16).post("/j", json_len);
    let c = TestClient::new(app);
    let big = serde_json::json!({ "x": "a".repeat(100) });
    assert_eq!(
        c.post("/j").json(&big).send().await.status(),
        StatusCode::PAYLOAD_TOO_LARGE
    );
    assert_eq!(c.post("/j").json(&1).send().await.status(), StatusCode::OK);
}

#[test]
#[should_panic(expected = "duplicate route")]
fn duplicate_route_fails_at_startup() {
    let mut app = App::new();
    app.get("/a", me).get("/a/", me);
    let _ = app.compile();
}

#[test]
#[should_panic(expected = "conflicts")]
fn conflicting_param_names_fail_at_startup() {
    let mut app = App::new();
    app.get("/users/:id", by_id)
        .delete("/users/:user_id", by_id);
    let _ = app.compile();
}

/// Exercises the real TCP server: body size limit and graceful shutdown.
#[tokio::test]
async fn real_server_rejects_big_body_and_shuts_down_gracefully() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let mut app = App::new();
    app.max_body_size(16).post("/j", json_len);
    let server = tokio::spawn(async move {
        app.serve_with_shutdown(([127, 0, 0, 1], port), async {
            let _ = rx.await;
        })
        .await
        .map_err(|e| e.to_string())
    });

    let mut stream = loop {
        match tokio::net::TcpStream::connect(("127.0.0.1", port)).await {
            Ok(s) => break s,
            Err(_) => tokio::task::yield_now().await,
        }
    };
    let body = "x".repeat(1000);
    let req = format!(
        "POST /j HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut out = String::new();
    stream.read_to_string(&mut out).await.unwrap();
    assert!(out.starts_with("HTTP/1.1 413"), "response: {out}");

    tx.send(()).unwrap();
    let res = tokio::time::timeout(std::time::Duration::from_secs(5), server).await;
    assert!(
        matches!(res, Ok(Ok(Ok(())))),
        "the server did not shut down cleanly"
    );
}

// --- DI ---

struct Greeter(&'static str);
async fn greet(ctx: Ctx, kaze::Inject(g): kaze::Inject<Greeter>) -> Response {
    ctx.text(g.0)
}
async fn scoped(ctx: Ctx, kaze::Scoped(user): kaze::Scoped<String>) -> Response {
    ctx.text(user.as_str())
}
async fn set_user(mut ctx: Ctx, next: kaze::Next) -> Response {
    ctx.set(String::from("ada"));
    next.run(ctx).await
}

#[test]
#[should_panic(expected = "GET /hello -> Inject<regressions::Greeter>")]
fn missing_injected_dependency_fails_at_startup() {
    let mut app = App::new();
    app.get("/hello", greet);
    let _ = app.compile();
}

#[tokio::test]
async fn injected_dependency_resolves_and_can_be_overridden() {
    let mut app = App::new();
    app.provide(Greeter("hello")).get("/hello", greet);
    app.override_arc(std::sync::Arc::new(Greeter("goodbye")));
    let c = TestClient::new(app);
    assert_eq!(c.get("/hello").send().await.text().await, "goodbye");
}

#[test]
#[should_panic(expected = "more than one module")]
fn same_service_in_two_modules_fails_at_startup() {
    let mut a = App::new();
    a.provide(Greeter("a"));
    let mut b = App::new();
    b.provide(Greeter("b"));
    let mut app = App::new();
    app.mount("/a", a).mount("/b", b);
}

#[tokio::test]
async fn scoped_value_from_middleware_is_not_validated_at_startup() {
    let mut app = App::new();
    app.use_middleware(set_user).get("/me", scoped);
    let c = TestClient::new(app);
    assert_eq!(c.get("/me").send().await.text().await, "ada");
}
