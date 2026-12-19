# Contributing to Kaze

Thanks for your interest in Kaze! Bug reports, docs fixes, examples, benchmarks and code are all welcome.

## Where to start

- Issues labelled [`good first issue`](https://github.com/sonoalex/kaze/labels/good%20first%20issue) are small and well scoped.
- Issues labelled [`help wanted`](https://github.com/sonoalex/kaze/labels/help%20wanted) are bigger pieces we would love help with.
- The [roadmap](README.md#project-status) lists larger features. Please open an issue to discuss the design before starting on one of those.

### Help we are looking for

- Bug reports with a minimal reproduction.
- Documentation: clearer explanations, more examples in `crates/kaze-web/examples/`, typo fixes.
- New `IntoResponse` impls, extractors and response helpers that match Hono's API.
- Benchmark scenarios in `benchmarks/`.
- Feedback from people coming from Hono, axum or actix-web: what felt surprising?

### What we will probably decline

- A database dependency in the `kaze` crate. It must stay database-agnostic; DB helpers belong in `kaze-testdb` or the example app.
- Order-dependent route matching. Static routes always win over dynamic ones, by design.
- Changes that raise the MSRV (Rust 1.85) without a strong reason.

## Development setup

You need Rust 1.85 or newer, or just Docker.

```bash
# Core only, no database needed
cargo test -p kaze-web

# Everything, including end-to-end tests with throwaway PostgreSQL databases
docker compose up -d postgres
cargo test --workspace

# Or run the whole suite inside Docker
docker compose up --build
docker compose exec app cargo test
```

The end-to-end tests read `TEST_DATABASE_ADMIN_URL` (default `postgres://postgres:postgres@localhost:5432/postgres`). It must be able to `CREATE DATABASE`.

[`CLAUDE.md`](CLAUDE.md) describes how the code is put together: the build and serve phases, routing rules, DI and static file security. Read it before changing the core.

## Before opening a pull request

CI runs these checks, and all of them must pass:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Also:

- **Tests.** Every bug fix in the core gets a regression test in `crates/kaze-web/tests/regressions.rs`. Hono-parity features go in `tests/hono_features.rs`, and response helpers / static files in `tests/responses.rs`.
- **Startup panics** start with `Kaze:` or `Kaze DI:` and tell the user how to fix the problem. Tests match on these messages, so update both together.
- **Dependencies.** When updating `Cargo.lock`, resolve with `CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS=fallback` so the lockfile stays compatible with Rust 1.85.
- **Language.** Code, comments, docs and messages are in English.
- **Commits.** Use an imperative subject line ("Add X", "Fix Y").

## Pull request process

1. Fork the repository and create a branch: `git checkout -b my-change`.
2. Make your change with tests.
3. Open a pull request that explains what you changed and why. Link the issue it closes, if there is one.
4. A maintainer will review it. Small PRs are reviewed faster.

## Reporting security issues

Please do not open a public issue for vulnerabilities. See [SECURITY.md](SECURITY.md).

## Code of conduct

This project follows the [Contributor Covenant](CODE_OF_CONDUCT.md). By participating you agree to uphold it.

## License

Unless you explicitly state otherwise, any contribution you intentionally submit for inclusion in Kaze, as defined in the Apache-2.0 license, is dual licensed under MIT OR Apache-2.0, without any additional terms or conditions.
