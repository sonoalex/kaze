//! In-memory HTTP client for testing an `App` without opening sockets.

use crate::app::{App, CompiledApp};
use crate::context::Response;
use bytes::Bytes;
use http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde::de::DeserializeOwned;
use serde::Serialize;

// ==========================================
// In-memory HTTP client (Hono style)
// ==========================================

/// Sends requests to an [`App`] in memory, without opening a socket.
///
/// `TestClient::new` compiles the app, so configuration errors fail the test.
///
/// ```
/// use kaze::{testing::TestClient, App, Ctx};
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() {
/// let mut app = App::new();
/// app.get("/", |ctx: Ctx| async move { ctx.text("hi") });
///
/// let client = TestClient::new(app);
/// let res = client.get("/").send().await;
/// assert_eq!(res.status(), 200);
/// assert_eq!(res.text().await, "hi");
/// # }
/// ```
pub struct TestClient {
    app: CompiledApp,
}

impl TestClient {
    /// Compiles `app`. Panics on configuration errors, like [`App::compile`].
    pub fn new(app: App) -> Self {
        Self { app: app.compile() }
    }

    /// Builds a `GET` request.
    pub fn get(&self, path: &str) -> TestRequest<'_> {
        TestRequest::new(&self.app, Method::GET, path)
    }

    /// Builds a `POST` request.
    pub fn post(&self, path: &str) -> TestRequest<'_> {
        TestRequest::new(&self.app, Method::POST, path)
    }

    /// Builds a `PUT` request.
    pub fn put(&self, path: &str) -> TestRequest<'_> {
        TestRequest::new(&self.app, Method::PUT, path)
    }

    /// Builds a `DELETE` request.
    pub fn delete(&self, path: &str) -> TestRequest<'_> {
        TestRequest::new(&self.app, Method::DELETE, path)
    }

    /// Builds a `PATCH` request.
    pub fn patch(&self, path: &str) -> TestRequest<'_> {
        TestRequest::new(&self.app, Method::PATCH, path)
    }

    /// Builds a `HEAD` request. The response body is empty, as on the real server.
    pub fn head(&self, path: &str) -> TestRequest<'_> {
        TestRequest::new(&self.app, Method::HEAD, path)
    }

    /// Builds an `OPTIONS` request.
    pub fn options(&self, path: &str) -> TestRequest<'_> {
        TestRequest::new(&self.app, Method::OPTIONS, path)
    }

    /// A request with any method.
    pub fn request(&self, method: Method, path: &str) -> TestRequest<'_> {
        TestRequest::new(&self.app, method, path)
    }
}

/// A request being built by [`TestClient`]. Send it with [`TestRequest::send`].
pub struct TestRequest<'a> {
    app: &'a CompiledApp,
    builder: http::request::Builder,
    body: Bytes,
}

impl<'a> TestRequest<'a> {
    fn new(app: &'a CompiledApp, method: Method, path: &str) -> Self {
        Self {
            app,
            builder: Request::builder().method(method).uri(path),
            body: Bytes::new(),
        }
    }

    /// Adds a request header.
    pub fn header(mut self, key: &str, value: &str) -> Self {
        self.builder = self.builder.header(key, value);
        self
    }

    /// Sets a JSON body and the `Content-Type: application/json` header.
    pub fn json<T: Serialize>(mut self, payload: &T) -> Self {
        self.builder = self
            .builder
            .header(http::header::CONTENT_TYPE, "application/json");
        self.body = Bytes::from(serde_json::to_vec(payload).expect("Failed to serialize JSON"));
        self
    }

    /// Dispatches the request through the app, including the body size limit.
    pub async fn send(self) -> TestResponse {
        let req = self.builder.body(self.body).expect("Invalid request");
        let res = self.app.handle(req).await;
        TestResponse { inner: res }
    }
}

/// The response to a [`TestRequest`].
pub struct TestResponse {
    inner: Response,
}

impl TestResponse {
    /// The response status.
    pub fn status(&self) -> StatusCode {
        self.inner.status()
    }

    /// A response header, if present and valid UTF-8.
    pub fn header(&self, name: &str) -> Option<String> {
        self.inner
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    }

    /// The full response, e.g. to read a stream chunk by chunk.
    pub fn into_response(self) -> Response {
        self.inner
    }

    /// Reads the whole body as UTF-8 text. Panics if it is not valid UTF-8.
    pub async fn text(self) -> String {
        let bytes = self.inner.into_body().collect().await.unwrap().to_bytes();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    /// Reads the whole body as JSON. Panics if it does not deserialize into `T`.
    pub async fn json<T: DeserializeOwned>(self) -> T {
        let bytes = self.inner.into_body().collect().await.unwrap().to_bytes();
        serde_json::from_slice(&bytes).expect("Failed to deserialize the JSON response")
    }
}
