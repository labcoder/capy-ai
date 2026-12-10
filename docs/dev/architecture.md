# Architecture

`capy` is a Cargo workspace with two crates and one rule between them: the
network client knows nothing about terminals, and the binary owns every byte it
prints.

> **Status: v0.2.0 complete (`capy-api` + CLI + `capy attach` + `capy tui` + `capy rex`).**
> Both crates are implemented end-to-end with zero C dependencies: `capy-api`
> covers projects, captains, threads, messages, files, subagents, issues, reviews,
> usage, and SSE streaming; `capy-cli` ships all CLI subcommands (including
> `issues`, `reviews`, `usage`), `capy attach`, `capy tui` (Captains & Crew
> tree, Inbox, inline Kitty Graphics / half-blocks, and Snapshot Project Overview),
> and `capy rex install|uninstall|status`.

## Crates

| Crate | Kind | Responsibility |
| --- | --- | --- |
| `capy-api` | library | Auth, HTTP requests, response models, pagination, retries, SSE reduction. `reqwest` + `serde`. |
| `capy-cli` (package `capy-ai`, binary `capy`) | binary | Argument parsing, output formatting, TUI, terminal protocols, `capy rex` file writes. |

```mermaid
graph TD
    bin["capy-cli<br/>(binary: capy)"] -->|depends on| api["capy-api<br/>(library)"]
    bin --> clap["clap (derive)"]
    bin --> tui["ratatui + crossterm + tachyonfx<br/>ratatui-image + tui-markdown"]
    bin --> cmd["cmd/ (projects, captains, threads,<br/>issues, reviews, usage, rex)"]
    bin --> mission["tui/mission/ (1 Captains, 2 Inbox,<br/>3 Overview, 1+1 SSE budget)"]
    api --> reqwest["reqwest<br/>rustls + ring"]
    api --> endpoints["endpoints/ + models/<br/>(issues, reviews, usage, sse)"]
    api --> serde["serde / serde_json"]
    api --> error["thiserror"]
```

The dependency arrow never points the other way: `capy-api` does not link
`ratatui`, `crossterm`, or `clap`, so it stays usable from scripts, other
binaries, and tests without a terminal.

## Data flow

```mermaid
flowchart LR
    user([terminal]) -->|args| cli[capy-cli<br/>parse + dispatch]
    cli -->|typed request| client[capy-api<br/>client + models]
    client -->|HTTPS / SSE| server[(api.capy.ai/api/v1)]
    server -->|JSON / events| client
    client -->|typed response| cli
    cli -->|tables, JSON, TSV, TUI| user
```

`capy-api` returns typed values only. Choosing between a table, TSV, JSON, or a
TUI widget is entirely the binary's decision, which keeps the formatting layer
testable apart from the transport layer.

### Module layout

```
crates/capy-api/src/
  lib.rs          crate docs, public re-exports, API_BASE_URL
  auth.rs         ApiKey newtype with prefix check and Debug/Display redaction
  error.rs        typed ApiError mapping Capy _tag error payloads
  client.rs       CapyClient (reqwest rustls+ring), URL builder, idempotent retry/backoff
  pagination.rs   Page<T>, query params, and collect_all helper
  models/         lenient serde models (common, project, captain, thread, message, file, subagent, issue, review, usage)
  endpoints/      resource methods (projects, captains, threads, messages, files, subagents, issues, reviews, usage)
  stream/
    mod.rs        public SSE exports
    parser.rs     incremental bounded byte-chunk SseParser (CRLF/LF, UTF-8, retry, id)
    events.rs     RawSseFrame (NDJSON) and forward-compatible StreamEvent enum
    reducer.rs    pure synchronous TranscriptReducer (callId settlement, dedup, subagents)
    connection.rs EventStream (Last-Event-ID resume, 429/503 backoff) and wait_for_run_completion

crates/capy-cli/src/
  lib.rs          public library surface (term protocols & guards)
  main.rs         entry point
  cli.rs          clap definitions
  term/           OSC 7501/7577/8/52, sanitization, capability probes, TerminalGuard
  output.rs       table, JSON, NDJSON, TSV, and quiet renderers
  cmd/            one module per command group (projects, captains, threads, issues, reviews, usage, rex, tui)
  tui/            capy attach + capy tui Mission Control (Captains, Inbox, View 3 Overview, inline images)
  rex/            managed Lua config installer/status for Rex
```

## Key decisions

**`ratatui` over `nsh`.** Both are immediate-mode TUI layers with widgets, so
the choice came down to cost and control. In our spike, `nsh-platform-tui`
pulled C dependencies (`onig`, `two-face`) and shipped a 27 MB stripped binary
against 2.4 MB for `ratatui`, it had no `Viewport::Inline`, and it hardcoded a
Kitty graphics allowlist that downgraded Rex. `ratatui` also brings the wider
ecosystem (`ratatui-textarea`, `tui-markdown`, `tachyonfx`) and pairs with
`crossterm` for terminal setup and input.

**Pure-Rust TLS.** `reqwest` runs with `rustls` + `ring` so builds need no
OpenSSL, no `pkg-config`, and no C toolchain beyond `cc`. Do not switch to
`aws-lc-rs`, which builds BoringSSL via cmake.

**Zero C dependencies in optional features.** Crates with heavy defaults
(`ratatui-image`, `tui-markdown`) are pulled in with `default-features = false`
and only the backends we support, so `cargo install` stays a plain `cc` build.

**One SSE stream per thread, plus one per expanded subagent.** The TUI holds at
most two open event streams: the focused thread, and the selected subagent only
while its drawer row is expanded. Everything else refreshes from bounded
snapshots on demand. This is the difference between a calm app and a `429` storm.

**Open terminal protocols.** Rather than a private integration, `capy` speaks
protocols any terminal can adopt: OSC 7501 (program status), OSC 7577 (program
resume), and OSC 8 (hyperlinks). Rex support builds on those, so users of other
terminals lose nothing but the installer. See [Terminal protocols](protocols.md)
for wire formats, sanitization rules, and panic-safe teardown.

**Lenient parsing.** Capy's API evolves; response models tolerate unknown fields
and unknown enum variants instead of failing, and every enum carries an
`Unknown` fallback. A new server value must never break a working CLI.

## SSE resume and transcript reduction

`EventStream` reads raw chunks via `reqwest::Response::chunk()` (sharing the
client's 45s read timeout and zero total request timeout) into `SseParser`,
decodes `StreamEvent` values, and hands frames to the pure synchronous
`TranscriptReducer`. On an unexpected TCP drop before `done`/`error`, the
stream clears partial line buffers and reconnects using the last SSE `id:`
line as `Last-Event-ID` (never JSON `data.id`). For `until=run` waits,
`wait_for_run_completion` always confirms the settled state via
`GET /threads/{id}` after `done`.

```mermaid
sequenceDiagram
    participant Caller as Caller (CLI / TUI)
    participant Stream as EventStream + SseParser
    participant API as api.capy.ai/api/v1
    participant Reducer as TranscriptReducer

    Caller->>Stream: stream_thread(id, opts)
    Stream->>API: GET /threads/{id}/stream?frames=subagent
    API-->>Stream: status, retry: 2000, tool_call, id: 01J... transcript
    Stream-->>Caller: StreamFrame (raw + decoded)
    Caller->>Reducer: apply_frame(&frame)
    Note over Reducer: settles tool_call preview via callId,<br/>records SSE id & message id for dedup
    API--xStream: unexpected TCP EOF
    Stream->>Stream: reset partial buffers, sleep retry delay
    Stream->>API: GET /threads/{id}/stream?frames=subagent<br/>Last-Event-ID: 01J...
    API-->>Stream: assistant chunks, committed transcript, done
    Stream-->>Caller: StreamFrame(Done) -> None
    Caller->>API: GET /threads/{id} (wait_for_run_completion)
    API-->>Caller: confirmed Thread (Idle / NeedsYou / Failed / Archived)
```

## TUI event loop

The TUI is an Elm Architecture (TEA) loop: input and stream frames become
messages, the reducer produces state, and the view renders it. Rendering is
coalesced — a redraw happens on state change, never per raw token.

```mermaid
sequenceDiagram
    participant Term as Terminal (crossterm)
    participant Loop as Event loop
    participant Stream as SSE stream worker
    participant Update as Update (reducer)
    participant View as View (ratatui)

    Term->>Loop: key event
    Loop->>Update: Msg::Key(key)
    Stream->>Loop: stream frame
    Loop->>Update: Msg::Frame(frame)
    Update->>Update: mutate App state
    Update-->>Loop: needs redraw
    Loop->>View: draw(&state)
    View-->>Term: terminal buffer diff
```

Streams run as async tasks and hand frames to the loop over a channel, so a slow
render never blocks the network and a dropped connection is just another
message that triggers a reconnect with `Last-Event-ID`.
