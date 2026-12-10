use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use capy_api::models::{
    CreateThreadRequest, DeliveryMode, ListThreadsQuery, MAX_FILE_BYTES, SendMessageRequest,
    UploadFileSpec,
};
use capy_api::{ApiError, ApiKey, CapyClient, collect_all};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Mutex;

#[derive(Debug, Clone)]
struct RecordedRequest {
    method: String,
    target: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

#[derive(Debug, Clone)]
struct StubResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl StubResponse {
    fn json(status: u16, body: &str) -> Self {
        Self {
            status,
            headers: vec![("Content-Type".to_owned(), "application/json".to_owned())],
            body: body.as_bytes().to_vec(),
        }
    }

    fn bytes(status: u16, body: &[u8]) -> Self {
        Self {
            status,
            headers: vec![(
                "Content-Type".to_owned(),
                "application/octet-stream".to_owned(),
            )],
            body: body.to_vec(),
        }
    }

    fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }
}

struct MockServer {
    base_url: String,
    recorded: Arc<Mutex<Vec<RecordedRequest>>>,
    connections: Arc<AtomicUsize>,
}

impl MockServer {
    async fn start(responses: Vec<StubResponse>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local addr");
        let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let connections = Arc::new(AtomicUsize::new(0));

        let q = Arc::clone(&queue);
        let rec = Arc::clone(&recorded);
        let conns = Arc::clone(&connections);

        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                conns.fetch_add(1, Ordering::SeqCst);
                let q = Arc::clone(&q);
                let rec = Arc::clone(&rec);

                tokio::spawn(async move {
                    let req = read_http_request(&mut socket).await;
                    rec.lock().await.push(req);
                    let resp = q
                        .lock()
                        .await
                        .pop_front()
                        .unwrap_or_else(|| StubResponse::json(500, r#"{"message":"no stub"}"#));
                    write_http_response(&mut socket, &resp).await;
                });
            }
        });

        Self {
            base_url: format!("http://{addr}/api/v1"),
            recorded,
            connections,
        }
    }

    fn root_url(&self) -> String {
        self.base_url.trim_end_matches("/api/v1").to_owned()
    }

    async fn take_recorded(&self) -> Vec<RecordedRequest> {
        self.recorded.lock().await.clone()
    }
}

async fn read_http_request(socket: &mut tokio::net::TcpStream) -> RecordedRequest {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        let n = socket.read(&mut tmp).await.expect("read");
        assert!(n > 0, "unexpected EOF reading request");
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };

    let head = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = head.split("\r\n");
    let request_line = lines.next().expect("request line");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().expect("method").to_owned();
    let target = parts.next().expect("target").to_owned();

    let mut headers = BTreeMap::new();
    let mut content_length = 0usize;
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_owned();
            if key == "content-length" {
                content_length = val.parse().unwrap_or(0);
            }
            headers.insert(key, val);
        }
    }

    let mut body = buf[header_end..].to_vec();
    while body.len() < content_length {
        let n = socket.read(&mut tmp).await.expect("read body");
        assert!(n > 0, "unexpected EOF reading body");
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_length);

    RecordedRequest {
        method,
        target,
        headers,
        body,
    }
}

async fn write_http_response(socket: &mut tokio::net::TcpStream, resp: &StubResponse) {
    let reason = match resp.status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required",
        404 => "Not Found",
        409 => "Conflict",
        429 => "Too Many Requests",
        503 => "Service Unavailable",
        _ => "Error",
    };
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        resp.status,
        reason,
        resp.body.len()
    );
    for (k, v) in &resp.headers {
        head.push_str(k);
        head.push_str(": ");
        head.push_str(v);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");

    socket.write_all(head.as_bytes()).await.expect("write head");
    socket.write_all(&resp.body).await.expect("write body");
    socket.flush().await.expect("flush");
}

fn test_client(base_url: &str) -> CapyClient {
    let key = ApiKey::new("capy_test_secret_key").unwrap();
    CapyClient::builder(key)
        .base_url(base_url)
        .connect_timeout(Duration::from_secs(2))
        .read_timeout(Duration::from_secs(2))
        .build()
        .unwrap()
}

#[tokio::test]
async fn bearer_sent_on_api_calls_and_omitted_on_presigned_upload_and_download() {
    let presigned_server = MockServer::start(vec![
        StubResponse::bytes(200, b""),
        StubResponse::bytes(200, b"hello-bytes"),
    ])
    .await;

    let upload_url = format!("{}/presigned/upload", presigned_server.root_url());
    let download_url = format!("{}/presigned/download", presigned_server.root_url());

    let api_server = MockServer::start(vec![
        StubResponse::json(
            200,
            &format!(
                r#"{{"targets":[{{"fileId":"file_1","url":"{upload_url}","expiresAt":"2026-12-10T06:00:00Z"}}]}}"#
            ),
        ),
        StubResponse::json(
            200,
            &format!(r#"{{"url":"{download_url}","expiresAt":"2026-12-10T06:00:00Z"}}"#),
        ),
    ])
    .await;

    let client = test_client(&api_server.base_url);
    let specs = vec![UploadFileSpec {
        name: "shot.png".to_owned(),
        media_type: "image/png".to_owned(),
        size_bytes: 5,
    }];
    let targets = client.request_file_uploads(&specs).await.unwrap();
    assert_eq!(targets.len(), 1);

    client
        .upload_bytes_to_presigned_url(&targets[0].url, "image/png", b"12345")
        .await
        .unwrap();

    let dl = client
        .get_attachment_download("jam_1", "file_1")
        .await
        .unwrap();
    let downloaded = client.download_presigned_bytes(&dl.url).await.unwrap();
    assert_eq!(downloaded, b"hello-bytes");

    let api_reqs = api_server.take_recorded().await;
    assert_eq!(api_reqs.len(), 2);
    for req in api_reqs {
        assert_eq!(
            req.headers.get("authorization").map(String::as_str),
            Some("Bearer capy_test_secret_key")
        );
    }

    let presigned_reqs = presigned_server.take_recorded().await;
    assert_eq!(presigned_reqs.len(), 2);
    assert_eq!(presigned_reqs[0].method, "PUT");
    assert_eq!(
        presigned_reqs[0]
            .headers
            .get("content-type")
            .map(String::as_str),
        Some("image/png")
    );
    assert_eq!(
        presigned_reqs[0]
            .headers
            .get("content-length")
            .map(String::as_str),
        Some("5")
    );
    assert!(!presigned_reqs[0].headers.contains_key("authorization"));
    assert_eq!(presigned_reqs[0].body, b"12345");

    assert_eq!(presigned_reqs[1].method, "GET");
    assert!(!presigned_reqs[1].headers.contains_key("authorization"));
}

#[tokio::test]
async fn download_file_strips_authorization_and_enforces_max_bytes() {
    let presigned_server = MockServer::start(vec![
        StubResponse::bytes(200, b"ok-img"),
        StubResponse::bytes(200, b"0123456789abcdef"),
    ])
    .await;
    let url_ok = format!("{}/ok.png", presigned_server.root_url());
    let url_big = format!("{}/big.png", presigned_server.root_url());

    let api_server = MockServer::start(vec![
        StubResponse::json(
            200,
            &format!(r#"{{"url":"{url_ok}","expiresAt":"2026-12-10T06:00:00Z"}}"#),
        ),
        StubResponse::json(
            200,
            &format!(r#"{{"url":"{url_big}","expiresAt":"2026-12-10T06:00:00Z"}}"#),
        ),
    ])
    .await;

    let client = test_client(&api_server.base_url);
    let ok = client.download_file("jam_1", "file_ok", 10).await.unwrap();
    assert_eq!(ok, b"ok-img");

    let err = client
        .download_file("jam_1", "file_big", 10)
        .await
        .unwrap_err();
    assert!(
        matches!(err, ApiError::FileTooLarge { .. }),
        "expected FileTooLarge, got {err:?}"
    );

    let presigned_reqs = presigned_server.take_recorded().await;
    assert_eq!(presigned_reqs.len(), 2);
    for req in presigned_reqs {
        assert!(!req.headers.contains_key("authorization"));
    }
}

#[tokio::test]
async fn retry_behavior_on_429_and_503_respects_idempotency() {
    let server = MockServer::start(vec![
        // 1. GET /projects -> 429 with Retry-After: 0, then 200
        StubResponse::json(429, r#"{"_tag":"capy/RateLimited","retryAfterSeconds":0}"#)
            .with_header("Retry-After", "0"),
        StubResponse::json(200, r#"{"items":[]}"#),
        // 2. POST /threads/jam_1/message (with clientKey) -> 429 JSON-only retryAfterSeconds: 0, then 200
        StubResponse::json(429, r#"{"_tag":"capy/RateLimited","retryAfterSeconds":0}"#),
        StubResponse::json(200, r#"{"id":"msg_1","deduped":false}"#),
        // 3. POST /threads/jam_1/interrupt (non-idempotent) -> 429, MUST NOT retry
        StubResponse::json(429, r#"{"_tag":"capy/RateLimited","retryAfterSeconds":0}"#)
            .with_header("Retry-After", "0"),
        // 4. POST /threads/jam_1/message with client_key: None -> 429, MUST NOT retry
        StubResponse::json(429, r#"{"_tag":"capy/RateLimited","retryAfterSeconds":0}"#),
        // 5. POST /threads (with requestId) -> 503 then 200
        StubResponse::json(503, r#"{"_tag":"capy/BillingAuthorityUnavailable"}"#)
            .with_header("Retry-After", "0"),
        StubResponse::json(
            200,
            r#"{"id":"jam_new","projectId":null,"authorId":null,"previousAuthorId":null,"title":null,"titleCustom":false,"status":"idle","archived":false,"lastModelId":null,"queuedAt":null,"linearIssue":null,"pullRequestAuthor":null,"usage":{"llmCredits":0,"imageCredits":0,"vmCredits":0,"totalCredits":0},"createdAt":"2026-12-10T00:00:00Z","updatedAt":"2026-12-10T00:00:00Z","lastActivityAt":null,"hasUnreads":false,"mentionCount":0,"owed":false,"member":true}"#,
        ),
    ])
    .await;

    let client = test_client(&server.base_url);

    let projects = client.list_projects().await.expect("GET retried after 429");
    assert_eq!(projects, Vec::new());

    let mut msg_req = SendMessageRequest::new("hello");
    msg_req.delivery = Some(DeliveryMode::Steer);
    let expected_key = msg_req.client_key.clone().unwrap();
    let receipt = client
        .send_message("jam_1", &msg_req)
        .await
        .expect("send_message with clientKey retried");
    assert_eq!(receipt.id, "msg_1");

    let interrupt_err = client
        .interrupt_thread("jam_1")
        .await
        .expect_err("interrupt must not retry");
    assert!(matches!(
        interrupt_err,
        ApiError::RateLimited {
            retry_after: Some(d)
        } if d == Duration::ZERO
    ));

    let no_key_req = SendMessageRequest {
        text: "no key".to_owned(),
        files: None,
        model: None,
        delivery: None,
        client_key: None,
        edit_of: None,
        switch_to: None,
        pull_request_author: None,
    };
    let no_key_err = client
        .send_message("jam_1", &no_key_req)
        .await
        .expect_err("send_message without clientKey must not retry");
    assert!(matches!(no_key_err, ApiError::RateLimited { .. }));

    let create_req = CreateThreadRequest::new("start");
    let expected_request_id = create_req.request_id.clone();
    let created = client
        .create_thread(&create_req)
        .await
        .expect("create_thread with requestId retried on 503");
    assert_eq!(created.id, "jam_new");

    let recorded = server.take_recorded().await;
    assert_eq!(recorded.len(), 8);

    // Both send_message attempts must carry the identical clientKey.
    let send_1: serde_json::Value = serde_json::from_slice(&recorded[2].body).unwrap();
    let send_2: serde_json::Value = serde_json::from_slice(&recorded[3].body).unwrap();
    assert_eq!(send_1["clientKey"], expected_key);
    assert_eq!(send_2["clientKey"], expected_key);

    // Interrupt had only 1 attempt.
    assert_eq!(recorded[4].target, "/api/v1/threads/jam_1/interrupt");

    // Both create_thread attempts must carry the identical requestId.
    let create_1: serde_json::Value = serde_json::from_slice(&recorded[6].body).unwrap();
    let create_2: serde_json::Value = serde_json::from_slice(&recorded[7].body).unwrap();
    assert_eq!(create_1["requestId"], expected_request_id);
    assert_eq!(create_2["requestId"], expected_request_id);
}

#[tokio::test]
async fn error_tag_parsing_maps_401_404_409_402_400() {
    let server = MockServer::start(vec![
        StubResponse::json(401, r#"{"_tag":"capy/Unauthorized"}"#),
        StubResponse::json(404, r#"{"_tag":"capy/ThreadNotFound","threadId":"REXC-1"}"#),
        StubResponse::json(
            409,
            r#"{"_tag":"capy/CrewRefused","reason":"widening","message":"Access would widen","confirmable":true}"#,
        ),
        StubResponse::json(402, r#"{"_tag":"capy/PaidFeatureUnavailable","feature":"bigguy"}"#),
        StubResponse::json(
            400,
            r#"{"_tag":"ModelSelection.Rejected","message":"Model disconnected","candidates":[]}"#,
        ),
    ])
    .await;

    let client = test_client(&server.base_url);

    assert!(matches!(
        client.list_projects().await,
        Err(ApiError::Unauthorized)
    ));

    match client.get_thread("REXC-1").await {
        Err(ApiError::NotFound { tag, resource }) => {
            assert_eq!(tag, "capy/ThreadNotFound");
            assert_eq!(resource, "REXC-1");
        }
        other => panic!("expected NotFound, got {other:?}"),
    }

    match client
        .add_crew(
            "jam_cap",
            &capy_api::models::AddCrewRequest::new("jam_thread"),
        )
        .await
    {
        Err(ApiError::Conflict {
            tag,
            message,
            confirmable,
        }) => {
            assert_eq!(tag, "capy/CrewRefused");
            assert_eq!(message, "Access would widen");
            assert!(confirmable);
        }
        other => panic!("expected Conflict, got {other:?}"),
    }

    match client.create_thread(&CreateThreadRequest::new("hi")).await {
        Err(ApiError::PaymentRequired { tag, message }) => {
            assert_eq!(tag, "capy/PaidFeatureUnavailable");
            assert!(message.contains("bigguy"));
        }
        other => panic!("expected PaymentRequired, got {other:?}"),
    }

    match client
        .send_message("jam_1", &SendMessageRequest::new("hi"))
        .await
    {
        Err(ApiError::InvalidRequest { tag, message }) => {
            assert_eq!(tag, "ModelSelection.Rejected");
            assert_eq!(message, "Model disconnected");
        }
        other => panic!("expected InvalidRequest, got {other:?}"),
    }
}

#[tokio::test]
async fn file_size_guard_rejects_oversized_uploads_before_network() {
    let server = MockServer::start(vec![]).await;
    let client = test_client(&server.base_url);

    let single_too_large = vec![UploadFileSpec {
        name: "huge.bin".to_owned(),
        media_type: "application/octet-stream".to_owned(),
        size_bytes: MAX_FILE_BYTES + 1,
    }];
    let err = client
        .request_file_uploads(&single_too_large)
        .await
        .expect_err("must reject > 250 MiB file");
    assert!(matches!(err, ApiError::FileTooLarge { .. }));

    // 9 * 250 MiB = 2.25 GiB > 2 GiB message limit
    let batch_too_large: Vec<UploadFileSpec> = (0..9)
        .map(|i| UploadFileSpec {
            name: format!("part-{i}.bin"),
            media_type: "application/octet-stream".to_owned(),
            size_bytes: MAX_FILE_BYTES,
        })
        .collect();
    let err = client
        .request_file_uploads(&batch_too_large)
        .await
        .expect_err("must reject > 2 GiB batch");
    assert!(matches!(err, ApiError::FileTooLarge { .. }));

    assert_eq!(server.connections.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn pagination_collect_all_follows_cursor_and_passes_query_params() {
    let server = MockServer::start(vec![
        StubResponse::json(
            200,
            r#"{"items":[{"id":"jam_1","projectId":"proj_1","authorId":null,"previousAuthorId":null,"title":"First","titleCustom":false,"status":"idle","archived":false,"lastModelId":null,"queuedAt":null,"linearIssue":null,"pullRequestAuthor":null,"usage":{"llmCredits":0,"imageCredits":0,"vmCredits":0,"totalCredits":0},"createdAt":"2026-12-10T00:00:00Z","updatedAt":"2026-12-10T00:00:00Z","lastActivityAt":null,"hasUnreads":false,"mentionCount":0,"owed":false,"member":true}],"cursor":"1:jam_1"}"#,
        ),
        StubResponse::json(
            200,
            r#"{"items":[{"id":"jam_2","projectId":"proj_1","authorId":null,"previousAuthorId":null,"title":"Second","titleCustom":false,"status":"working","archived":false,"lastModelId":null,"queuedAt":null,"linearIssue":null,"pullRequestAuthor":null,"usage":{"llmCredits":0,"imageCredits":0,"vmCredits":0,"totalCredits":0},"createdAt":"2026-12-10T00:00:00Z","updatedAt":"2026-12-10T00:00:00Z","lastActivityAt":null,"hasUnreads":false,"mentionCount":0,"owed":false,"member":true}],"cursor":null}"#,
        ),
    ])
    .await;

    let client = test_client(&server.base_url);
    let client_ref = &client;
    let threads = collect_all(|cursor| {
        let query = ListThreadsQuery {
            project_id: Some("proj_1".to_owned()),
            limit: Some(1),
            cursor,
        };
        async move { client_ref.list_threads(&query).await }
    })
    .await
    .unwrap();

    assert_eq!(threads.len(), 2);
    assert_eq!(threads[0].id, "jam_1");
    assert_eq!(threads[1].id, "jam_2");

    let reqs = server.take_recorded().await;
    assert_eq!(reqs[0].target, "/api/v1/threads?projectId=proj_1&limit=1");
    assert_eq!(
        reqs[1].target,
        "/api/v1/threads?projectId=proj_1&limit=1&cursor=1%3Ajam_1"
    );
}
