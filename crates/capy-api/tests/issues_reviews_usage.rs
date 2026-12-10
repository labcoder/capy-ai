use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use capy_api::models::{
    CommentIssueRequest, CreateIssueRequest, FindingStatus, FindingStatusUpdate, IssueActorKind,
    IssuePriority, IssueStateType, IssueStatusFilter, ListIssuesQuery, StartReviewRequest,
    UpdateFindingStatusesRequest, UpdateIssueRequest, UsageGranularity, UsageGroupBy,
    UsageReportQuery, UsageSeriesQuery,
};
use capy_api::{ApiKey, CapyClient};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Mutex;

#[derive(Debug, Clone)]
struct RecordedRequest {
    method: String,
    target: String,
    body: Vec<u8>,
}

#[derive(Debug, Clone)]
struct StubResponse {
    status: u16,
    body: Vec<u8>,
}

impl StubResponse {
    fn json(status: u16, body: &str) -> Self {
        Self {
            status,
            body: body.as_bytes().to_vec(),
        }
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

    async fn recorded(&self) -> Vec<RecordedRequest> {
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
        body,
    }
}

async fn write_http_response(socket: &mut tokio::net::TcpStream, resp: &StubResponse) {
    let reason = match resp.status {
        200 => "OK",
        400 => "Bad Request",
        429 => "Too Many Requests",
        503 => "Service Unavailable",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        resp.status,
        resp.body.len()
    );
    socket.write_all(head.as_bytes()).await.expect("write head");
    socket.write_all(&resp.body).await.expect("write body");
    socket.flush().await.expect("flush");
}

fn test_client(base_url: &str) -> CapyClient {
    CapyClient::builder(ApiKey::new("capy_test_secret_12345").expect("key"))
        .base_url(base_url)
        .max_retries(2)
        .max_retry_delay(Duration::from_millis(50))
        .build()
        .expect("client")
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn issues_endpoints_roundtrip_and_link_unlink_bodies() {
    let states_json = r#"{
        "items": [
            {"id":"st_1","name":"In progress","type":"open","icon":"half","color":"blue","isDefault":false},
            {"id":"st_2","name":"Archived Custom","type":"future_type","icon":"box","color":"gray","isDefault":false}
        ]
    }"#;
    let labels_p1 =
        r#"{"items":[{"id":"lbl_1","name":"bug","color":"red"}],"cursor":"c1","total":2}"#;
    let labels_p2 =
        r#"{"items":[{"id":"lbl_2","name":"cli","color":"blue"}],"cursor":null,"total":2}"#;
    let issues_page = r#"{
        "items": [{
            "id":"iss_1","code":"OSC-1608","number":1608,"projectId":"proj_1",
            "title":"T3.3","state":{"id":"st_1","name":"In progress","type":"open"},
            "priority":"high","dueAt":null,"parentId":null,"visibility":"org",
            "assignees":[{"kind":"thread","id":"jam_1","code":"REXC-13"}],
            "labels":[{"id":"lbl_1","name":"bug"}],
            "subIssueCount":0,"closedSubIssueCount":0,"openBlockerCount":0,
            "createdAt":"2026-12-10T00:00:00Z","updatedAt":"2026-12-10T00:05:00Z","closedAt":null
        }],
        "cursor": null
    }"#;
    let detail_json = r#"{
        "id":"iss_1","code":"OSC-1608","number":1608,"projectId":"proj_1",
        "title":"T3.3","state":{"id":"st_1","name":"In progress","type":"open"},
        "priority":"high","dueAt":null,"parentId":null,"visibility":"org",
        "assignees":[{"kind":"thread","id":"jam_1","code":"REXC-13"}],
        "labels":[{"id":"lbl_1","name":"bug"}],
        "subIssueCount":0,"closedSubIssueCount":0,"openBlockerCount":0,
        "createdAt":"2026-12-10T00:00:00Z","updatedAt":"2026-12-10T00:05:00Z","closedAt":null,
        "description":"Body","creator":null,"parent":null,"subIssues":[],
        "pullRequests":[{"repoFullName":"labcoder/capy-ai","number":11,"state":"open"}],
        "threads":[{"id":"jam_1","code":"REXC-13"}],"files":[]
    }"#;
    let comment_json = r#"{
        "id":"cmt_1","parentCommentId":null,"replyToCommentId":null,
        "author":{"kind":"user","id":"user_1","code":null},
        "body":"Shipped","createdAt":"2026-12-10T00:10:00Z","editedAt":null
    }"#;

    let server = MockServer::start(vec![
        StubResponse::json(200, states_json),
        StubResponse::json(200, labels_p1),
        StubResponse::json(200, labels_p2),
        StubResponse::json(200, issues_page),
        StubResponse::json(200, detail_json),
        StubResponse::json(200, detail_json),
        StubResponse::json(200, detail_json),
        StubResponse::json(200, comment_json),
        StubResponse::json(200, detail_json),
        StubResponse::json(200, detail_json),
    ])
    .await;
    let client = test_client(&server.base_url);

    let states = client.list_issue_states().await.expect("states");
    assert_eq!(states.len(), 2);
    assert_eq!(states[0].kind, IssueStateType::Open);
    assert_eq!(
        states[1].kind,
        IssueStateType::Unknown("future_type".to_owned())
    );

    let labels = client.list_issue_labels().await.expect("labels");
    assert_eq!(labels.len(), 2);
    assert_eq!(labels[1].name, "cli");

    let page = client
        .list_issues(&ListIssuesQuery {
            project_id: Some("proj_1".to_owned()),
            status: Some(IssueStatusFilter::Open),
            state_ids: vec!["st_1".to_owned()],
            priorities: vec![IssuePriority::High],
            search: Some("T3.3".to_owned()),
            limit: Some(50),
            cursor: None,
        })
        .await
        .expect("list issues");
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].assignees[0].kind, IssueActorKind::Thread);

    let detail = client.get_issue("OSC-1608").await.expect("get issue");
    assert_eq!(detail.pull_requests[0].number, 11);

    let mut create = CreateIssueRequest::new("proj_1", "New issue");
    create.priority = Some(IssuePriority::Normal);
    let _ = client.create_issue(&create).await.expect("create");

    let _ = client
        .update_issue(
            "OSC-1608",
            &UpdateIssueRequest {
                state_id: Some("st_1".to_owned()),
                ..UpdateIssueRequest::default()
            },
        )
        .await
        .expect("update");

    let comment = client
        .comment_on_issue(
            "OSC-1608",
            &CommentIssueRequest {
                body: "Shipped".to_owned(),
                reply_to: None,
                files: None,
            },
        )
        .await
        .expect("comment");
    assert_eq!(comment.id, "cmt_1");

    let _ = client
        .link_issue("OSC-1608", "labcoder/capy-ai#11")
        .await
        .expect("link");
    let _ = client
        .unlink_issue("OSC-1608", "labcoder/capy-ai#11")
        .await
        .expect("unlink");

    let reqs = server.recorded().await;
    assert_eq!(reqs[3].method, "GET");
    assert!(reqs[3].target.contains("projectId=proj_1"));
    assert!(reqs[3].target.contains("status=open"));
    assert!(reqs[3].target.contains("stateIds=st_1"));
    assert!(reqs[3].target.contains("priorities=high"));
    assert_eq!(reqs[6].method, "PATCH");
    assert_eq!(reqs[6].target, "/api/v1/issues/OSC-1608");
    assert_eq!(reqs[9].method, "DELETE");
    assert_eq!(reqs[9].target, "/api/v1/issues/OSC-1608/links");
    let unlink_body: Value = serde_json::from_slice(&reqs[9].body).expect("unlink body");
    assert_eq!(unlink_body["ref"], "labcoder/capy-ai#11");
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn reviews_handles_200_null_triage_and_start_idempotency() {
    let review_state_json = r#"{
        "threadId": "jam_rev_1",
        "reviewedHeadSha": "abc123",
        "currentRequestId": "req_1",
        "rounds": [{
            "requestId": "req_1",
            "tier": "high",
            "baselineSha": null,
            "status": "completed",
            "trigger": "manual",
            "githubReviewId": "Infinity",
            "title": "Round 1",
            "headSha": "abc123",
            "failureReason": null,
            "failureMessage": null,
            "memory": null,
            "memoryReason": null,
            "memorySelection": "select",
            "createdAt": "2026-12-10T00:00:00Z",
            "settledAt": "2026-12-10T00:01:00Z"
        }],
        "findings": [{
            "id": "find_1",
            "ruleId": null,
            "memory": null,
            "telemetry": null,
            "requestId": "req_1",
            "observingHeadSha": "abc123",
            "githubAnchor": {"headSha":"abc123","file":"src/lib.rs","line":12,"startLine":10,"side":"RIGHT","outdated":false},
            "kind": "issue",
            "severity": "high",
            "confidence": "confirmed",
            "category": "bug",
            "summary": "Null check missing",
            "detail": null,
            "suggestion": null,
            "file": "src/lib.rs",
            "line": 12,
            "startLine": 10,
            "files": ["src/lib.rs"],
            "status": "resolved",
            "statusSource": "user",
            "statusReason": "fixed in commit",
            "githubCommentId": 999,
            "humanResolvedAt": null,
            "githubDeliveryExpired": false,
            "humanResolvedBy": null,
            "humanResolvedHeadSha": null,
            "createdAt": "2026-12-10T00:00:30Z",
            "updatedAt": "2026-12-10T00:02:00Z"
        }]
    }"#;
    let started_json = r#"{
        "reviewId": "rev_1",
        "requestId": "req_2",
        "threadId": "jam_rev_1",
        "headSha": "def456",
        "adopted": false,
        "sourceRecorded": true
    }"#;

    let server = MockServer::start(vec![
        StubResponse::json(200, "null"),
        StubResponse::json(200, review_state_json),
        StubResponse::json(503, r#"{"message":"busy","retryAfterSeconds":0}"#),
        StubResponse::json(200, started_json),
        StubResponse::json(200, review_state_json),
    ])
    .await;
    let client = test_client(&server.base_url);

    let none_review = client
        .get_pull_request_review("labcoder/capy-ai", 10)
        .await
        .expect("200 null returns Ok(None)");
    assert!(none_review.is_none());

    let some_review = client
        .get_pull_request_review("labcoder/capy-ai", 10)
        .await
        .expect("review state")
        .expect("Some");
    assert_eq!(some_review.findings.len(), 1);
    assert!(
        some_review.rounds[0]
            .github_review_id
            .unwrap()
            .is_infinite()
    );

    let mut start_req = StartReviewRequest::new("labcoder/capy-ai", 10);
    start_req.idempotency_key = Some("idem_1".to_owned());
    let started = client.start_review(&start_req).await.expect("start review");
    assert_eq!(started.review_id, "rev_1");

    let triaged = client
        .update_finding_statuses(&UpdateFindingStatusesRequest {
            repo: "labcoder/capy-ai".to_owned(),
            pr_number: 10,
            updates: vec![FindingStatusUpdate {
                finding_id: "find_1".to_owned(),
                status: FindingStatus::Resolved,
                reason: Some("fixed in commit".to_owned()),
            }],
        })
        .await
        .expect("triage");
    assert_eq!(triaged.findings[0].id, "find_1");

    let reqs = server.recorded().await;
    assert_eq!(
        reqs[0].target,
        "/api/v1/reviews/pulls?repo=labcoder%2Fcapy-ai&prNumber=10"
    );
    assert_eq!(reqs[2].method, "POST");
    assert_eq!(reqs[3].method, "POST");
    assert_eq!(reqs[4].target, "/api/v1/reviews/findings/status");
    assert_eq!(server.connections.load(Ordering::SeqCst), 5);
}

#[tokio::test]
async fn usage_report_and_series_deserialize_special_floats() {
    let report_json = r#"{
        "from": "2026-12-01T00:00:00Z",
        "to": "2026-12-10T00:00:00Z",
        "totals": {
            "llmDollars": 12.5,
            "imageDollars": 0.25,
            "vmDollars": 3.0,
            "totalDollars": 15.75,
            "standaloneTokenFeeDollars": 0.0,
            "billedDollars": 15.75
        },
        "tokens": {
            "inputTokens": 10000,
            "outputTokens": 2500,
            "cacheReadTokens": 5000,
            "cacheWriteTokens": 0
        },
        "members": [{
            "principalUserId": "user_1",
            "llmDollars": 12.5,
            "imageDollars": 0.25,
            "vmDollars": 3.0,
            "totalDollars": 15.75,
            "standaloneTokenFeeDollars": 0.0,
            "billedDollars": 15.75
        }],
        "models": [{
            "model": "google/gemini-4-hydrogen",
            "label": "Gemini 4 Hydrogen",
            "dollars": "Infinity",
            "unbilled": false,
            "tokens": {"inputTokens":10000,"outputTokens":2500,"cacheReadTokens":5000,"cacheWriteTokens":0}
        }],
        "images": []
    }"#;
    let series_json = r#"{
        "currency": "USD",
        "from": "2026-12-01T00:00:00Z",
        "to": "2026-12-10T00:00:00Z",
        "granularity": "day",
        "groupBy": ["thread"],
        "items": [{
            "start": "2026-12-09T00:00:00Z",
            "end": "2026-12-10T00:00:00Z",
            "dimensions": {"threadId": "jam_123"},
            "llmDollars": 1.2,
            "imageDollars": 0.0,
            "vmDollars": 0.3,
            "standaloneTokenFeeDollars": 0.0,
            "billedDollars": 1.5,
            "referenceDollars": {"connectedSubscription": 0.0, "byok": 0.0},
            "tokens": {"inputTokens": 500, "outputTokens": 100, "cacheReadTokens": 0, "cacheWriteTokens": 0}
        }],
        "cursor": null
    }"#;

    let server = MockServer::start(vec![
        StubResponse::json(200, report_json),
        StubResponse::json(200, series_json),
    ])
    .await;
    let client = test_client(&server.base_url);

    let report = client
        .get_usage_report(&UsageReportQuery {
            from: Some("2026-12-01".to_owned()),
            to: Some("2026-12-10".to_owned()),
        })
        .await
        .expect("usage report");
    assert!((report.totals.billed_dollars - 15.75).abs() < f64::EPSILON);
    assert!(report.models[0].dollars.is_infinite());

    let series = client
        .get_usage_series(&UsageSeriesQuery {
            granularity: Some(UsageGranularity::Day),
            group_by: vec![UsageGroupBy::Thread],
            project_ids: vec!["proj_1".to_owned()],
            ..UsageSeriesQuery::default()
        })
        .await
        .expect("usage series");
    assert_eq!(series.items.len(), 1);
    assert_eq!(
        series.items[0].dimensions.thread_id.as_deref(),
        Some("jam_123")
    );

    let reqs = server.recorded().await;
    assert_eq!(
        reqs[0].target,
        "/api/v1/usage?from=2026-12-01&to=2026-12-10"
    );
    assert!(reqs[1].target.contains("/api/v1/usage/series?"));
    assert!(reqs[1].target.contains("granularity=day"));
    assert!(reqs[1].target.contains("groupBy=thread"));
    assert!(reqs[1].target.contains("projectIds=proj_1"));
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn list_models_parses_69_models_lenient_nulls_and_retries_503() {
    let mut items_json = Vec::with_capacity(69);
    items_json.push(
        r#"{
            "id": "anthropic/claude-sonnet-4-6",
            "name": "Claude Sonnet 4.6",
            "billing": "Claude Sub",
            "route": "member_seat",
            "reasoningModes": ["low", "medium", "high", "max"],
            "fast": false,
            "pro": true,
            "ultrafast": false
        }"#
        .to_owned(),
    );
    items_json.push(
        r#"{
            "id": "google/gemini-4-hydrogen",
            "name": "Gemini 4 Hydrogen",
            "billing": "Capy API",
            "route": "capy",
            "reasoningModes": ["minimal", "low", "medium", "high", "quantum_future"],
            "fast": true,
            "pro": false,
            "ultrafast": false
        }"#
        .to_owned(),
    );
    items_json.push(
        r#"{
            "id": "openai/gpt-5.4",
            "name": null,
            "billing": null,
            "route": "enterprise_pool",
            "reasoningModes": null,
            "fast": null,
            "pro": null,
            "ultrafast": null
        }"#
        .to_owned(),
    );
    for idx in 3..69 {
        items_json.push(format!(
            r#"{{
                "id": "vendor/model-{idx}",
                "name": "Catalog Model {idx}",
                "billing": "Org Key",
                "route": "org_credential",
                "reasoningModes": ["low", "high"],
                "fast": false,
                "pro": false,
                "ultrafast": false
            }}"#
        ));
    }

    let openapi_payload = format!(
        r#"{{
            "items": [{}],
            "default": {{
                "modelId": "anthropic/claude-sonnet-4-6",
                "source": "personal",
                "skipped": []
            }},
            "extraCatalogMeta": true
        }}"#,
        items_json.join(",")
    );
    let alt_default_payload = r#"{
        "items": [{
            "id": "google/gemini-4-hydrogen",
            "name": "Gemini 4 Hydrogen",
            "billing": "Capy API",
            "route": "capy",
            "reasoningModes": ["high"],
            "fast": false,
            "pro": false,
            "ultrafast": false
        }],
        "defaultModel": "google/gemini-4-hydrogen"
    }"#;

    let server = MockServer::start(vec![
        StubResponse::json(
            503,
            r#"{"message":"temporarily unavailable","retryAfterSeconds":0}"#,
        ),
        StubResponse::json(200, &openapi_payload),
        StubResponse::json(200, alt_default_payload),
    ])
    .await;
    let client = test_client(&server.base_url);

    let list = client.list_models().await.expect("list 69 models");
    assert_eq!(list.items.len(), 69);
    assert_eq!(list.default_model_id(), Some("anthropic/claude-sonnet-4-6"));
    assert_eq!(list.items[0].billing, "Claude Sub");
    assert_eq!(list.items[1].reasoning_modes.len(), 5);
    assert_eq!(list.items[2].name, "");
    assert!(!list.items[2].fast);
    assert_eq!(
        list.items[2].route,
        capy_api::models::ModelRoute::Unknown("enterprise_pool".to_owned())
    );

    let alt = client.list_models().await.expect("alt defaultModel");
    assert_eq!(alt.default_model_id(), Some("google/gemini-4-hydrogen"));

    let reqs = server.recorded().await;
    assert_eq!(reqs.len(), 3);
    assert_eq!(reqs[0].target, "/api/v1/models");
    assert_eq!(reqs[1].target, "/api/v1/models");
}
