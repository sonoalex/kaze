//! Extractors ([`Path`], [`Json`], [`Inject`], [`Scoped`]) and the [`Handler`] trait.

use crate::context::{Ctx, IntoResponse, Response};
use crate::di::Dependency;
use crate::middleware::BoxFuture;
use http::StatusCode;
use serde::de::DeserializeOwned;
use std::future::Future;
use std::ops::Deref;
use std::sync::Arc;

/// Builds a handler argument from the request.
///
/// Extractors run synchronously, in order, before the handler. Returning `Err` stops
/// the request and sends that response instead (for example a 400).
pub trait FromCtx: Sized {
    /// Extracts the value, or returns the response to send instead.
    fn from_ctx(ctx: &Ctx) -> Result<Self, Response>;

    /// Container dependency this extractor needs, so it can be checked at startup.
    fn dependency() -> Option<Dependency> {
        None
    }
}

// --- Extractor: dependency injection (supports ?Sized / trait objects) ---

/// A service registered on the App (`provide` / `provide_arc`).
///
/// Checked at startup: if it is missing, `App::compile` panics and names the affected route.
/// Middleware can override it for a single request with `ctx.set`.
pub struct Inject<T: ?Sized>(pub Arc<T>);

impl<T: ?Sized> Deref for Inject<T> {
    type Target = T;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<T: ?Sized + Send + Sync + 'static> FromCtx for Inject<T> {
    fn from_ctx(ctx: &Ctx) -> Result<Self, Response> {
        ctx.get::<T>()
            .map(Inject)
            .ok_or_else(|| missing_dependency::<T>(ctx))
    }

    fn dependency() -> Option<Dependency> {
        Some(Dependency::of::<T>())
    }
}

// --- Extractor: request-scoped value ---

/// A value that middleware puts on the request with `ctx.set` (authenticated user, tenant...).
///
/// Not checked at startup, because it only exists while a request is being handled.
pub struct Scoped<T: ?Sized>(pub Arc<T>);

impl<T: ?Sized> Deref for Scoped<T> {
    type Target = T;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<T: ?Sized + Send + Sync + 'static> FromCtx for Scoped<T> {
    fn from_ctx(ctx: &Ctx) -> Result<Self, Response> {
        ctx.get::<T>()
            .map(Scoped)
            .ok_or_else(|| missing_dependency::<T>(ctx))
    }
}

/// The details (the type name) go to the log, never to the client.
fn missing_dependency<T: ?Sized>(ctx: &Ctx) -> Response {
    tracing::error!(
        method = %ctx.method(),
        path = ctx.path(),
        "`{}` is not available: register it on the App or set it in middleware",
        std::any::type_name::<T>()
    );
    ctx.status_text(StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error")
}

// --- Extractor: Body JSON ---

/// JSON body. As an extractor it parses the request; as a return value it
/// serializes a `200 OK` response (combine with a status: `(StatusCode::CREATED, Json(v))`).
pub struct Json<T>(pub T);

impl<T: serde::Serialize> IntoResponse for Json<T> {
    fn into_response(self) -> Response {
        crate::context::json_response(StatusCode::OK, &self.0)
    }
}

impl<T: DeserializeOwned> FromCtx for Json<T> {
    fn from_ctx(ctx: &Ctx) -> Result<Self, Response> {
        ctx.body_json::<T>().map(Json).map_err(|e| {
            ctx.status_json(
                StatusCode::BAD_REQUEST,
                &serde_json::json!({ "error": "Invalid JSON", "detail": e.to_string() }),
            )
        })
    }
}

// --- Extractor: path parameters ---

/// - `Path<i64>`: a single parameter.
/// - `Path<(String, i64)>`: several parameters, by position.
/// - `Path<MyStruct>`: several parameters, by name.
pub struct Path<T>(pub T);

impl<T: DeserializeOwned> FromCtx for Path<T> {
    fn from_ctx(ctx: &Ctx) -> Result<Self, Response> {
        crate::path_de::from_params(ctx.params())
            .map(Path)
            .map_err(|e| {
                ctx.status_json(
                StatusCode::BAD_REQUEST,
                &serde_json::json!({ "error": "Invalid path parameter", "detail": e.to_string() }),
            )
            })
    }
}

// --- Generic Handler trait ---

/// An async function that can handle a request: `Ctx` first, then up to four
/// [`FromCtx`] extractors, returning any [`IntoResponse`].
///
/// It is implemented for you; `Args` only exists to tell the implementations apart.
pub trait Handler<Args>: Send + Sync + 'static {
    /// Runs the extractors, then the handler.
    fn call(&self, ctx: Ctx) -> BoxFuture<Response>;

    /// Container dependencies required by the handler's extractors.
    fn dependencies(&self) -> Vec<Dependency> {
        Vec::new()
    }
}

impl<F, Fut, R> Handler<((), R)> for F
where
    F: Fn(Ctx) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = R> + Send + 'static,
    R: IntoResponse + 'static,
{
    fn call(&self, ctx: Ctx) -> BoxFuture<Response> {
        let fut = (self)(ctx);
        Box::pin(async move { fut.await.into_response() })
    }
}

macro_rules! impl_handler {
    ( $( $name:ident ),+ ) => {
        impl<F, Fut, R, $( $name ),+> Handler<(( $( $name, )+ ), R)> for F
        where
            F: Fn(Ctx, $( $name ),+) -> Fut + Send + Sync + 'static,
            Fut: Future<Output = R> + Send + 'static,
            R: IntoResponse + 'static,
            $( $name: FromCtx + Send + 'static ),+
        {
            #[allow(non_snake_case)]
            fn call(&self, ctx: Ctx) -> BoxFuture<Response> {
                $(
                    let $name = match $name::from_ctx(&ctx) {
                        Ok(val) => val,
                        Err(res) => return Box::pin(async move { res }),
                    };
                )+
                let fut = (self)(ctx, $( $name ),+);
                Box::pin(async move { fut.await.into_response() })
            }

            fn dependencies(&self) -> Vec<Dependency> {
                [$( $name::dependency() ),+].into_iter().flatten().collect()
            }
        }
    };
}

impl_handler!(T1);
impl_handler!(T1, T2);
impl_handler!(T1, T2, T3);
impl_handler!(T1, T2, T3, T4);
