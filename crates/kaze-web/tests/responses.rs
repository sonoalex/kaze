//! Response helpers, `IntoResponse` conversions and static file serving.

use http::StatusCode;
use kaze::testing::TestClient;
use kaze::{App, Ctx, Html, Json, Response};
use std::path::PathBuf;

// --- Response helpers ---

async fn page(ctx: Ctx) -> Response {
    ctx.html("<h1>Hi</h1>")
}
async fn teapot_page(ctx: Ctx) -> Response {
    ctx.status_html(
        StatusCode::IM_A_TEAPOT,
        String::from("<p>short and stout</p>"),
    )
}
async fn stylesheet(ctx: Ctx) -> Response {
    ctx.respond(StatusCode::OK, "text/css; charset=utf-8", "body{}")
}
async fn gone(ctx: Ctx) -> Response {
    ctx.empty(StatusCode::NO_CONTENT)
}

#[tokio::test]
async fn ctx_response_helpers() {
    let mut app = App::new();
    app.get("/page", page)
        .get("/teapot", teapot_page)
        .get("/style.css", stylesheet)
        .delete("/thing", gone);
    let c = TestClient::new(app);

    let res = c.get("/page").send().await;
    assert_eq!(
        res.header("content-type").as_deref(),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(res.text().await, "<h1>Hi</h1>");

    let res = c.get("/teapot").send().await;
    assert_eq!(res.status(), StatusCode::IM_A_TEAPOT);
    assert_eq!(res.text().await, "<p>short and stout</p>");

    let res = c.get("/style.css").send().await;
    assert_eq!(
        res.header("content-type").as_deref(),
        Some("text/css; charset=utf-8")
    );

    let res = c.delete("/thing").send().await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(res.header("content-type"), None);
    assert_eq!(res.text().await, "");
}

// --- IntoResponse conversions ---

#[derive(serde::Serialize)]
struct User {
    name: &'static str,
}

async fn no_content(_ctx: Ctx) -> StatusCode {
    StatusCode::NO_CONTENT
}
async fn created(_ctx: Ctx) -> (StatusCode, Json<User>) {
    (StatusCode::CREATED, Json(User { name: "Ada" }))
}
async fn hello(_ctx: Ctx) -> &'static str {
    "hello"
}
async fn owned(_ctx: Ctx) -> String {
    format!("{}-{}", 1, 2)
}
async fn html(_ctx: Ctx) -> Html<&'static str> {
    Html("<b>bold</b>")
}
async fn fallible(_ctx: Ctx) -> Result<StatusCode, (StatusCode, &'static str)> {
    Err((StatusCode::CONFLICT, "already exists"))
}

#[tokio::test]
async fn handlers_can_return_common_types() {
    let mut app = App::new();
    app.delete("/a", no_content)
        .post("/b", created)
        .get("/c", hello)
        .get("/d", owned)
        .get("/e", html)
        .get("/f", fallible);
    let c = TestClient::new(app);

    assert_eq!(c.delete("/a").send().await.status(), StatusCode::NO_CONTENT);

    let res = c.post("/b").send().await;
    assert_eq!(res.status(), StatusCode::CREATED);
    assert_eq!(
        res.header("content-type").as_deref(),
        Some("application/json")
    );
    assert_eq!(res.text().await, r#"{"name":"Ada"}"#);

    let res = c.get("/c").send().await;
    assert_eq!(
        res.header("content-type").as_deref(),
        Some("text/plain; charset=utf-8")
    );
    assert_eq!(res.text().await, "hello");

    assert_eq!(c.get("/d").send().await.text().await, "1-2");

    let res = c.get("/e").send().await;
    assert_eq!(
        res.header("content-type").as_deref(),
        Some("text/html; charset=utf-8")
    );

    let res = c.get("/f").send().await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(res.text().await, "already exists");
}

// --- Static files ---

/// A fresh directory tree under the system temp dir, removed on drop.
struct Site(PathBuf);

impl Site {
    fn new() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("kaze-static-{}-{nanos}", std::process::id()));
        let public = root.join("public");
        std::fs::create_dir_all(public.join("css")).unwrap();
        std::fs::create_dir_all(public.join("docs")).unwrap();
        std::fs::write(public.join("index.html"), "<h1>home</h1>").unwrap();
        std::fs::write(public.join("css/app.css"), "body { color: green; }").unwrap();
        std::fs::write(public.join("docs/index.html"), "<h1>docs</h1>").unwrap();
        std::fs::write(public.join("logo.svg"), "<svg></svg>").unwrap();
        std::fs::write(public.join(".env"), "SECRET=1").unwrap();
        std::fs::write(root.join("secret.txt"), "outside the root").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("secret.txt"), public.join("escape.txt")).unwrap();
        Self(root)
    }

    fn public(&self) -> PathBuf {
        self.0.join("public")
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn static_client(site: &Site) -> TestClient {
    let mut app = App::new();
    app.get("/api/health", hello)
        .serve_static("/assets", site.public());
    TestClient::new(app)
}

#[tokio::test]
async fn serves_files_with_type_length_and_etag() {
    let site = Site::new();
    let c = static_client(&site);

    let res = c.get("/assets/css/app.css").send().await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.header("content-type").as_deref(),
        Some("text/css; charset=utf-8")
    );
    assert_eq!(res.header("content-length").as_deref(), Some("22"));
    assert_eq!(
        res.header("x-content-type-options").as_deref(),
        Some("nosniff")
    );
    assert!(res.header("etag").unwrap().starts_with("W/\""));
    assert_eq!(res.text().await, "body { color: green; }");

    let res = c.get("/assets/logo.svg").send().await;
    assert_eq!(res.header("content-type").as_deref(), Some("image/svg+xml"));
}

#[tokio::test]
async fn directories_serve_their_index() {
    let site = Site::new();
    let c = static_client(&site);
    assert_eq!(c.get("/assets").send().await.text().await, "<h1>home</h1>");
    assert_eq!(c.get("/assets/").send().await.text().await, "<h1>home</h1>");
    assert_eq!(
        c.get("/assets/docs").send().await.text().await,
        "<h1>docs</h1>"
    );
}

#[tokio::test]
async fn conditional_request_gets_304() {
    let site = Site::new();
    let c = static_client(&site);
    let etag = c
        .get("/assets/css/app.css")
        .send()
        .await
        .header("etag")
        .unwrap();

    let res = c
        .get("/assets/css/app.css")
        .header("if-none-match", &etag)
        .send()
        .await;
    assert_eq!(res.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(res.header("etag"), Some(etag));
    assert_eq!(res.text().await, "");
}

#[tokio::test]
async fn head_returns_headers_without_body() {
    let site = Site::new();
    let c = static_client(&site);
    let res = c.head("/assets/css/app.css").send().await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.header("content-length").as_deref(), Some("22"));
    assert_eq!(res.text().await, "");
}

#[tokio::test]
async fn traversal_dotfiles_symlinks_and_missing_files_are_404() {
    let site = Site::new();
    let c = static_client(&site);
    for path in [
        "/assets/../secret.txt",
        "/assets/%2e%2e/secret.txt",
        "/assets/css/..%2F..%2Fsecret.txt",
        "/assets/%2e%2e%5csecret.txt",
        "/assets/.env",
        "/assets/missing.css",
        "/assets/escape.txt", // symlink pointing outside the root (unix)
    ] {
        let res = c.get(path).send().await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{path} should be 404");
        assert_ne!(res.text().await, "outside the root", "{path} leaked a file");
    }
}

#[tokio::test]
async fn static_files_at_root_coexist_with_other_routes() {
    let site = Site::new();
    let mut app = App::new();
    app.get("/api/health", hello)
        .serve_static("/", site.public());
    let c = TestClient::new(app);

    assert_eq!(c.get("/api/health").send().await.text().await, "hello");
    assert_eq!(c.get("/").send().await.text().await, "<h1>home</h1>");
    assert_eq!(c.get("/css/app.css").send().await.status(), StatusCode::OK);
}

#[test]
#[should_panic(expected = "serve_static directory")]
fn missing_static_directory_fails_at_startup() {
    let mut app = App::new();
    app.serve_static("/assets", "/definitely/not/a/real/dir");
}
