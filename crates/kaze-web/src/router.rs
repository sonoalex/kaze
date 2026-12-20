//! Route registration and matching, built on `matchit`.

use crate::di::{Container, Dependency};
use crate::middleware::{HandlerFn, MiddlewareEntry, MiddlewareFn};
use http::Method;
use percent_encoding::percent_decode_str;
use std::collections::HashMap;
use std::sync::Arc;

/// Path parameters in the order they appear in the pattern.
pub type Params = Vec<(String, String)>;

struct Route {
    method: Method,
    /// Segments in Kaze syntax (`users`, `:id`, `*rest`).
    segments: Vec<String>,
    handler: HandlerFn,
    middlewares: Vec<MiddlewareEntry>,
    dependencies: Vec<Dependency>,
}

/// Router under construction: collects routes and mounts.
#[derive(Default)]
pub struct Router {
    routes: Vec<Route>,
}

impl Router {
    fn split(pattern: &str) -> Vec<String> {
        pattern
            .split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    }

    /// Translates Kaze segments (`:id`, `*rest`) into matchit syntax (`{id}`, `{*rest}`).
    fn to_matchit(segments: &[String]) -> String {
        if segments.is_empty() {
            return "/".to_string();
        }
        let mut out = String::new();
        for seg in segments {
            out.push('/');
            if let Some(name) = seg.strip_prefix(':') {
                out.push('{');
                out.push_str(name);
                out.push('}');
            } else if let Some(name) = seg.strip_prefix('*') {
                out.push_str("{*");
                out.push_str(name);
                out.push('}');
            } else {
                out.push_str(seg);
            }
        }
        out
    }

    /// Adds a route. Prefer the [`App`](crate::App) methods (`get`, `post`, ...).
    pub fn add(
        &mut self,
        method: Method,
        pattern: &str,
        handler: HandlerFn,
        dependencies: Vec<Dependency>,
    ) {
        self.routes.push(Route {
            method,
            segments: Self::split(pattern),
            handler,
            middlewares: Vec::new(),
            dependencies,
        });
    }

    /// Mounts every route of a sub-router, prepending the prefix and its middleware.
    /// Patterns of `use_at` middleware get the prefix too.
    pub(crate) fn mount(
        &mut self,
        prefix: &str,
        child: Router,
        child_middlewares: Vec<MiddlewareEntry>,
    ) {
        let prefix_segments = Self::split(prefix);
        for mut route in child.routes {
            let mut segments = prefix_segments.clone();
            segments.extend(route.segments);
            route.segments = segments;

            route.middlewares = child_middlewares
                .iter()
                .chain(route.middlewares.iter())
                .map(|entry| entry.prefixed(prefix))
                .collect();

            self.routes.push(route);
        }
    }

    /// Builds the route tree and precompiles the middleware chain (global + group) once.
    ///
    /// Panics at startup (fail fast) on duplicate or conflicting routes,
    /// or when a handler injects a dependency that is not in `di`.
    pub(crate) fn compile(
        self,
        global_middlewares: &[MiddlewareFn],
        di: &Container,
    ) -> CompiledRouter {
        let missing: Vec<String> = self
            .routes
            .iter()
            .flat_map(|route| {
                route
                    .dependencies
                    .iter()
                    .filter(|dep| !di.contains(dep))
                    .map(|dep| {
                        format!(
                            "  {} {} -> Inject<{}>",
                            route.method,
                            Self::to_matchit(&route.segments),
                            dep.type_name
                        )
                    })
            })
            .collect();
        if !missing.is_empty() {
            panic!(
                "Kaze DI: unregistered dependencies (add them with provide/provide_arc):\n{}",
                missing.join("\n")
            );
        }

        let mut matcher = matchit::Router::new();
        let mut entries: Vec<Entry> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();

        for route in self.routes {
            let path = Self::to_matchit(&route.segments);
            let idx = match index.get(&path) {
                Some(&idx) => idx,
                None => {
                    let idx = entries.len();
                    if let Err(err) = matcher.insert(path.clone(), idx) {
                        panic!("Kaze: route `{path}` is invalid or conflicts with another route: {err}");
                    }
                    entries.push(Entry::default());
                    index.insert(path.clone(), idx);
                    idx
                }
            };

            let entry = &mut entries[idx];
            if entry.methods.iter().any(|(m, _, _)| *m == route.method) {
                panic!("Kaze: duplicate route {} {}", route.method, path);
            }

            let mut full = Vec::with_capacity(global_middlewares.len() + route.middlewares.len());
            full.extend_from_slice(global_middlewares);
            full.extend(route.middlewares.iter().map(MiddlewareEntry::resolve));
            entry
                .methods
                .push((route.method, route.handler, Arc::from(full)));
        }

        for entry in &mut entries {
            let mut allow: Vec<&str> = entry.methods.iter().map(|(m, _, _)| m.as_str()).collect();
            let has = |m: &Method| entry.methods.iter().any(|(x, _, _)| x == m);
            if has(&Method::GET) && !has(&Method::HEAD) {
                allow.push("HEAD");
            }
            entry.allow = allow.join(", ");
        }

        CompiledRouter { matcher, entries }
    }
}

#[derive(Default)]
struct Entry {
    methods: Vec<(Method, HandlerFn, Arc<[MiddlewareFn]>)>,
    /// Precomputed value for the `Allow` header of 405 responses.
    allow: String,
}

pub(crate) enum RouteMatch {
    Found {
        handler: HandlerFn,
        middlewares: Arc<[MiddlewareFn]>,
        params: Params,
    },
    MethodNotAllowed {
        allow: String,
    },
    NotFound,
}

/// Immutable router, ready to serve requests.
pub(crate) struct CompiledRouter {
    matcher: matchit::Router<usize>,
    entries: Vec<Entry>,
}

impl CompiledRouter {
    pub(crate) fn match_route(&self, method: &Method, path: &str) -> RouteMatch {
        // Tolerate a trailing slash: `/users/` == `/users`.
        let path = path.trim_end_matches('/');
        let path = if path.is_empty() { "/" } else { path };

        let Ok(hit) = self.matcher.at(path) else {
            return RouteMatch::NotFound;
        };
        let entry = &self.entries[*hit.value];

        // HEAD falls back to the GET handler (the body is dropped when sending).
        let found = entry
            .methods
            .iter()
            .find(|(m, _, _)| m == method)
            .or_else(|| {
                (*method == Method::HEAD)
                    .then(|| entry.methods.iter().find(|(m, _, _)| *m == Method::GET))
                    .flatten()
            });

        match found {
            Some((_, handler, middlewares)) => RouteMatch::Found {
                handler: Arc::clone(handler),
                middlewares: Arc::clone(middlewares),
                params: hit
                    .params
                    .iter()
                    .map(|(k, v)| {
                        (
                            k.to_string(),
                            percent_decode_str(v).decode_utf8_lossy().into_owned(),
                        )
                    })
                    .collect(),
            },
            None => RouteMatch::MethodNotAllowed {
                allow: entry.allow.clone(),
            },
        }
    }
}
