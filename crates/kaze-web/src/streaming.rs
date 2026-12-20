//! Hono-style streaming responses (`stream`, `streamText`, `streamSSE`).

use crate::body::{Body, BoxError};
use crate::context::Response;
use bytes::Bytes;
use http::{header, StatusCode};
use serde::Serialize;
use std::convert::Infallible;
use std::fmt;
use std::future::Future;
use std::time::Duration;
use tokio::sync::mpsc;

/// The client closed the connection: stop writing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamClosed;

impl fmt::Display for StreamClosed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the client closed the stream")
    }
}

impl std::error::Error for StreamClosed {}

/// Writer for a byte stream. Equivalent to the `stream` argument of Hono's callback.
pub struct StreamWriter {
    tx: mpsc::Sender<Bytes>,
}

impl StreamWriter {
    /// Sends a chunk. Returns `Err(StreamClosed)` if the client is gone.
    pub async fn write(&self, chunk: impl Into<Bytes>) -> Result<(), StreamClosed> {
        self.tx.send(chunk.into()).await.map_err(|_| StreamClosed)
    }

    /// Sends a line terminated by `\n`.
    pub async fn writeln(&self, line: impl AsRef<str>) -> Result<(), StreamClosed> {
        self.write(format!("{}\n", line.as_ref())).await
    }

    /// Sleeps asynchronously (like `stream.sleep` in Hono).
    pub async fn sleep(&self, duration: Duration) {
        tokio::time::sleep(duration).await;
    }

    /// Whether the client has closed the connection.
    pub fn is_closed(&self) -> bool {
        self.tx.is_closed()
    }

    /// Completes when the client closes the connection (like `stream.onAbort` in Hono).
    pub async fn closed(&self) {
        self.tx.closed().await;
    }
}

/// Server-Sent Events writer. Equivalent to the `stream` argument of Hono's `streamSSE`.
pub struct SseWriter {
    inner: StreamWriter,
}

impl SseWriter {
    /// Sends an event (like `stream.writeSSE` in Hono).
    pub async fn write(&self, event: Event) -> Result<(), StreamClosed> {
        self.inner.write(event.to_bytes()).await
    }

    /// Sleeps asynchronously (like `stream.sleep` in Hono).
    pub async fn sleep(&self, duration: Duration) {
        self.inner.sleep(duration).await;
    }

    /// Whether the client has closed the connection.
    pub fn is_closed(&self) -> bool {
        self.inner.is_closed()
    }

    /// Completes when the client closes the connection (like `stream.onAbort` in Hono).
    pub async fn closed(&self) {
        self.inner.closed().await;
    }
}

/// A Server-Sent Event, built with chained setters: `Event::new().event("tick").data("1")`.
#[derive(Clone, Debug, Default)]
pub struct Event {
    event: Option<String>,
    id: Option<String>,
    retry: Option<Duration>,
    data: Option<String>,
    comment: Option<String>,
}

impl Event {
    /// An empty event.
    pub fn new() -> Self {
        Self::default()
    }

    /// Event data. Line breaks are sent as multiple `data:` lines.
    pub fn data(mut self, data: impl Into<String>) -> Self {
        self.data = Some(data.into());
        self
    }

    /// Data serialized as JSON.
    pub fn json<T: Serialize>(self, data: &T) -> Result<Self, serde_json::Error> {
        Ok(self.data(serde_json::to_string(data)?))
    }

    /// The event name (`event:` field), used by `addEventListener` in the browser.
    pub fn event(mut self, name: impl Into<String>) -> Self {
        self.event = Some(name.into());
        self
    }

    /// The event id (`id:` field), sent back by the browser as `Last-Event-ID`.
    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// How long the browser waits before reconnecting (`retry:` field).
    pub fn retry(mut self, retry: Duration) -> Self {
        self.retry = Some(retry);
        self
    }

    /// A comment line (`: ...`), ignored by clients; handy as a keep-alive.
    pub fn comment(mut self, comment: impl Into<String>) -> Self {
        self.comment = Some(comment.into());
        self
    }

    fn to_bytes(&self) -> Bytes {
        // A line break in `event` or `id` would break the framing, so it becomes a space.
        fn single_line(s: &str) -> String {
            s.replace(['\r', '\n'], " ")
        }

        let mut out = String::new();
        if let Some(comment) = &self.comment {
            for line in comment.lines() {
                out.push_str(&format!(": {line}\n"));
            }
        }
        if let Some(event) = &self.event {
            out.push_str(&format!("event: {}\n", single_line(event)));
        }
        if let Some(id) = &self.id {
            out.push_str(&format!("id: {}\n", single_line(id)));
        }
        if let Some(retry) = self.retry {
            out.push_str(&format!("retry: {}\n", retry.as_millis()));
        }
        if let Some(data) = &self.data {
            for line in data.split('\n') {
                out.push_str(&format!("data: {}\n", line.trim_end_matches('\r')));
            }
        }
        out.push('\n');
        Bytes::from(out)
    }
}

/// Spawns `f` on a task and returns a body that receives whatever it writes.
pub(crate) fn spawn_stream<F, Fut>(f: F) -> Body
where
    F: FnOnce(StreamWriter) -> Fut + Send + 'static,
    Fut: Future<Output = Result<(), BoxError>> + Send + 'static,
{
    let (tx, rx) = mpsc::channel::<Bytes>(16);
    tokio::spawn(async move {
        if let Err(err) = f(StreamWriter { tx }).await {
            if err.downcast_ref::<StreamClosed>().is_none() {
                tracing::warn!(error = %err, "stream error");
            }
        }
    });

    Body::from_stream(futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv()
            .await
            .map(|chunk| (Ok::<_, Infallible>(chunk), rx))
    }))
}

pub(crate) fn stream_response(content_type: &str, body: Body) -> Response {
    http::Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(body)
        .unwrap()
}

pub(crate) fn sse_response<F, Fut>(f: F) -> Response
where
    F: FnOnce(SseWriter) -> Fut + Send + 'static,
    Fut: Future<Output = Result<(), BoxError>> + Send + 'static,
{
    let body = spawn_stream(move |inner| f(SseWriter { inner }));
    http::Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(body)
        .unwrap()
}
