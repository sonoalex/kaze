//! The request context ([`Ctx`]), the [`Response`] type and response helpers.

use crate::body::{Body, BoxError};
use crate::di::Container;
use crate::router::Params;
use crate::streaming::{self, SseWriter, StreamWriter};
use bytes::Bytes;
use http::request::Parts;
use http::{header, Response as HttpResponse, StatusCode};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::future::Future;
use std::sync::Arc;

/// The response type of every handler and middleware.
pub type Response = HttpResponse<Body>;

/// Converts a value into a [`Response`]. Handlers may return any type that implements it.
///
/// Implement it for your domain errors so handlers can return `Result<T, MyError>`.
pub trait IntoResponse {
    /// Builds the response.
    fn into_response(self) -> Response;
}

impl IntoResponse for Response {
    fn into_response(self) -> Response {
        self
    }
}

impl<T: IntoResponse, E: IntoResponse> IntoResponse for Result<T, E> {
    fn into_response(self) -> Response {
        match self {
            Ok(ok) => ok.into_response(),
            Err(err) => err.into_response(),
        }
    }
}

/// A bare status with an empty body, e.g. `Ok(StatusCode::NO_CONTENT)`.
impl IntoResponse for StatusCode {
    fn into_response(self) -> Response {
        empty_response(self)
    }
}

/// `200 OK` as `text/plain; charset=utf-8`.
impl IntoResponse for String {
    fn into_response(self) -> Response {
        plain_response(StatusCode::OK, self)
    }
}

/// `200 OK` as `text/plain; charset=utf-8`.
impl IntoResponse for &'static str {
    fn into_response(self) -> Response {
        plain_response(StatusCode::OK, self)
    }
}

/// Overrides the status of any response, e.g. `(StatusCode::CREATED, Json(user))`.
impl<R: IntoResponse> IntoResponse for (StatusCode, R) {
    fn into_response(self) -> Response {
        let mut res = self.1.into_response();
        *res.status_mut() = self.0;
        res
    }
}

/// An HTML body (`text/html; charset=utf-8`), e.g. `Html("<h1>Hi</h1>")`.
pub struct Html<T>(pub T);

impl<T: Into<Body>> IntoResponse for Html<T> {
    fn into_response(self) -> Response {
        html_response(StatusCode::OK, self.0)
    }
}

/// Response with an explicit `Content-Type` and any body, no `Ctx` needed.
///
/// Panics (and so becomes a 500) if `content_type` is not a valid header value.
pub fn raw_response(status: StatusCode, content_type: &str, body: impl Into<Body>) -> Response {
    HttpResponse::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .body(body.into())
        .expect("Kaze: invalid Content-Type header value")
}

/// Response with no body, no `Ctx` needed.
pub fn empty_response(status: StatusCode) -> Response {
    let mut res = Response::new(Body::empty());
    *res.status_mut() = status;
    res
}

/// HTML response, no `Ctx` needed.
pub fn html_response(status: StatusCode, body: impl Into<Body>) -> Response {
    raw_response(status, "text/html; charset=utf-8", body)
}

/// Plain-text response, no `Ctx` needed.
pub fn plain_response(status: StatusCode, body: impl Into<String>) -> Response {
    HttpResponse::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Body::from(body.into()))
        .unwrap()
}

/// JSON response, no `Ctx` needed (handy in `impl IntoResponse` for domain errors).
pub fn json_response<T: Serialize>(status: StatusCode, data: &T) -> Response {
    match serde_json::to_vec(data) {
        Ok(bytes) => HttpResponse::builder()
            .status(status)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(bytes))
            .unwrap(),
        Err(_) => plain_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "JSON serialization error",
        ),
    }
}

/// The request context passed to every handler and middleware.
///
/// It holds the request (headers, URI, buffered body), the path parameters and the
/// services available to this request, and offers helpers to build responses.
pub struct Ctx {
    /// Method, URI, headers and extensions of the request.
    pub parts: Parts,
    /// The whole request body, already read (and limited by `App::max_body_size`).
    pub body: Bytes,
    params: Params,
    app_di: Arc<Container>,
    req_di: Container,
}

impl Ctx {
    pub(crate) fn new(parts: Parts, body: Bytes, params: Params, app_di: Arc<Container>) -> Self {
        Self {
            parts,
            body,
            params,
            app_di,
            req_di: Container::new(),
        }
    }

    // --- Request Helpers ---

    /// The request method.
    pub fn method(&self) -> &http::Method {
        &self.parts.method
    }

    /// The request path, without the query string.
    pub fn path(&self) -> &str {
        self.parts.uri.path()
    }

    /// A path parameter by name (already percent-decoded).
    pub fn param(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Path parameters (already decoded), in the order they appear in the pattern.
    pub fn params(&self) -> &[(String, String)] {
        &self.params
    }

    /// A request header, if present and valid UTF-8.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.parts.headers.get(name).and_then(|v| v.to_str().ok())
    }

    /// Parses the request body as JSON. The [`Json`](crate::Json) extractor does this for you.
    pub fn body_json<T: DeserializeOwned>(&self) -> Result<T, serde_json::Error> {
        serde_json::from_slice(&self.body)
    }

    // --- Dependency Injection ---

    /// Stores a value for the lifetime of this request only (overwrites any previous one).
    /// Read it in the handler with the `Scoped<T>` extractor.
    pub fn set<T: Send + Sync + 'static>(&mut self, value: T) {
        self.req_di.set(value);
    }

    /// Looks in the request scope first, then in the app container.
    pub fn get<T: ?Sized + Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.req_di
            .resolve::<T>()
            .or_else(|| self.app_di.resolve::<T>())
    }

    // --- Response Helpers ---

    /// `200 OK` with a plain-text body (like `c.text()` in Hono).
    pub fn text(&self, body: impl Into<String>) -> Response {
        self.status_text(StatusCode::OK, body)
    }

    /// Plain-text response with the given status.
    pub fn status_text(&self, status: StatusCode, body: impl Into<String>) -> Response {
        plain_response(status, body)
    }

    /// `200 OK` with `data` serialized as JSON (like `c.json()` in Hono).
    pub fn json<T: Serialize>(&self, data: &T) -> Response {
        self.status_json(StatusCode::OK, data)
    }

    /// JSON response with the given status.
    pub fn status_json<T: Serialize>(&self, status: StatusCode, data: &T) -> Response {
        json_response(status, data)
    }

    /// `200 OK` with an HTML body (like `c.html()` in Hono).
    pub fn html(&self, body: impl Into<Body>) -> Response {
        html_response(StatusCode::OK, body)
    }

    /// HTML response with the given status.
    pub fn status_html(&self, status: StatusCode, body: impl Into<Body>) -> Response {
        html_response(status, body)
    }

    /// Response with no body, e.g. `ctx.empty(StatusCode::NO_CONTENT)`.
    pub fn empty(&self, status: StatusCode) -> Response {
        empty_response(status)
    }

    /// Any body with an explicit `Content-Type` (like `c.body()` in Hono),
    /// e.g. `ctx.respond(StatusCode::OK, "text/css", STYLE)`.
    pub fn respond(
        &self,
        status: StatusCode,
        content_type: &str,
        body: impl Into<Body>,
    ) -> Response {
        raw_response(status, content_type, body)
    }

    // --- Streaming (like Hono's `stream`, `streamText` and `streamSSE`) ---

    /// Streaming response with the given `Content-Type`.
    ///
    /// `f` runs on its own task. Once the client disconnects, `write` returns
    /// `Err(StreamClosed)`; just propagate it with `?`.
    pub fn stream<F, Fut>(&self, content_type: &str, f: F) -> Response
    where
        F: FnOnce(StreamWriter) -> Fut + Send + 'static,
        Fut: Future<Output = Result<(), BoxError>> + Send + 'static,
    {
        streaming::stream_response(content_type, streaming::spawn_stream(f))
    }

    /// Plain-text streaming (`text/plain; charset=utf-8`).
    pub fn stream_text<F, Fut>(&self, f: F) -> Response
    where
        F: FnOnce(StreamWriter) -> Fut + Send + 'static,
        Fut: Future<Output = Result<(), BoxError>> + Send + 'static,
    {
        self.stream("text/plain; charset=utf-8", f)
    }

    /// Server-Sent Events (`text/event-stream`).
    pub fn stream_sse<F, Fut>(&self, f: F) -> Response
    where
        F: FnOnce(SseWriter) -> Fut + Send + 'static,
        Fut: Future<Output = Result<(), BoxError>> + Send + 'static,
    {
        streaming::sse_response(f)
    }
}
