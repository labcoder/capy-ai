# AGENTS.md

Guidance for coding agents working in this repository.

## Workspace

- `crates/capy-api` — library: async HTTP/SSE client for `api.capy.ai`. No terminal code, no `clap`, no color.
- `crates/capy-cli` — binary crate `capy-ai`, binary name `capy`. Owns argument parsing, output, and the TUI.
- Keep the crate named `capy-ai` and the binary named `capy`; both are published contracts.

## Commands

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run --bin capy -- --help
```

All three checks must pass before a pull request. CI enforces them.

## Rules

- **Conventional Commits** for every commit (`feat:`, `fix:`, `refactor:`, `test:`, `docs:`, `chore:`).
- **Single Responsibility Principle**: one crate, module, or file owns one job. Split before it grows bloated.
- **Ponytail**: make the smallest change that fully solves the task. Skip speculative abstraction, options, and "for later" code; say what you skipped.
- **Critical tests only**: cover real contracts — parsers, reducers, protocol framing, serialization edge cases. No tautological or implementation-coupled tests.
- **Dependency hygiene**: prefer `default-features = false`; avoid crates that pull in C/cmake toolchains. Use `rustls` + `ring`, never `aws-lc-rs`.
