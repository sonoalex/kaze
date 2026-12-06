//! Hono-style features: streaming/SSE, not_found, on_error, use_at and HTTP methods.

use http::StatusCode;
use http_body_util::BodyExt;
use kaze::testing::TestClient;
use kaze::{App, Ctx, Event, Next, Response};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

async fn ok(ctx: Ctx) -> Response {
    ctx.text("ok")
}
async fn boom(_ctx: Ctx) -> Response {
    panic!("kaboom")
}
async fn tag(ctx: Ctx, next: Next) -> Response {
    let mut res = next.run(ctx).await;
    res.headers_mut().insert("x-tag", "1".parse().unwrap());
    res
}

// --- Streaming ---

async fn counting(ctx: Ctx) -> Response {
    ctx.stream_text(|s| async move {
        for i in 1..=3 {
            s.writeln(format!("line {i}")).await?;
        }
        Ok(())
    })
}

#[tokio::test]
async fn stream_text_sends_all_chunks() {
    let mut app = App::new();
    app.get("/s", counting);
    let c = TestClient::new(app);
    let res = c.get("/s").send().await;
    assert_eq!(
        res.header("content-type").as_deref(),
        Some("text/plain; charset=utf-8")
    );
    assert_eq!(res.text().await, "line 1\nline 2\nline 3\n");
}

async fn sse(ctx: Ctx) -> Response {
    ctx.stream_sse(|s| async move {
        s.write(Event::new().event("greeting").id("1").data("hello\nworld"))
            .await?;
        s.write(Event::new().json(&serde_json::json!({ "n": 2 }))?)
            .await?;
        Ok(())
    })
}

#[tokio::test]
async fn sse_formats_events_and_sets_headers() {
    let mut app = App::new();
    app.get("/sse", sse);
    let c = TestClient::new(app);
    let res = c.get("/sse").send().await;
    assert_eq!(
        res.header("content-type").as_deref(),
        Some("text/event-stream")
    );
    assert_eq!(res.header("cache-control").as_deref(), Some("no-cache"));
    assert_eq!(
        res.text().await,
        "event: greeting\nid: 1\ndata: hello\ndata: world\n\ndata: {\"n\":2}\n\n"
    );
}

static STOPPED: AtomicBool = AtomicBool::new(false);

async fn endless(ctx: Ctx) -> Response {
    ctx.stream_sse(|s| async move {
        let result = async {
            loop {
                s.write(Event::new().data("tick")).await?;
                s.sleep(Duration::from_millis(5)).await;
            }
        }
        .await;
        STOPPED.store(true, Ordering::SeqCst);
        result
    })
}

#[tokio::test]
async fn stream_stops_when_client_disconnects() {
    let mut app = App::new();
    app.get("/endless", endless);
    let c = TestClient::new(app);
    let mut body = c.get("/endless").send().await.into_response().into_body();
    let first = body.frame().await.unwrap().unwrap().into_data().unwrap();
    assert_eq!(&first[..], b"data: tick\n\n");
    drop(body);

    for _ in 0..100 {
        if STOPPED.load(Ordering::SeqCst) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the stream kept writing after the client disconnected");
}

/// With the real TCP server, each event arrives as soon as it is written (no buffering until the end).
#[tokio::test]
async fn real_server_streams_incrementally() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    static GATE: tokio::sync::Notify = tokio::sync::Notify::const_new();
    async fn gated(ctx: Ctx) -> Response {
        ctx.stream_sse(|s| async move {
            s.write(Event::new().data("first")).await?;
            GATE.notified().await;
            s.write(Event::new().data("second")).await?;
            Ok(())
        })
    }

    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let mut app = App::new();
    app.get("/sse", gated);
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
    stream
        .write_all(b"GET /sse HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();

    let mut received = String::new();
    let mut buf = [0u8; 1024];
    while !received.contains("data: first") {
        let n = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut buf))
            .await
            .expect("the first event did not arrive before the stream ended")
            .unwrap();
        assert!(n > 0, "connection closed before the first event");
        received.push_str(&String::from_utf8_lossy(&buf[..n]));
    }
    assert!(!received.contains("second"));

    GATE.notify_one();
    stream.read_to_string(&mut received).await.unwrap();
    assert!(received.contains("data: second"));

    tx.send(()).unwrap();
    server.await.unwrap().unwrap();
}

// --- not_found / on_error ---

async fn custom_404(ctx: Ctx) -> Response {
    ctx.status_json(
        StatusCode::NOT_FOUND,
        &serde_json::json!({ "error": "not found", "path": ctx.path() }),
    )
}

#[tokio::test]
async fn custom_not_found_runs_after_global_middlewares() {
    let mut app = App::new();
    app.use_middleware(tag).not_found(custom_404).get("/", ok);
    let c = TestClient::new(app);
    let res = c.get("/nada").send().await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(res.header("x-tag").as_deref(), Some("1"));
    let body: serde_json::Value = res.json().await;
    assert_eq!(body["path"], "/nada");
}

#[tokio::test]
async fn custom_on_error_receives_panic_info() {
    let mut app = App::new();
    app.on_error(|info| {
        kaze::json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": "failure", "where": format!("{} {}", info.method, info.path), "msg": info.message }),
        )
    })
    .get("/boom", boom);
    let c = TestClient::new(app);
    let res = c.get("/boom").send().await;
    assert_eq!(res.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let body: serde_json::Value = res.json().await;
    assert_eq!(body["where"], "GET /boom");
    assert_eq!(body["msg"], "kaboom");
}

// --- use_at ---

#[tokio::test]
async fn use_at_only_applies_to_matching_paths() {
    let mut app = App::new();
    app.use_at("/api/*", tag)
        .get("/api/users", ok)
        .get("/api", ok)
        .get("/health", ok);
    let c = TestClient::new(app);
    assert_eq!(
        c.get("/api/users").send().await.header("x-tag").as_deref(),
        Some("1")
    );
    assert_eq!(
        c.get("/api").send().await.header("x-tag").as_deref(),
        Some("1")
    );
    assert_eq!(c.get("/health").send().await.header("x-tag"), None);
}

#[tokio::test]
async fn use_at_inside_nested_modules_is_relative_to_prefix() {
    let mut admin = App::new();
    admin
        .use_at("/secret/*", tag)
        .get("/secret/x", ok)
        .get("/public", ok);
    let mut v1 = App::new();
    v1.mount("/admin", admin);
    let mut app = App::new();
    app.mount("/api/v1", v1);

    let c = TestClient::new(app);
    assert_eq!(
        c.get("/api/v1/admin/secret/x")
            .send()
            .await
            .header("x-tag")
            .as_deref(),
        Some("1")
    );
    assert_eq!(
        c.get("/api/v1/admin/public").send().await.header("x-tag"),
        None
    );
}

// --- Methods ---

#[tokio::test]
async fn patch_options_and_automatic_head() {
    let mut app = App::new();
    app.get("/r", ok).patch("/r", ok).options("/r", ok);
    let c = TestClient::new(app);

    assert_eq!(c.patch("/r").send().await.text().await, "ok");
    assert_eq!(c.options("/r").send().await.status(), StatusCode::OK);

    let head = c.head("/r").send().await;
    assert_eq!(head.status(), StatusCode::OK);
    assert_eq!(
        head.header("content-type").as_deref(),
        Some("text/plain; charset=utf-8")
    );
    assert_eq!(head.text().await, "");

    let res = c.delete("/r").send().await;
    assert_eq!(
        res.header("allow").as_deref(),
        Some("GET, PATCH, OPTIONS, HEAD")
    );
}
