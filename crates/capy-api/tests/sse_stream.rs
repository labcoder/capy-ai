use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use capy_api::models::{MessageSource, SubagentStatus, ThreadStatus};
use capy_api::stream::{RunCompletion, StreamEvent, StreamOptions, TranscriptReducer};
use capy_api::{ApiError, ApiKey, CapyClient};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Mutex;

#[derive(Debug, Clone)]
struct RecordedRequest {
    method: String,
    target: String,
    headers: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
struct RawHttpReply {
    status: u16,
    reason: &'static str,
    headers: Vec<(String, String)>,
    chunks: Vec<Vec<u8>>,
}

impl RawHttpReply {
    fn sse(chunks: Vec<&str>) -> Self {
        Self {
            status: 200,
            reason: "OK",
            headers: vec![("Content-Type".to_owned(), "text/event-stream".to_owned())],
            chunks: chunks.into_iter().map(|c| c.as_bytes().to_vec()).collect(),
        }
    }

    fn json(status: u16, reason: &'static str, body: &str) -> Self {
        Self {
            status,
            reason,
            headers: vec![
                ("Content-Type".to_owned(), "application/json".to_owned()),
                ("Content-Length".to_owned(), body.len().to_string()),
            ],
            chunks: vec![body.as_bytes().to_vec()],
        }
    }
}

struct StubSseServer {
    base_url: String,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
}

impl StubSseServer {
    async fn start(replies: Vec<RawHttpReply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback");
        let addr = listener.local_addr().expect("local_addr");
        let queue = Arc::new(Mutex::new(VecDeque::from(replies)));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let req_log = Arc::clone(&requests);

        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let queue = Arc::clone(&queue);
                let req_log = Arc::clone(&req_log);
                tokio::spawn(async move {
                    if let Some(req) = read_http_request(&mut socket).await {
                        req_log.lock().await.push(req);
                        let reply = queue.lock().await.pop_front().unwrap_or_else(|| {
                            RawHttpReply::json(
                                500,
                                "Internal Server Error",
                                r#"{"message":"no stub"}"#,
                            )
                        });
                        write_http_reply(&mut socket, &reply).await;
                    }
                });
            }
        });

        Self {
            base_url: format!("http://{addr}/api/v1"),
            requests,
        }
    }

    async fn recorded(&self) -> Vec<RecordedRequest> {
        self.requests.lock().await.clone()
    }
}

async fn read_http_request(socket: &mut tokio::net::TcpStream) -> Option<RecordedRequest> {
    let mut buf = Vec::new();
    let mut tmp = [0_u8; 4096];
    let header_end = loop {
        let n = socket.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
    };

    let head = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = head.split("\r\n");
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_owned();
    let target = parts.next()?.to_owned();

    let mut headers = BTreeMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }

    Some(RecordedRequest {
        method,
        target,
        headers,
    })
}

async fn write_http_reply(socket: &mut tokio::net::TcpStream, reply: &RawHttpReply) {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nConnection: close\r\n",
        reply.status, reply.reason
    );
    for (k, v) in &reply.headers {
        let _ = write!(head, "{k}: {v}\r\n");
    }
    head.push_str("\r\n");
    let _ = socket.write_all(head.as_bytes()).await;
    for chunk in &reply.chunks {
        if socket.write_all(chunk).await.is_err() {
            break;
        }
        let _ = socket.flush().await;
    }
    let _ = socket.shutdown().await;
}

fn test_client(base_url: &str) -> CapyClient {
    let key = ApiKey::new("capy_test_sse_secret_1234").expect("valid key");
    CapyClient::builder(key)
        .base_url(base_url)
        .max_retry_delay(Duration::from_secs(2))
        .build()
        .expect("build client")
}

fn thread_json(status: &str, needs_you: bool, queued_at: Option<&str>) -> String {
    let queued = match queued_at {
        Some(ts) => format!("\"{ts}\""),
        None => "null".to_owned(),
    };
    let ask = if needs_you {
        r#"{"key":"merge-pr-2","kind":"conversation","text":"Approve merge?"}"#
    } else {
        "null"
    };
    format!(
        r#"{{
            "id": "jam_run_1",
            "status": "{status}",
            "archived": false,
            "queuedAt": {queued},
            "needsYou": {needs_you},
            "ask": {ask},
            "usage": {{
                "llmCredits": 1.25,
                "imageCredits": 0.0,
                "vmCredits": 0.1,
                "totalCredits": 1.35
            }},
            "createdAt": "2026-12-10T05:00:00Z",
            "updatedAt": "2026-12-10T05:00:05Z"
        }}"#
    )
}

#[tokio::test]
async fn mid_stream_tcp_drop_reconnects_with_sse_id_not_data_id() {
    // First connection sends retry: 15ms and a tool transcript where SSE id != data.id,
    // plus a truncated partial frame before abruptly closing TCP.
    let conn1 = RawHttpReply::sse(vec![
        "event: status\ndata: {\"threadId\":\"jam_123\",\"status\":\"working\"}\n\nretry: 15\n\n",
        "id: 01JCURSOR_SSE_ONLY\nevent: transcript\ndata: {\"id\":\"toolu_01ABC_DATA_ID\",\"source\":\"tool\",\"tool\":\"bash\",\"text\":\"cargo test\",\"createdAt\":\"2026-12-10T05:00:00Z\"}\n\n",
        "event: assistant\ndata: {\"callId\":\"truncated_before_eof",
    ]);

    // Second connection continues after Last-Event-ID and completes cleanly with done.
    let conn2 = RawHttpReply::sse(vec![
        "event: assistant\ndata: {\"callId\":\"call_reply\",\"text\":\"All green.\"}\n\n",
        "id: 01JCURSOR_SSE_002\nevent: transcript\ndata: {\"id\":\"msg_reply_1\",\"source\":\"assistant\",\"callId\":\"call_reply\",\"text\":\"All green.\",\"createdAt\":\"2026-12-10T05:00:02Z\"}\n\n",
        "event: status\ndata: {\"threadId\":\"jam_123\",\"status\":\"idle\"}\n\n",
        "event: done\ndata: {}\n\n",
    ]);

    let server = StubSseServer::start(vec![conn1, conn2]).await;
    let client = test_client(&server.base_url);

    let mut stream = client
        .stream_thread("jam_123", StreamOptions::default())
        .await
        .expect("open thread stream");
    let mut reducer = TranscriptReducer::new();

    while let Some(item) = stream.next().await {
        let frame = item.expect("frame ok");
        reducer.apply_frame(&frame);
    }

    assert!(reducer.is_done());
    assert_eq!(reducer.thread_status(), Some(&ThreadStatus::Idle));
    assert_eq!(reducer.messages().len(), 2);
    assert_eq!(reducer.messages()[0].id, "toolu_01ABC_DATA_ID");
    assert_eq!(reducer.messages()[0].source, MessageSource::Tool);
    assert_eq!(reducer.messages()[1].text, "All green.");
    assert_eq!(reducer.assistant_previews(), []);
    assert_eq!(stream.last_event_id(), Some("01JCURSOR_SSE_002"));

    let recorded = server.recorded().await;
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[0].method, "GET");
    assert_eq!(
        recorded[0].target,
        "/api/v1/threads/jam_123/stream?frames=subagent"
    );
    assert_eq!(
        recorded[0].headers.get("accept").map(String::as_str),
        Some("text/event-stream")
    );
    assert!(!recorded[0].headers.contains_key("last-event-id"));

    // Critical contract: Last-Event-ID MUST come from SSE id:, NEVER data.id.
    assert_eq!(
        recorded[1].target,
        "/api/v1/threads/jam_123/stream?frames=subagent"
    );
    assert_eq!(
        recorded[1].headers.get("last-event-id").map(String::as_str),
        Some("01JCURSOR_SSE_ONLY")
    );
}

#[tokio::test]
async fn stream_subagent_uses_subagent_route_and_decodes_status() {
    let reply = RawHttpReply::sse(vec![
        "event: status\ndata: {\"subagentId\":\"sub_42\",\"subagentPath\":\"1\",\"status\":\"working\",\"archived\":false}\n\n",
        "event: status\ndata: {\"subagentId\":\"sub_42\",\"subagentPath\":\"1\",\"status\":\"done\",\"archived\":false}\n\n",
        "event: done\ndata: {}\n\n",
    ]);

    let server = StubSseServer::start(vec![reply]).await;
    let client = test_client(&server.base_url);

    let mut stream = client
        .stream_subagent(
            "sub_42",
            StreamOptions {
                after: Some("01J_START".to_owned()),
                until_run: true,
                max_reconnects: None,
            },
        )
        .await
        .expect("open subagent stream");

    let mut events = Vec::new();
    while let Some(item) = stream.next().await {
        events.push(item.expect("frame ok").event);
    }

    assert!(matches!(
        &events[0],
        StreamEvent::SubagentStatus(f) if f.subagent_id == "sub_42" && f.status == SubagentStatus::Working
    ));
    assert!(matches!(
        &events[1],
        StreamEvent::SubagentStatus(f) if f.status == SubagentStatus::Done
    ));
    assert_eq!(events[2], StreamEvent::Done);

    let recorded = server.recorded().await;
    assert_eq!(recorded.len(), 1);
    assert_eq!(
        recorded[0].target,
        "/api/v1/subagents/sub_42/stream?after=01J_START&until=run"
    );
}

#[tokio::test]
async fn terminal_401_and_404_fail_immediately_while_429_honors_retry_after_seconds() {
    let server = StubSseServer::start(vec![
        RawHttpReply::json(401, "Unauthorized", r#"{"_tag":"capy/Unauthorized"}"#),
        RawHttpReply::json(
            404,
            "Not Found",
            r#"{"_tag":"capy/ThreadNotFound","threadId":"jam_missing"}"#,
        ),
        RawHttpReply::json(
            429,
            "Too Many Requests",
            r#"{"_tag":"capy/RateLimited","retryAfterSeconds":0.05}"#,
        ),
        RawHttpReply::sse(vec!["event: done\ndata: {}\n\n"]),
    ])
    .await;

    let client = test_client(&server.base_url);

    // 401 fails on first attempt without retrying.
    assert!(matches!(
        client
            .stream_thread("jam_auth", StreamOptions::default())
            .await,
        Err(ApiError::Unauthorized)
    ));
    assert_eq!(server.recorded().await.len(), 1);

    // 404 fails on first attempt without retrying.
    match client
        .stream_thread("jam_missing", StreamOptions::default())
        .await
    {
        Err(ApiError::NotFound { tag, resource }) => {
            assert_eq!(tag, "capy/ThreadNotFound");
            assert_eq!(resource, "jam_missing");
        }
        other => panic!("expected NotFound, got {other:?}"),
    }
    assert_eq!(server.recorded().await.len(), 2);

    // 429 honors retryAfterSeconds (50ms) and succeeds on retry.
    let started = Instant::now();
    let mut stream = client
        .stream_thread("jam_rate", StreamOptions::default())
        .await
        .expect("429 should retry after retryAfterSeconds");
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_millis(40),
        "expected >= 40ms wait for retryAfterSeconds=0.05, got {elapsed:?}"
    );
    assert_eq!(
        stream.next().await.unwrap().expect("done frame").event,
        StreamEvent::Done
    );
    assert!(stream.next().await.is_none());
    assert_eq!(server.recorded().await.len(), 4);
}

#[tokio::test]
async fn wait_for_run_completion_confirms_via_get_thread_and_returns_needs_you() {
    let stream_reply = RawHttpReply::sse(vec![
        "event: status\ndata: {\"threadId\":\"jam_run_1\",\"status\":\"working\"}\n\n",
        "event: run\ndata: {\"phase\":\"start\"}\n\n",
        "id: 01J_REPLY_1\nevent: transcript\ndata: {\"id\":\"msg_1\",\"source\":\"assistant\",\"text\":\"Ready to merge?\",\"createdAt\":\"2026-12-10T05:00:01Z\"}\n\n",
        "event: run\ndata: {\"phase\":\"end\"}\n\n",
        "event: status\ndata: {\"threadId\":\"jam_run_1\",\"status\":\"idle\"}\n\n",
        "event: done\ndata: {}\n\n",
    ]);
    let thread_reply = RawHttpReply::json(200, "OK", &thread_json("idle", true, None));

    let server = StubSseServer::start(vec![stream_reply, thread_reply]).await;
    let client = test_client(&server.base_url);

    let completion = client
        .wait_for_run_completion("jam_run_1", StreamOptions::default())
        .await
        .expect("wait completes");

    match completion {
        RunCompletion::NeedsYou { thread } => {
            assert!(thread.needs_you);
            assert_eq!(thread.ask.as_ref().unwrap().key, "merge-pr-2");
        }
        other => panic!("expected RunCompletion::NeedsYou, got {other:?}"),
    }

    let recorded = server.recorded().await;
    assert_eq!(recorded.len(), 2);
    assert_eq!(
        recorded[0].target,
        "/api/v1/threads/jam_run_1/stream?frames=subagent&until=run"
    );
    assert_eq!(recorded[1].target, "/api/v1/threads/jam_run_1");
}

#[tokio::test]
async fn wait_for_run_completion_loops_while_queued_or_working_and_handles_idle_race() {
    // 1. Initial stream immediately returns done (post-send idle race before worker flips status)
    let stream_early_done = RawHttpReply::sse(vec!["event: done\ndata: {}\n\n"]);
    // 2. First GET /threads/{id} still reads idle (pre-worker flip)
    let get_race_idle = RawHttpReply::json(200, "OK", &thread_json("idle", false, None));
    // 3. Grace re-check GET /threads/{id} sees queuedAt != null -> loops back to stream!
    let get_queued = RawHttpReply::json(
        200,
        "OK",
        &thread_json("idle", false, Some("2026-12-10T05:00:02Z")),
    );
    // 4. Second stream runs and emits a transcript with id: 01J_RUN2
    let stream_run2 = RawHttpReply::sse(vec![
        "event: run\ndata: {\"phase\":\"start\"}\n\n",
        "id: 01J_RUN2\nevent: transcript\ndata: {\"id\":\"msg_2\",\"source\":\"assistant\",\"text\":\"Done\",\"createdAt\":\"2026-12-10T05:00:03Z\"}\n\n",
        "event: run\ndata: {\"phase\":\"end\"}\n\n",
        "event: done\ndata: {}\n\n",
    ]);
    // 5. Final GET /threads/{id} confirms status == failed
    let get_failed = RawHttpReply::json(200, "OK", &thread_json("failed", false, None));

    let server = StubSseServer::start(vec![
        stream_early_done,
        get_race_idle,
        get_queued,
        stream_run2,
        get_failed,
    ])
    .await;
    let client = test_client(&server.base_url);

    let completion = client
        .wait_for_run_completion("jam_run_1", StreamOptions::default())
        .await
        .expect("wait completes");

    assert!(matches!(completion, RunCompletion::Failed { .. }));
    assert_eq!(completion.thread().status, ThreadStatus::Failed);

    let recorded = server.recorded().await;
    assert_eq!(recorded.len(), 5);
    assert_eq!(
        recorded[0].target,
        "/api/v1/threads/jam_run_1/stream?frames=subagent&until=run"
    );
    assert_eq!(recorded[1].target, "/api/v1/threads/jam_run_1");
    assert_eq!(recorded[2].target, "/api/v1/threads/jam_run_1");
    assert_eq!(
        recorded[3].target,
        "/api/v1/threads/jam_run_1/stream?frames=subagent&until=run"
    );
    assert_eq!(recorded[4].target, "/api/v1/threads/jam_run_1");
}
