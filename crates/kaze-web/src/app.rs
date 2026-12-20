//! The [`App`] builder, its compiled form and the HTTP server.

use crate::body::Body;
use crate::context::{plain_response, Ctx, Response};
use crate::di::{Container, Dependency};
use crate::extract::Handler;
use crate::middleware::{HandlerFn, MiddlewareEntry, MiddlewareFn, Next, PathPattern};
use crate::module::Module;
use crate::router::{CompiledRouter, RouteMatch, Router};
use bytes::Bytes;
use futures_util::FutureExt;
use http::{header, HeaderValue, Method, Request, StatusCode};
use http_body_util::{BodyExt, LengthLimitError, Limited};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto;
use hyper_util::server::graceful::GracefulShutdown;
use std::any::Any;
use std::convert::Infallible;
use std::future::Future;
use std::net::SocketAddr;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;

/// Default maximum request body size (2 MiB).
pub const DEFAULT_MAX_BODY_SIZE: usize = 2 * 1024 * 1024;
/// Maximum time to receive a request's headers (slowloris protection).
const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(30);
/// Maximum time to receive the whole request body.
const BODY_READ_TIMEOUT: Duration = Duration::from_secs(30);
/// How long in-flight requests are given to finish on shutdown.
const SHUTDOWN_GRACE_PERIOD: Duration = Duration::from_secs(30);

/// Details of a caught panic, passed to `App::on_error`.
#[derive(Debug, Clone)]
pub struct ErrorInfo {
    /// Method of the request that panicked.
    pub method: Method,
    /// Path of the request that panicked.
    pub path: String,
    /// The panic message, if it was a string.
    pub message: String,
}

/// The function registered with [`App::on_error`].
pub type ErrorHandlerFn = Arc<dyn Fn(&ErrorInfo) -> Response + Send + Sync>;

/// The application builder: routes, middleware, services and server settings.
///
/// Configure it with `&mut self` methods, then call [`App::serve`] to run it, or
/// [`App::compile`] to validate it and get a [`CompiledApp`].
pub struct App {
    router: Router,
    middlewares: Vec<MiddlewareEntry>,
    di: Container,
    max_body_size: usize,
    not_found: Option<(HandlerFn, Vec<Dependency>)>,
    on_error: Option<ErrorHandlerFn>,
}

struct AppState {
    router: CompiledRouter,
    global_middlewares: Arc<[MiddlewareFn]>,
    di: Arc<Container>,
    max_body_size: usize,
    not_found: HandlerFn,
    on_error: ErrorHandlerFn,
}

/// A validated, immutable app, ready to handle requests.
///
/// Built by [`App::compile`]. The server and [`TestClient`](crate::testing::TestClient)
/// use it internally; call [`CompiledApp::handle`] to dispatch a request yourself.
pub struct CompiledApp {
    state: Arc<AppState>,
}

impl CompiledApp {
    /// Handles an HTTP request directly in memory (no TCP).
    pub async fn handle(&self, req: Request<Bytes>) -> Response {
        let (parts, body) = req.into_parts();
        if body.len() > self.state.max_body_size {
            return payload_too_large();
        }
        let is_head = parts.method == Method::HEAD;
        let mut res = dispatch(parts, body, Arc::clone(&self.state)).await;
        if is_head {
            // Same as the real server: a HEAD response has no body.
            *res.body_mut() = Body::empty();
        }
        res
    }
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    /// Creates an empty app with the default settings.
    pub fn new() -> Self {
        Self {
            router: Router::default(),
            middlewares: Vec::new(),
            di: Container::new(),
            max_body_size: DEFAULT_MAX_BODY_SIZE,
            not_found: None,
            on_error: None,
        }
    }

    /// Handler for unknown routes (like `app.notFound` in Hono). It supports extractors
    /// and runs after the global middleware. Only takes effect on the root App.
    pub fn not_found<H, Args>(&mut self, handler: H) -> &mut Self
    where
        H: Handler<Args>,
    {
        let dependencies = handler.dependencies();
        let wrapped: HandlerFn = Arc::new(move |ctx| handler.call(ctx));
        self.not_found = Some((wrapped, dependencies));
        self
    }

    /// Response used when a handler or middleware panics (like `app.onError` in Hono).
    /// Domain errors are returned as `Result` + `IntoResponse` and never reach this.
    /// Only takes effect on the root App.
    pub fn on_error<F>(&mut self, handler: F) -> &mut Self
    where
        F: Fn(&ErrorInfo) -> Response + Send + Sync + 'static,
    {
        self.on_error = Some(Arc::new(handler));
        self
    }

    /// Maximum request body size in bytes (default: 2 MiB).
    /// Larger requests get a 413.
    pub fn max_body_size(&mut self, bytes: usize) -> &mut Self {
        self.max_body_size = bytes;
        self
    }

    /// Registers a service, resolved in handlers with [`Inject<T>`](crate::Inject).
    ///
    /// Panics if `T` is already registered; use [`App::override_arc`] to replace it.
    pub fn provide<T: Send + Sync + 'static>(&mut self, service: T) -> &mut Self {
        self.di.register(service);
        self
    }

    /// Registers an `Arc<T>`, typically a port: `app.provide_arc::<dyn UserRepository>(repo)`.
    ///
    /// `Arc<dyn Port>` and `Arc<Concrete>` are different keys: handlers must ask for the
    /// same type that was registered. Panics if `T` is already registered.
    pub fn provide_arc<T: ?Sized + Send + Sync + 'static>(&mut self, service: Arc<T>) -> &mut Self {
        self.di.register_arc(service);
        self
    }

    /// Replaces an already registered service (e.g. a fake adapter in tests).
    pub fn override_arc<T: ?Sized + Send + Sync + 'static>(
        &mut self,
        service: Arc<T>,
    ) -> &mut Self {
        self.di.override_arc(service);
        self
    }

    /// Adds middleware that runs for every request, including unknown routes
    /// (like `app.use(mw)` in Hono). Middleware runs in registration order.
    pub fn use_middleware<F, Fut>(&mut self, mw: F) -> &mut Self
    where
        F: Fn(Ctx, Next) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Response> + Send + 'static,
    {
        let wrapped: MiddlewareFn = Arc::new(move |ctx, next| Box::pin(mw(ctx, next)));
        self.middlewares.push(MiddlewareEntry {
            pattern: None,
            mw: wrapped,
        });
        self
    }

    /// Middleware that only runs for paths matching `pattern` (like `app.use(path, mw)` in Hono).
    ///
    /// Patterns: `/api/*` (everything below it, including `/api`), `/users/:id`, `*`.
    /// Inside a module, the pattern is relative to the module prefix.
    pub fn use_at<F, Fut>(&mut self, pattern: &str, mw: F) -> &mut Self
    where
        F: Fn(Ctx, Next) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Response> + Send + 'static,
    {
        let wrapped: MiddlewareFn = Arc::new(move |ctx, next| Box::pin(mw(ctx, next)));
        self.middlewares.push(MiddlewareEntry {
            pattern: Some(PathPattern::parse(pattern)),
            mw: wrapped,
        });
        self
    }

    /// Mounts the routes, middleware and services of `sub_app` under `prefix`
    /// (like `app.route(prefix, sub)` in Hono).
    ///
    /// Panics if both apps register the same service type.
    pub fn mount(&mut self, prefix: &str, sub_app: App) -> &mut Self {
        self.router
            .mount(prefix, sub_app.router, sub_app.middlewares);
        self.di.merge(sub_app.di);
        self
    }

    /// Configures `module` on a fresh app and mounts it under [`Module::prefix`].
    pub fn import<M: Module>(&mut self, module: M) -> &mut Self {
        let mut sub_app = App::new();
        module.configure(&mut sub_app);
        self.mount(module.prefix(), sub_app)
    }

    /// Registers `handler` for `method` and `path`.
    ///
    /// Paths use `:name` for a parameter and `*name` for the rest of the path.
    /// Static segments always win over parameters, whatever the registration order.
    pub fn route<H, Args>(&mut self, method: Method, path: &str, handler: H) -> &mut Self
    where
        H: Handler<Args>,
    {
        let dependencies = handler.dependencies();
        let wrapped: HandlerFn = Arc::new(move |ctx| handler.call(ctx));
        self.router.add(method, path, wrapped, dependencies);
        self
    }

    /// Registers a `GET` route (HEAD requests are served by it too).
    pub fn get<H, Args>(&mut self, path: &str, handler: H) -> &mut Self
    where
        H: Handler<Args>,
    {
        self.route(Method::GET, path, handler)
    }

    /// Registers a `POST` route.
    pub fn post<H, Args>(&mut self, path: &str, handler: H) -> &mut Self
    where
        H: Handler<Args>,
    {
        self.route(Method::POST, path, handler)
    }

    /// Registers a `PUT` route.
    pub fn put<H, Args>(&mut self, path: &str, handler: H) -> &mut Self
    where
        H: Handler<Args>,
    {
        self.route(Method::PUT, path, handler)
    }

    /// Registers a `DELETE` route.
    pub fn delete<H, Args>(&mut self, path: &str, handler: H) -> &mut Self
    where
        H: Handler<Args>,
    {
        self.route(Method::DELETE, path, handler)
    }

    /// Registers a `PATCH` route.
    pub fn patch<H, Args>(&mut self, path: &str, handler: H) -> &mut Self
    where
        H: Handler<Args>,
    {
        self.route(Method::PATCH, path, handler)
    }

    /// Rarely needed: HEAD falls back to the GET handler automatically.
    pub fn head<H, Args>(&mut self, path: &str, handler: H) -> &mut Self
    where
        H: Handler<Args>,
    {
        self.route(Method::HEAD, path, handler)
    }

    /// Serves the files in `dir` under `prefix` (like `serveStatic` in Hono).
    ///
    /// `app.serve_static("/assets", "./public")` maps `/assets/css/app.css` to
    /// `./public/css/app.css`; a directory serves its `index.html`. Responses are streamed,
    /// with `Content-Type`, `Content-Length` and an `ETag` (conditional requests get a 304).
    /// Paths with `..`, dotfiles (`.env`, `.git`) and symlinks that leave `dir` get a 404.
    ///
    /// Panics at startup if `dir` does not exist or is not a directory.
    pub fn serve_static(&mut self, prefix: &str, dir: impl AsRef<std::path::Path>) -> &mut Self {
        let root = Arc::new(crate::static_files::canonical_root(dir.as_ref()));
        let base = prefix.trim_end_matches('/');

        let index_root = Arc::clone(&root);
        self.get(if base.is_empty() { "/" } else { base }, move |ctx: Ctx| {
            let root = Arc::clone(&index_root);
            async move { crate::static_files::serve(&root, "", &ctx).await }
        });
        self.get(
            &format!("{base}/*path"),
            move |ctx: Ctx, crate::extract::Path(rel): crate::extract::Path<String>| {
                let root = Arc::clone(&root);
                async move { crate::static_files::serve(&root, &rel, &ctx).await }
            },
        )
    }

    /// Registers an `OPTIONS` route.
    pub fn options<H, Args>(&mut self, path: &str, handler: H) -> &mut Self
    where
        H: Handler<Args>,
    {
        self.route(Method::OPTIONS, path, handler)
    }

    /// Freezes the app. Panics on duplicate or conflicting routes, or when a handler
    /// uses `Inject<T>` for a service nobody registered.
    pub fn compile(self) -> CompiledApp {
        let global: Vec<MiddlewareFn> = self
            .middlewares
            .iter()
            .map(MiddlewareEntry::resolve)
            .collect();
        let router = self.router.compile(&global, &self.di);

        let not_found = match self.not_found {
            Some((handler, dependencies)) => {
                let missing: Vec<&str> = dependencies
                    .iter()
                    .filter(|dep| !self.di.contains(dep))
                    .map(|dep| dep.type_name)
                    .collect();
                if !missing.is_empty() {
                    panic!("Kaze DI: the not_found handler uses unregistered dependencies: {missing:?}");
                }
                handler
            }
            None => {
                let default: HandlerFn = Arc::new(|_ctx| {
                    Box::pin(async { plain_response(StatusCode::NOT_FOUND, "Not Found") })
                });
                default
            }
        };
        let on_error = self.on_error.unwrap_or_else(|| {
            Arc::new(|_info: &ErrorInfo| {
                plain_response(StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error")
            })
        });

        CompiledApp {
            state: Arc::new(AppState {
                router,
                global_middlewares: global.into(),
                di: Arc::new(self.di),
                max_body_size: self.max_body_size,
                not_found,
                on_error,
            }),
        }
    }

    /// Serves the app until Ctrl+C or SIGTERM, then shuts down gracefully.
    pub async fn serve(
        self,
        addr: impl Into<SocketAddr>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        self.serve_with_shutdown(addr, shutdown_signal()).await
    }

    /// Serves the app until `signal` completes. It then stops accepting connections
    /// and waits (up to 30 s) for in-flight requests to finish.
    pub async fn serve_with_shutdown(
        self,
        addr: impl Into<SocketAddr>,
        signal: impl Future<Output = ()>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let addr = addr.into();
        let listener = TcpListener::bind(addr).await?;
        let compiled = Arc::new(self.compile());

        let mut builder = auto::Builder::new(TokioExecutor::new());
        builder
            .http1()
            .timer(TokioTimer::new())
            .header_read_timeout(HEADER_READ_TIMEOUT);
        builder.http2().timer(TokioTimer::new());

        let graceful = GracefulShutdown::new();
        tokio::pin!(signal);

        tracing::info!("Kaze listening on http://{addr}");

        loop {
            tokio::select! {
                accepted = listener.accept() => {
                    let stream = match accepted {
                        Ok((stream, _)) => stream,
                        Err(err) => {
                            // e.g. EMFILE (too many open files): keep the server alive.
                            tracing::warn!(error = %err, "error accepting connection");
                            tokio::time::sleep(Duration::from_millis(100)).await;
                            continue;
                        }
                    };

                    let compiled = Arc::clone(&compiled);
                    let service = service_fn(move |req: Request<Incoming>| {
                        let state = Arc::clone(&compiled.state);
                        async move { Ok::<_, Infallible>(handle_incoming(req, state).await) }
                    });

                    let conn = builder.serve_connection_with_upgrades(TokioIo::new(stream), service);
                    let conn = graceful.watch(conn.into_owned());
                    tokio::spawn(async move {
                        if let Err(err) = conn.await {
                            // Usually a client that went away mid-request: not worth more than debug.
                            tracing::debug!(error = ?err, "connection error");
                        }
                    });
                }
                _ = &mut signal => {
                    tracing::info!("shutting down, waiting for in-flight requests");
                    break;
                }
            }
        }

        drop(listener);
        tokio::select! {
            _ = graceful.shutdown() => {}
            _ = tokio::time::sleep(SHUTDOWN_GRACE_PERIOD) => {
                tracing::warn!("shutdown grace period elapsed, closing remaining connections");
            }
        }
        Ok(())
    }
}

async fn handle_incoming(req: Request<Incoming>, state: Arc<AppState>) -> Response {
    let (parts, incoming) = req.into_parts();
    let limited = Limited::new(incoming, state.max_body_size);

    let body = match tokio::time::timeout(BODY_READ_TIMEOUT, limited.collect()).await {
        Ok(Ok(collected)) => collected.to_bytes(),
        Ok(Err(err)) if err.downcast_ref::<LengthLimitError>().is_some() => {
            return payload_too_large()
        }
        Ok(Err(_)) => return plain_response(StatusCode::BAD_REQUEST, "Failed to read body"),
        Err(_) => return plain_response(StatusCode::REQUEST_TIMEOUT, "Request Timeout"),
    };

    dispatch(parts, body, state).await
}

async fn dispatch(parts: http::request::Parts, body: Bytes, state: Arc<AppState>) -> Response {
    let (handler, middlewares, params) =
        match state.router.match_route(&parts.method, parts.uri.path()) {
            RouteMatch::Found {
                handler,
                middlewares,
                params,
            } => (handler, middlewares, params),
            RouteMatch::MethodNotAllowed { allow } => (
                method_not_allowed(allow),
                Arc::clone(&state.global_middlewares),
                Vec::new(),
            ),
            RouteMatch::NotFound => (
                Arc::clone(&state.not_found),
                Arc::clone(&state.global_middlewares),
                Vec::new(),
            ),
        };

    let method = parts.method.clone();
    let path = parts.uri.path().to_string();
    let ctx = Ctx::new(parts, body, params, Arc::clone(&state.di));

    // The async block is lazy, so extractors, middleware and the handler all run
    // inside catch_unwind: any panic becomes a 500.
    let run = async move { Next::new(middlewares, handler).run(ctx).await };
    match AssertUnwindSafe(run).catch_unwind().await {
        Ok(res) => res,
        Err(payload) => {
            let info = ErrorInfo {
                method,
                path,
                message: panic_message(&payload).to_string(),
            };
            tracing::error!(
                method = %info.method,
                path = %info.path,
                "panic in handler: {}",
                info.message
            );
            // If on_error itself panics, fall back to a generic 500.
            std::panic::catch_unwind(AssertUnwindSafe(|| (state.on_error)(&info))).unwrap_or_else(
                |_| plain_response(StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error"),
            )
        }
    }
}

fn method_not_allowed(allow: String) -> HandlerFn {
    Arc::new(move |_ctx| {
        let allow = allow.clone();
        Box::pin(async move {
            let mut res = plain_response(StatusCode::METHOD_NOT_ALLOWED, "Method Not Allowed");
            if let Ok(value) = HeaderValue::from_str(&allow) {
                res.headers_mut().insert(header::ALLOW, value);
            }
            res
        })
    })
}

fn payload_too_large() -> Response {
    plain_response(StatusCode::PAYLOAD_TOO_LARGE, "Payload Too Large")
}

fn panic_message(payload: &Box<dyn Any + Send>) -> &str {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("<no message>")
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}
