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

pub struct TestClient {
    app: CompiledApp,
}

impl TestClient {
    pub fn new(app: App) -> Self {
        Self { app: app.compile() }
    }

    pub fn get(&self, path: &str) -> TestRequest<'_> {
        TestRequest::new(&self.app, Method::GET, path)
    }

    pub fn post(&self, path: &str) -> TestRequest<'_> {
        TestRequest::new(&self.app, Method::POST, path)
    }

    pub fn put(&self, path: &str) -> TestRequest<'_> {
        TestRequest::new(&self.app, Method::PUT, path)
    }

    pub fn delete(&self, path: &str) -> TestRequest<'_> {
        TestRequest::new(&self.app, Method::DELETE, path)
    }

    pub fn patch(&self, path: &str) -> TestRequest<'_> {
        TestRequest::new(&self.app, Method::PATCH, path)
    }

    pub fn head(&self, path: &str) -> TestRequest<'_> {
        TestRequest::new(&self.app, Method::HEAD, path)
    }

    pub fn options(&self, path: &str) -> TestRequest<'_> {
        TestRequest::new(&self.app, Method::OPTIONS, path)
    }

    /// A request with any method.
    pub fn request(&self, method: Method, path: &str) -> TestRequest<'_> {
        TestRequest::new(&self.app, method, path)
    }
}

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

    pub fn header(mut self, key: &str, value: &str) -> Self {
        self.builder = self.builder.header(key, value);
        self
    }

    pub fn json<T: Serialize>(mut self, payload: &T) -> Self {
        self.builder = self
            .builder
            .header(http::header::CONTENT_TYPE, "application/json");
        self.body = Bytes::from(serde_json::to_vec(payload).expect("Failed to serialize JSON"));
        self
    }

    pub async fn send(self) -> TestResponse {
        let req = self.builder.body(self.body).expect("Invalid request");
        let res = self.app.handle(req).await;
        TestResponse { inner: res }
    }
}

pub struct TestResponse {
    inner: Response,
}

impl TestResponse {
    pub fn status(&self) -> StatusCode {
        self.inner.status()
    }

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

    pub async fn text(self) -> String {
        let bytes = self.inner.into_body().collect().await.unwrap().to_bytes();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    pub async fn json<T: DeserializeOwned>(self) -> T {
        let bytes = self.inner.into_body().collect().await.unwrap().to_bytes();
        serde_json::from_slice(&bytes).expect("Failed to deserialize the JSON response")
    }
}
