//! The middleware chain ([`Next`]) and the boxed function types it is made of.

use crate::context::{Ctx, Response};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// A boxed, `Send` future.
pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;
/// A type-erased handler.
pub type HandlerFn = Arc<dyn Fn(Ctx) -> BoxFuture<Response> + Send + Sync>;
/// A type-erased middleware.
pub type MiddlewareFn = Arc<dyn Fn(Ctx, Next) -> BoxFuture<Response> + Send + Sync>;

/// The rest of the middleware chain, ending with the route handler.
///
/// Call [`Next::run`] to continue; skip it to answer early (for example with a 401).
pub struct Next {
    middlewares: Arc<[MiddlewareFn]>,
    index: usize,
    handler: HandlerFn,
}

impl Next {
    pub(crate) fn new(middlewares: Arc<[MiddlewareFn]>, handler: HandlerFn) -> Self {
        Self {
            middlewares,
            index: 0,
            handler,
        }
    }

    /// Runs the next middleware, or the handler if this was the last one.
    pub fn run(self, ctx: Ctx) -> BoxFuture<Response> {
        if let Some(mw) = self.middlewares.get(self.index).cloned() {
            let next = Next {
                middlewares: Arc::clone(&self.middlewares),
                index: self.index + 1,
                handler: self.handler,
            };
            mw(ctx, next)
        } else {
            (self.handler)(ctx)
        }
    }
}

// --- Path-scoped middleware (`app.use_at("/api/*", mw)`, like `app.use(path, mw)` in Hono) ---

#[derive(Clone, Debug)]
enum PatternSegment {
    Static(String),
    Param,
    Wildcard,
}

/// Path pattern for middleware: `/api/*`, `/users/:id`, `*`.
///
/// A trailing `*` matches zero or more segments (`/api/*` covers `/api` and everything below it).
#[derive(Clone, Debug)]
pub(crate) struct PathPattern(Vec<PatternSegment>);

impl PathPattern {
    pub(crate) fn parse(pattern: &str) -> Self {
        let raw: Vec<&str> = pattern.split('/').filter(|s| !s.is_empty()).collect();
        let segments = raw
            .iter()
            .enumerate()
            .map(|(i, seg)| match *seg {
                "*" if i + 1 == raw.len() => PatternSegment::Wildcard,
                "*" => panic!("Kaze: `*` can only appear at the end of the pattern `{pattern}`"),
                s if s.starts_with(':') || (s.starts_with('{') && s.ends_with('}')) => {
                    PatternSegment::Param
                }
                s => PatternSegment::Static(s.to_string()),
            })
            .collect();
        Self(segments)
    }

    /// Prepends the mount prefix of a sub-app / module.
    pub(crate) fn prefixed(&self, prefix: &str) -> Self {
        let mut segments = Self::parse(prefix).0;
        segments.extend(self.0.iter().cloned());
        Self(segments)
    }

    pub(crate) fn matches(&self, path: &str) -> bool {
        let mut parts = path.split('/').filter(|s| !s.is_empty());
        for segment in &self.0 {
            match segment {
                PatternSegment::Wildcard => return true,
                PatternSegment::Param => {
                    if parts.next().is_none() {
                        return false;
                    }
                }
                PatternSegment::Static(expected) => {
                    if parts.next() != Some(expected.as_str()) {
                        return false;
                    }
                }
            }
        }
        parts.next().is_none()
    }
}

/// A registered middleware, optionally scoped to a path pattern.
#[derive(Clone)]
pub(crate) struct MiddlewareEntry {
    pub(crate) pattern: Option<PathPattern>,
    pub(crate) mw: MiddlewareFn,
}

impl MiddlewareEntry {
    pub(crate) fn prefixed(&self, prefix: &str) -> Self {
        Self {
            pattern: self.pattern.as_ref().map(|p| p.prefixed(prefix)),
            mw: Arc::clone(&self.mw),
        }
    }

    /// Turns the entry into a runnable middleware; with a pattern, it is checked on every request.
    pub(crate) fn resolve(&self) -> MiddlewareFn {
        match &self.pattern {
            None => Arc::clone(&self.mw),
            Some(pattern) => {
                let pattern = pattern.clone();
                let mw = Arc::clone(&self.mw);
                Arc::new(move |ctx: Ctx, next: Next| {
                    if pattern.matches(ctx.path()) {
                        mw(ctx, next)
                    } else {
                        next.run(ctx)
                    }
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PathPattern;

    #[test]
    fn pattern_matching() {
        let api = PathPattern::parse("/api/*");
        assert!(api.matches("/api"));
        assert!(api.matches("/api/users/1"));
        assert!(!api.matches("/apix"));
        assert!(!api.matches("/health"));

        let user = PathPattern::parse("/users/:id");
        assert!(user.matches("/users/7/"));
        assert!(!user.matches("/users"));
        assert!(!user.matches("/users/7/posts"));

        assert!(PathPattern::parse("*").matches("/anything/at/all"));
        assert!(PathPattern::parse("/admin/*")
            .prefixed("/api/v1")
            .matches("/api/v1/admin/x"));
    }
}
