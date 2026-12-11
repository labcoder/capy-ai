# Using `capy-api` from Rust

`capy-api` is the library half of this workspace: a pure async HTTP and SSE
client for the Capy public API with no terminal dependencies. The `capy` binary
is one consumer; your own tools, scripts, and tests can be another.

It is published on [crates.io](https://crates.io/crates/capy-api) as
`capy-api`.

## Add it

```toml
[dependencies]
capy-api = "0.1"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

The crate targets `https://api.capy.ai/api/v1` by default and is built on
`reqwest` (rustls + ring), `serde`, and `thiserror`.

## Authenticate and build a client

```rust
use capy_api::{ApiKey, CapyClient};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let key = ApiKey::new(std::env::var("CAPY_API_KEY")?)?;
    let client = CapyClient::new(key)?;

    let projects = client.list_projects().await?;
    for project in projects {
        println!("{}  {}", project.code, project.name);
    }
    Ok(())
}
```

`ApiKey::new` rejects empty keys, whitespace or control characters, and keys
without the `capy_` prefix. Both `Debug` and `Display` print `capy_***`, so a
key never leaks through a log line.

Use the builder to change the base URL, timeouts, or retry budget:

```rust
use std::time::Duration;
use capy_api::{ApiKey, CapyClient};

fn build_client() -> Result<CapyClient, Box<dyn std::error::Error>> {
    let client = CapyClient::builder(ApiKey::new("capy_example")?)
        .base_url("https://api.capy.ai/api/v1")
        .connect_timeout(Duration::from_secs(10))  // default
        .read_timeout(Duration::from_secs(45))     // default, per read; no total timeout
        .max_retries(3)                           // default
        .max_retry_delay(Duration::from_secs(30))  // default
        .build()?;
    Ok(client)
}
```

`CapyClient::http_client()` exposes the shared `reqwest::Client` and
`base_url()` the resolved base URL.

## Call endpoints

Endpoint methods live directly on `CapyClient`, grouped by resource:

| Area | Methods |
| --- | --- |
| Projects | `list_projects`, `get_project` |
| Captains | `list_captains`, `get_captain`, `create_captain`, `get_captain_digest`, `list_captain_crew`, `add_crew`, `remove_crew` |
| Threads | `list_threads`, `get_thread`, `create_thread`, `rename_thread`, `regenerate_thread_title`, `archive_thread`, `unarchive_thread`, `mark_thread_read`, `mark_thread_unread`, `pin_threads`, `unpin_threads`, `subscribe_thread`, `unsubscribe_thread`, `takeover_thread` |
| Messages | `list_messages`, `send_message`, `interrupt_thread` |
| Subagents | `list_subagents`, `get_subagent`, `list_subagent_messages` |
| Files | `request_file_uploads`, `upload_bytes_to_presigned_url`, `list_attachments`, `get_attachment_download`, `download_presigned_bytes`, `download_public_bytes`, `download_file` |
| Issues | `list_issue_states`, `list_issue_labels`, `list_issues`, `get_issue`, `create_issue`, `update_issue`, `list_issue_comments`, `comment_on_issue`, `list_issue_timeline`, `link_issue`, `unlink_issue` |
| Reviews | `start_review`, `get_pull_request_review`, `update_finding_statuses` |
| Usage and models | `get_usage_balance`, `get_usage_report`, `get_usage_series`, `list_models` |

A typical thread round-trip:

```rust
use capy_api::models::{ListThreadsQuery, SendMessageRequest};
use capy_api::TranscriptPageParams;

let page = client
    .list_threads(&ListThreadsQuery { project_id: None, limit: Some(20), cursor: None })
    .await?;

for thread in &page.items {
    println!("{:?}  {}", thread.status, thread.id);
}

if let Some(thread) = page.items.first() {
    let messages = client
        .list_messages(&thread.id, &TranscriptPageParams { limit: Some(20), ..Default::default() })
        .await?;
    println!("{} messages", messages.items.len());

    // `SendMessageRequest::new` fills an idempotent UUID client key.
    let receipt = client
        .send_message(&thread.id, &SendMessageRequest::new("Ship it"))
        .await?;
    println!("admitted {}", receipt.id);
}
```

## Models are lenient

Every response model tolerates unknown fields, and every API enum carries an
`Unknown(String)` fallback, so a new server value never breaks your program.
Match on the variants you know and keep a wildcard:

```rust
use capy_api::models::ThreadStatus;

match thread.status {
    ThreadStatus::Working => println!("running"),
    ThreadStatus::Waiting | ThreadStatus::Idle => println!("at rest"),
    ThreadStatus::Failed => println!("failed"),
    ThreadStatus::Archived => println!("archived"),
    ThreadStatus::Unknown(raw) => println!("new server status: {raw}"),
}
```

Usage floats handle the API's `"Infinity"`, `"-Infinity"`, and `"NaN"` encodings
instead of failing to deserialize. Request types (`SendMessageRequest`,
`CreateThreadRequest`, `ListIssuesQuery`, …) are ordinary `serde` structs you
fill in directly.

## Stream a thread over SSE

```rust
use capy_api::{StreamOptions, StreamEvent, TranscriptReducer};

let mut stream = client.stream_thread(&thread_id, StreamOptions::default()).await?;
let mut transcript = TranscriptReducer::default();

while let Some(frame) = stream.next().await {
    let frame = frame?;
    transcript.apply_frame(&frame);
    match &frame.event {
        StreamEvent::Assistant(chunk) => print!("{}", chunk.text),
        StreamEvent::Done => break,
        _ => {}
    }
}
```

- `EventStream::next()` yields `StreamFrame { raw, event }`: the raw SSE frame
  (`event`, optional `id`, `data`) plus its decoded `StreamEvent`.
- `StreamOptions { after, until_run, max_reconnects }` controls the initial
  `after` cursor, whether the server ends at `until=run`, and the reconnect
  budget. On an unexpected disconnect the stream resumes with the SSE `id:` as
  `Last-Event-ID`, clears partial buffers, and backs off on `429`/`503`.
- `TranscriptReducer` is pure and synchronous: feed frames in, read settled
  messages and assistant/tool-call previews out. It deduplicates by message ID,
  settles tool-call previews by `callId`, and tracks subagent status.
- `client.wait_for_run_completion(&thread_id, opts)` streams until the run
  settles and then confirms the final state with `GET /threads/{id}`, returning
  `RunCompletion::{Idle, NeedsYou, Failed, Archived}`.

## Errors and retries

All fallible calls return `Result<T, ApiError>`:

```rust
use capy_api::ApiError;

match client.get_thread("jam_missing").await {
    Err(ApiError::NotFound { tag, resource }) => eprintln!("{tag}: {resource}"),
    Err(ApiError::RateLimited { retry_after }) => eprintln!("retry in {retry_after:?}"),
    Err(ApiError::Unauthorized) => eprintln!("check CAPY_API_KEY"),
    Ok(thread) => println!("{}", thread.id),
    Err(other) => return Err(other.into()),
}
```

`ApiError` distinguishes `Unauthorized`, `Forbidden`, `NotFound`, `Conflict`
(with a `confirmable` hint), `PaymentRequired`, `InvalidRequest`,
`RateLimited`, `ServerError`, `Status`, `Transport`, `Decode`, `FileTooLarge`,
`Stream`, and `InvalidConfig`.

Retries are bounded and only apply to idempotent requests: `GET`s, and writes
that carry an idempotency key (`clientKey` on messages, `requestId` on thread
creation). `429`/`503` responses honor `Retry-After` (or `retryAfterSeconds`)
and cap each delay at `max_retry_delay`; non-idempotent mutations are never
retried automatically.

## Pagination

List endpoints return `Page<T> { items, cursor }`:

```rust
use capy_api::{PageParams, collect_all};

let projects = collect_all(|cursor| {
    let client = client.clone();
    async move { client.list_captains(&PageParams { limit: Some(50), cursor }).await }
})
.await?;
```

`Page::has_more()` and `Page::next_cursor()` help when you want manual control.
`collect_all` stops when the cursor is absent or the server repeats the same
cursor, so a buggy server cannot loop you forever.

## Files

```rust
use capy_api::models::UploadFileSpec;

let bytes = std::fs::read("screen.png")?;
let spec = UploadFileSpec {
    name: "screen.png".to_owned(),
    media_type: "image/png".to_owned(),
    size_bytes: bytes.len() as u64,
};
let targets = client.request_file_uploads(&[spec]).await?;
client
    .upload_bytes_to_presigned_url(&targets[0].url, "image/png", &bytes)
    .await?;

// Later: list and download a thread attachment.
let page = client.list_attachments(&thread_id, &Default::default()).await?;
for attachment in page.items {
    let bytes = client.download_file(&thread_id, &attachment.id, 10 * 1024 * 1024).await?;
    std::fs::write(&attachment.name, bytes)?;
}
```

Uploads are validated locally first (250 MiB per file, 2 GiB per message).
Presigned upload and download requests deliberately send no `Authorization`
header, and bounded downloads abort as soon as the declared or streamed size
exceeds your limit.

## Where to read more

- [Architecture](../dev/architecture.md) for the crate split and data flow.
- [Terminal protocols](../dev/protocols.md) for the OSC layer the binary builds
  on top.
- `cargo doc -p capy-api --open` for the full item-level reference.
