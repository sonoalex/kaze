# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html). Until `1.0`, a minor version (`0.x`) may contain breaking changes.

## [Unreleased]

## [0.1.0] - Unreleased

First public release, published on crates.io as `kaze-web` (imported as `kaze`) and `kaze-testdb`.

### Added

- `App` builder with Hono-style routing: `get`, `post`, `put`, `delete`, `patch`, `head`, `options` and `route`, path parameters (`:id`) and catch-alls (`*rest`).
- Routing built on `matchit`: static routes win over dynamic ones, parameters are percent-decoded, a wrong method gets a 405 with an `Allow` header, and HEAD falls back to GET.
- Typed extractors: `Path<T>` (single value, tuple or struct), `Json<T>`, `Inject<T>` and `Scoped<T>`, plus the `FromCtx` trait for custom ones.
- `Ctx` response helpers (`text`, `json`, `html`, `empty`, `respond` and their `status_*` variants) and free functions (`json_response`, `plain_response`, `html_response`, `empty_response`, `raw_response`).
- `IntoResponse` for `Response`, `Result<T, E>`, `StatusCode`, `String`, `&'static str`, `Json<T>`, `Html<T>` and `(StatusCode, R)`.
- Onion-style middleware with `use_middleware`, and path-scoped middleware with `use_at("/api/*", mw)`.
- Type-based dependency injection with support for `Arc<dyn Trait>`, request-scoped values via `ctx.set`, and `Module`s mounted under a prefix with `import` / `mount`.
- Startup validation in `App::compile`: conflicting or duplicate routes, missing dependencies and duplicate registrations panic with a message that explains the fix.
- Streaming responses and Server-Sent Events: `ctx.stream`, `ctx.stream_text`, `ctx.stream_sse`, with client disconnect detection.
- `serve_static` with streaming, `ETag` / 304, and protection against path traversal, dotfiles and symlinks that escape the root.
- Hardened server: HTTP/1 and HTTP/2, request body limit (413), header and body timeouts, panics turned into a 500 via `on_error`, custom `not_found`, graceful shutdown on Ctrl+C / SIGTERM.
- Logging through `tracing`.
- In-memory `TestClient` for tests without sockets.
- `kaze-testdb`: a throwaway PostgreSQL database per test (`TestDb::run`) and the `Fixture` trait.

[Unreleased]: https://github.com/sonoalex/kaze/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/sonoalex/kaze/releases/tag/v0.1.0
