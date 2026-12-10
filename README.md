# capy-ai

An unofficial CLI and terminal UI for [Capy AI](https://capy.ai), written in Rust.

`capy` talks to the Capy public API from your terminal: browse projects, captains
and crews, read and send thread messages, stream live agent output, and — with
`capy attach` — sit in a single thread as a live pane next to your editor.

> **Status: early v0.1 development.** The workspace, CI, and documentation
> structure are in place; the API client, commands, and TUI are being built
> milestone by milestone. Nothing below is usable yet unless it says otherwise.

Not affiliated with Capy. Built because a terminal is a good place to work.

## Planned installs

None of these are live yet. They are the intended distribution paths:

```sh
cargo install capy-ai        # crates.io, builds the `capy` binary
brew install labcoder/tap/capy-ai
npm install -g @capy-ai/cli  # platform binaries via optionalDependencies
```

## Quickstart

Once the first release ships:

```sh
capy auth login                 # store an API key in ~/.config/capy/config.toml
capy projects ls                # see what you have access to
capy threads ls --needs-you     # what is waiting on you
capy send REXC-3 "Ship it"      # message a thread
capy attach REXC-3              # live pane: transcript + composer, one thread
```

Today the binary only answers `--version` and `--help`.

## Repository layout

```
crates/capy-api/   pure async HTTP + SSE client for api.capy.ai (no terminal code)
crates/capy-cli/   the `capy` binary: CLI parsing, rendering, TUI, Rex integration
docs/user/         user-facing documentation
docs/dev/          architecture notes and design decisions
```

The crate name stays `capy-ai` (shipping the `capy` binary) so `cargo install
capy-ai` keeps working, even though the source lives in `crates/capy-cli`.

## Developing

Requires the stable toolchain pinned in `rust-toolchain.toml`, with `rustfmt`
and `clippy` components.

```sh
cargo build --workspace
cargo fmt --all                    # format
cargo fmt --all -- --check         # verify formatting
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run --bin capy -- --help
```

CI runs the same three checks on every push to `main` and every pull request.
Commits follow [Conventional Commits](https://www.conventionalcommits.org/).

## Documentation

- [User guide](docs/user/README.md) — how `capy` works and what each command does.
- [Architecture](docs/dev/architecture.md) — crate boundaries, data flow, and
  the decisions behind them.

## License

MIT — see [LICENSE](LICENSE).
