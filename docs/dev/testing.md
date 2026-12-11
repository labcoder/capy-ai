# Testing

The suite is offline and deterministic: no test talks to `api.capy.ai`, opens a
real terminal, or depends on wall-clock timing beyond short retry delays.

## Run everything

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
node --test "scripts/release/*.test.mjs"
```

Useful narrower commands:

```sh
cargo test -p capy-api                          # library only
cargo test -p capy-ai --test tui_mission         # one integration test file
cargo test -p capy-api sse_parser                # tests whose name matches
cargo test --workspace -- --nocapture            # keep stdout
```

## Where tests live

**Inline unit tests** (`#[cfg(test)]` next to the code) cover pure logic:
`config.rs` (path and project resolution with injected env), `exit.rs`
(ApiError → exit code), `output.rs` (formatting and non-finite credits),
`doctor.rs`, `messages.rs`, `cmd/mod.rs`, `rex/{installer,lua,mod}.rs`,
`term/guard.rs`, `tui/{dither,osc_sync,theme}.rs`, and
`tui/widgets/code_block.rs`.

**Integration tests** in `crates/*/tests/`:

| File | Covers |
| --- | --- |
| `capy-api/tests/http_client.rs` | URL building, headers, JSON bodies, retry/backoff, `Retry-After`, presigned upload/download, size caps against a local `TcpListener` stub |
| `capy-api/tests/models_and_auth.rs` | Lenient deserialization, `Unknown` enum fallbacks, `"Infinity"`/`NaN` usage floats, `ApiKey` validation and redaction |
| `capy-api/tests/sse_parser_and_reducer.rs` | SSE framing (CRLF/LF, split UTF-8, oversized buffers, retry/id) and reducer contracts (tool-call settlement, dedup, subagents) |
| `capy-api/tests/sse_stream.rs` | `EventStream` against a stub server: `Last-Event-ID` resume, reconnect budget, 429 backoff, `wait_for_run_completion` |
| `capy-api/tests/issues_reviews_usage.rs` | Issue, review, and usage endpoints against a stub server |
| `capy-cli/tests/cli.rs` | The shipped binary: `--version` and `--help` exit cleanly |
| `capy-cli/tests/cli_commands.rs` | End-to-end command behavior of the `capy` binary against a local mock API, with a temp `CAPY_CONFIG` |
| `capy-cli/tests/rex_integration.rs` | `capy rex install/uninstall/status` on real temp directories: idempotent markers, user lines preserved verbatim, symlink and modified-file refusals |
| `capy-cli/tests/term_protocols.rs` | OSC 7501/7577/8/52 encoding, bounds, sanitization, privacy defaults |
| `capy-cli/tests/tui_attach.rs` | `capy attach` state machine, keymap, image protocol selection, motion, `Osc8Backend`, widget rendering via `TestBackend` |
| `capy-cli/tests/tui_mission.rs` | Mission Control state machine, views, focus routing, badge math, rendering via `TestBackend` |

**Release scripts** have their own Node test suite:
`scripts/release/*.test.mjs` for version cutting, npm staging, Homebrew formula
rendering, and the install scripts.

## How the fakes work

- **HTTP:** each test file has a small `TcpListener` stub server on
  `127.0.0.1:0`. It records method, path, headers, and body, and replays a queue
  of canned responses, including SSE bodies. Tests point the client or binary
  at it with `CAPY_API_BASE_URL` (or `CapyClientBuilder::base_url`).
- **Terminal:** TUI contracts run through Ratatui's `TestBackend` and inspect
  the resulting `Buffer`; key handling is tested by calling `map_key` / `reduce`
  with constructed `KeyEvent`s.
- **Filesystem:** Rex tests use unique directories under `std::env::temp_dir()`
  and pass `--path`, never the real user config.
- **Binary:** end-to-end tests spawn `env!("CARGO_BIN_EXE_capy")` so they test
  the same artifact a user installs, with an isolated `CAPY_CONFIG`.

## What we test, and what we do not

We test contracts a user can feel: wire formats, parsers, reducers, protocol
encoding, exit codes, file-writing safety, and TUI state transitions.

We deliberately do not test private helpers in isolation, pixel-exact layout,
or anything that would break when a widget is reordered. Snapshots are not used:
the TUI assertions check semantic content (text present, focus moved, a modal
opened), not an exact frame.

## CI matrix

`.github/workflows/ci.yml` runs on every push to `main` and every pull request:

- **`fmt, clippy, test`** on `ubuntu-latest`: formatting, clippy with
  `-D warnings`, the workspace test suite, and the release-script Node tests.
- **`test (macos-latest)`** and **`test (windows-latest)`**: the workspace test
  suite plus the release-script tests, catching platform path, line-ending, and
  process-handling differences.

Windows and macOS run the same tests as Linux; nothing is `#[cfg(unix)]`-only
unless the behavior itself is Unix-only (file permissions, for example).
