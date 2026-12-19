## What and why

<!-- What does this change, and why? Link the issue it closes: "Closes #123". -->

## Checklist

- [ ] `cargo fmt --all --check` passes
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes
- [ ] `cargo test --workspace` passes
- [ ] Tests added (core bug fixes get a regression test in `crates/kaze-web/tests/regressions.rs`)
- [ ] README / docs updated if the public API changed
- [ ] No new MSRV requirement beyond Rust 1.85
