# Architecture

`capy` is a Cargo workspace with two crates and one rule between them: the
network client knows nothing about terminals, and the binary owns every byte it
prints.

## Crates

| Crate | Kind | Responsibility |
| --- | --- | --- |
| `capy-api` | library | Auth, HTTP requests, response models, pagination, retries, SSE parsing and reduction. `reqwest` + `serde`. |
| `capy-cli` (package `capy-ai`, binary `capy`) | binary | Argument parsing, output formatting, TUI, terminal protocols, Rex file writes. |

```mermaid
graph TD
    person(["person at a terminal"]) --> bin["capy-cli<br/>binary: capy"]
    bin -->|depends on| api["capy-api<br/>library"]
    bin --> clap["clap derive<br/>argument parsing"]
    bin --> terminal["term/<br/>caps, guard, OSC 8/52/7501/7577, sanitize"]
    bin --> output["output.rs<br/>tables, TSV, JSON, NDJSON"]
    bin --> cmd["cmd/<br/>one module per command group"]
    bin --> tui["tui/<br/>attach + mission control"]
    bin --> rex["rex/<br/>managed Lua installer"]
    api --> http["reqwest<br/>rustls + ring, gzip, http2"]
    api --> models["models/<br/>lenient serde types"]
    api --> endpoints["endpoints/<br/>resource methods on CapyClient"]
    api --> stream["stream/<br/>SSE parser, events, reducer, resume"]
    api --> errors["error.rs<br/>ApiError"]
    tui --> ratatui["ratatui + crossterm<br/>tachyonfx, ratatui-image,<br/>ratatui-textarea, tui-markdown"]
```

The dependency arrow never points the other way: `capy-api` does not link
`ratatui`, `crossterm`, or `clap`, so it stays usable from scripts, other
binaries, and tests without a terminal.

### `capy-api` modules

```
crates/capy-api/src/
  lib.rs          crate docs, public re-exports, API_BASE_URL
  auth.rs         ApiKey newtype with prefix check and Debug/Display redaction
  error.rs        ApiError and HTTP error-payload mapping
  client.rs       CapyClient, CapyClientBuilder, URL builder, bounded retry
  pagination.rs   Page<T>, PageParams, ForwardPageParams, TranscriptPageParams, collect_all
  models/         common, project, captain, thread, message, file, subagent, issue, review, usage, model
  endpoints/      projects, captains, threads, messages, files, subagents, issues, reviews, usage, models
  stream/
    mod.rs        public SSE exports
    parser.rs     incremental bounded SseParser (CRLF/LF, UTF-8, retry, id)
    events.rs     RawSseFrame and the forward-compatible StreamEvent enum
    reducer.rs    pure synchronous TranscriptReducer
    connection.rs EventStream (Last-Event-ID resume, 429/503 backoff), wait_for_run_completion
```

### `capy-cli` modules

```
crates/capy-cli/src/
  main.rs         tiny entry point; calls capy_ai::run()
  lib.rs          run(): clap parse, current-thread tokio runtime, dispatch
  cli.rs          the whole clap command tree
  exit.rs         ExitCode, CliError, ApiError -> exit code mapping
  config.rs       config.toml load/save, env precedence, project resolution, UI settings
  output.rs       table, key-value, TSV, JSON, NDJSON, and quiet renderers
  cmd/            one module per command group + dispatch
  term/           caps, guard, osc8, osc52, osc7501, osc7577, sanitize
  tui/            attach panes and Mission Control (see tui-architecture.md)
  rex/            Rex path resolution, bundled capy.lua, safe installer
```

## Data flow

```mermaid
flowchart LR
    user([terminal]) -->|argv| cli["capy-cli<br/>clap parse + dispatch"]
    cli -->|typed request| client["capy-api<br/>CapyClient + models"]
    client -->|HTTPS / SSE| server[("api.capy.ai/api/v1")]
    server -->|JSON / SSE events| client
    client -->|typed response or StreamFrame| cli
    cli -->|table, TSV, JSON, NDJSON, TUI| user
```

`capy-api` returns typed values only. Choosing between a table, TSV, JSON, or a
TUI widget is entirely the binary's decision, which keeps the formatting layer
testable apart from the transport layer.

### One `capy send --wait` round-trip

`capy send --wait` exercises the whole stack: a write, an SSE stream, the
reducer, and the settled-state confirmation.

```mermaid
sequenceDiagram
    participant CLI as capy-cli
    participant API as capy-api
    participant Server as api.capy.ai
    participant Reducer as TranscriptReducer
    participant Out as stdout / TUI

    CLI->>API: SendMessageRequest { text, delivery, clientKey }
    API->>Server: POST /threads/{id}/message
    Server-->>API: AdmitReceipt { id, deduped }
    CLI->>API: stream_thread(id, StreamOptions { until_run: true })
    API->>Server: GET /threads/{id}/stream?frames=subagent&until=run
    Server-->>API: SSE frames (status, assistant, tool_call, transcript, done)
    API-->>CLI: StreamFrame { raw, event }
    CLI->>Reducer: apply_frame(&frame)
    Reducer-->>Out: settled messages and previews
    CLI->>API: wait_for_run_completion(id)
    API->>Server: GET /threads/{id}
    Server-->>API: confirmed Thread (Idle / NeedsYou / Failed / Archived)
    API-->>CLI: RunCompletion
    CLI-->>Out: final thread state, exit 0 / 10 / 11
```

The TUI reuses the same stream and reducer: `capy attach` feeds `StreamFrame`s
into `AttachState::reduce`, and Mission Control embeds one `AttachState` for the
focused thread.

## Error model

Two error types, one mapping:

```mermaid
flowchart TD
    http["HTTP status + body"] --> api["ApiError<br/>capy-api/src/error.rs"]
    io["std::io::Error"] --> cli["CliError<br/>capy-cli/src/exit.rs"]
    api --> cli
    usage["usage / config validation"] --> cli
    cli --> code["ExitCode"]
    code --> c0["0 Ok"]
    code --> c1["1 Runtime"]
    code --> c2["2 Usage"]
    code --> c3["3 Auth"]
    code --> c4["4 NotFound"]
    code --> c5["5 RateLimited"]
    code --> c10["10 NeedsYou"]
    code --> c11["11 Failed"]
```

- `ApiError` is `#[non_exhaustive]` and models each failure the API can produce:
  `Unauthorized`, `Forbidden { tag, message }`, `NotFound { tag, resource }`,
  `Conflict { tag, message, confirmable }`, `PaymentRequired`,
  `InvalidRequest`, `RateLimited { retry_after }`, `ServerError`, `Status`,
  `Transport`, `Decode`, `FileTooLarge`, `Stream`, and `InvalidConfig`.
- `CliError` wraps `ApiError`, `std::io::Error`, and local usage/runtime
  failures, then maps each to a documented exit code (`exit.rs`).
- The mapping is a tested contract: `api_error_exit_code` has a unit test per
  variant family, and `cli_commands.rs` asserts the same codes end-to-end.
- Errors go to `stderr`; `stdout` stays machine-readable.

## Async and runtime structure

- `run()` builds a **current-thread** `tokio` runtime and blocks on
  `cmd::dispatch(args)`. There is no multi-threaded runtime by default; the CLI
  is I/O-bound and the TUI is event-loop-bound.
- `CapyClient` holds one `reqwest::Client` with a 10s connect timeout and a 45s
  per-read timeout and **no total request timeout**, so an SSE stream survives
  heartbeats but a dead socket still fails.
- SSE streams are async and consumed by both the CLI (`tail`, `send --wait`) and
  the TUI workers. In the TUI, streams run as tasks and hand frames to the
  render loop over a channel, so a slow draw never blocks the network.
- The TUI event loop is synchronous: crossterm events, stream frames, and timer
  ticks are messages; `reduce` is a pure function; the view draws only when the
  state is dirty.

## Configuration resolution

Every command resolves the same three things in the same order. The pure,
env-injected resolvers in `config.rs` are unit-tested without touching the
process environment.

```mermaid
flowchart TD
    start([capy command]) --> key{"CAPY_API_KEY set and non-empty?"}
    key -->|yes| keyEnv["use env key<br/>KeySource::Env"]
    key -->|no| keyCfg{"api_key in config.toml?"}
    keyCfg -->|yes| keyFile["use stored key<br/>KeySource::Config"]
    keyCfg -->|no| noAuth["exit 3:<br/>run capy auth login"]

    base{"--api-url given?"} -->|yes| baseFlag["use flag"]
    base -->|no| baseEnv{"CAPY_API_BASE_URL set?"}
    baseEnv -->|yes| baseEnv2["use env"]
    baseEnv -->|no| baseCfg{"base_url in config?"}
    baseCfg -->|yes| baseCfg2["use config"]
    baseCfg -->|no| baseDefault["https://api.capy.ai/api/v1"]

    proj{"--project given?"} -->|yes| projFlag["use flag"]
    proj -->|no| projEnv{"CAPY_PROJECT set?"}
    projEnv -->|yes| projEnv2["use env"]
    projEnv -->|no| projGit{"unambiguous git remote<br/>matches a project?"}
    projGit -->|yes| projGit2["use that project"]
    projGit -->|no| projCfg{"default_project in config?"}
    projCfg -->|yes| projCfg2["use config"]
    projCfg -->|no| projErr["exit 2:<br/>no project specified"]

    cfgPath{"CAPY_CONFIG set?"} -->|yes| p1["use it"]
    cfgPath -->|no| xdg{"XDG_CONFIG_HOME set?"}
    xdg -->|yes| p2["$XDG_CONFIG_HOME/capy/config.toml"]
    xdg -->|no| home["~/.config/capy/config.toml<br/>%APPDATA%/capy/config.toml on Windows"]
```

`capy config path` prints the resolved path and `capy config show` prints the
effective values with the API key redacted as `capy_***`.

## Model relationships

The `capy-api` models mirror the API's resources. This is the shape a new
contributor needs when adding a field (only the main links are shown):

```mermaid
erDiagram
    Project ||--o{ Thread : "projectId"
    Captain ||--o{ Thread : "captain.jamId"
    Thread ||--o{ Message : "threadId"
    Thread ||--o{ Subagent : "threadId"
    Thread ||--o{ ThreadAttachment : "threadId"
    Message ||--o{ MessageAttachment : "files"
    Project ||--o{ Issue : "project"
    Issue ||--o{ IssueComment : "comments"
    Issue ||--o{ IssueTimelineEvent : "timeline"
    Issue ||--o{ IssuePullRequest : "links"

    Project {
        string id
        string code
        string name
        Visibility visibility
        ProjectRepo repos
    }
    Captain {
        string jamId
        string name
        CaptainAvatar avatar
    }
    Thread {
        string id
        ThreadStatus status
        bool archived
        bool needsYou
        ThreadAsk ask
        ThreadCaptain captain
    }
    Message {
        string id
        MessageSender sender
        string text
        MessageAttachment files
    }
    Subagent {
        string id
        SubagentStatus status
        string path
    }
    Issue {
        string code
        string title
        IssuePriority priority
        IssueStateRef state
    }
    IssuePullRequest {
        int number
        IssuePullRequestState state
    }
```

All models are lenient: unknown fields are ignored, every enum has an
`Unknown(String)` fallback, and usage floats accept `"Infinity"`,
`"-Infinity"`, and `"NaN"`.

## Release pipeline

Releases are tag-driven: pushing a `vX.Y.Z` tag runs the release workflow,
which builds the platform archives and publishes them to GitHub Releases,
crates.io, npm, and the Homebrew tap.

```mermaid
flowchart LR
    tag["git tag vX.Y.Z<br/>+ push"] --> guard{"tag matches<br/>Cargo.toml, capy-api dep,<br/>package.json?"}
    guard -->|no| fail["fail fast"]
    guard -->|yes| build["build 5 targets<br/>Linux, macOS, Windows"]
    build --> gh["GitHub Release<br/>tar.gz / zip, SHA256SUMS,<br/>install.sh, install.ps1"]
    gh --> crates["crates.io<br/>capy-api, then capy-ai"]
    gh --> npm["npm<br/>5 platform packages, then<br/>@capy-ai/cli"]
    gh --> brew["Homebrew tap<br/>Formula/capy-ai.rb"]
```

The scripts under `scripts/release/` are the source of truth for the steps.
