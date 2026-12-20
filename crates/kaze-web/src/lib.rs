//! # Kaze
//!
//! A web micro-framework with the ergonomics of [Hono](https://hono.dev), built on
//! [`hyper`](https://docs.rs/hyper) 1.x and [`tokio`](https://docs.rs/tokio).
//!
//! The package is published as `kaze-web`; the library is imported as `kaze`.
//!
//! ```no_run
//! use kaze::{App, Ctx, Path, Response};
//!
//! async fn hello(ctx: Ctx, Path(name): Path<String>) -> Response {
//!     ctx.json(&serde_json::json!({ "message": format!("Hello, {name}") }))
//! }
//!
//! #[tokio::main]
//! async fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let mut app = App::new();
//!     app.get("/hello/:name", hello);
//!     app.serve(([127, 0, 0, 1], 3000)).await
//! }
//! ```
//!
//! ## Concepts
//!
//! - [`App`] collects routes, middleware and services. [`App::compile`] validates the
//!   whole configuration at startup (conflicting routes, missing dependencies) and
//!   panics with a message that explains how to fix it.
//! - A handler is an `async fn` that takes a [`Ctx`] followed by up to four extractors
//!   ([`Path`], [`Json`], [`Inject`], [`Scoped`] or your own [`FromCtx`]) and returns
//!   anything that implements [`IntoResponse`].
//! - Middleware is an `async fn(Ctx, Next) -> Response`, registered globally with
//!   [`App::use_middleware`] or for a path pattern with [`App::use_at`].
//! - Services are registered with [`App::provide`] / [`App::provide_arc`] and resolved by
//!   type with [`Inject<T>`]. [`Module`]s group routes and services into self-contained
//!   units that are mounted under a prefix.
//! - [`testing::TestClient`] runs requests in memory, without opening a socket.
//!
//! ## Logging
//!
//! Kaze logs through [`tracing`](https://docs.rs/tracing) under the `kaze` target
//! (server start and shutdown, accept errors, caught panics, missing dependencies).
//! Install a subscriber, such as `tracing-subscriber`, to see these events.

#![warn(missing_docs)]

pub mod app;
pub mod body;
pub mod context;
pub mod di;
pub mod extract;
pub mod middleware;
pub mod module;
mod path_de;
pub mod router;
mod static_files;
pub mod streaming;
pub mod testing;

pub use app::{App, CompiledApp, ErrorInfo};
pub use body::{Body, BoxError};
pub use context::{
    empty_response, html_response, json_response, plain_response, raw_response, Ctx, Html,
    IntoResponse, Response,
};
pub use extract::{FromCtx, Inject, Json, Path, Scoped};
pub use middleware::Next;
pub use module::Module;
pub use streaming::{Event, SseWriter, StreamClosed, StreamWriter};
