//! Offline end-to-end tests for the `capy` binary against a local `TcpListener` mock API.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::Value;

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
    content_type: String,
    body: Vec<u8>,
}

impl StubResponse {
    fn json(status: u16, body: &str) -> Self {
        Self {
            status,
            content_type: "application/json".to_owned(),
            body: body.as_bytes().to_vec(),
        }
    }

    fn sse(body: &str) -> Self {
        Self {
            status: 200,
            content_type: "text/event-stream".to_owned(),
            body: body.as_bytes().to_vec(),
        }
    }

    fn bytes(status: u16, body: &[u8]) -> Self {
        Self {
            status,
            content_type: "application/octet-stream".to_owned(),
            body: body.to_vec(),
        }
    }
}

struct MockServer {
    base_url: String,
    recorded: Arc<Mutex<Vec<RecordedRequest>>>,
}

impl MockServer {
    fn start(responses: Vec<StubResponse>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock listener");
        let addr = listener.local_addr().expect("local addr");
        let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
        let recorded = Arc::new(Mutex::new(Vec::new()));

        let q = Arc::clone(&queue);
        let rec = Arc::clone(&recorded);

        thread::spawn(move || {
            for stream_res in listener.incoming() {
                let Ok(mut stream) = stream_res else {
                    break;
                };
                let req = read_http_request(&mut stream);
                rec.lock().expect("lock recorded").push(req);
                let resp = q
                    .lock()
                    .expect("lock queue")
                    .pop_front()
                    .unwrap_or_else(|| StubResponse::json(500, r#"{"message":"no stub"}"#));

                let reason = match resp.status {
                    200 => "OK",
                    401 => "Unauthorized",
                    403 => "Forbidden",
                    404 => "Not Found",
                    409 => "Conflict",
                    429 => "Too Many Requests",
                    _ => "Error",
                };
                let head = format!(
                    "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    resp.status,
                    resp.content_type,
                    resp.body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&resp.body);
                let _ = stream.flush();
            }
        });

        Self {
            base_url: format!("http://{addr}/api/v1"),
            recorded,
        }
    }

    fn url(&self, path: &str) -> String {
        let host_root = self
            .base_url
            .strip_suffix("/api/v1")
            .expect("base_url ends with /api/v1");
        format!("{host_root}{path}")
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.recorded.lock().expect("lock recorded").clone()
    }
}

fn read_http_request(stream: &mut std::net::TcpStream) -> RecordedRequest {
    let mut buf = Vec::new();
    let mut chunk = [0_u8; 4096];

    let header_end = loop {
        let n = stream.read(&mut chunk).expect("read request headers");
        assert!(n > 0, "unexpected EOF before headers complete");
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
    };

    let header_text = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = header_text.split("\r\n");
    let request_line = lines.next().expect("request line");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let target = parts.next().unwrap_or("").to_owned();

    let mut headers = BTreeMap::new();
    let mut content_length = 0_usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_owned();
            if key == "content-length" {
                content_length = val.parse::<usize>().unwrap_or(0);
            }
            headers.insert(key, val);
        }
    }

    let body_start = header_end + 4;
    while buf.len() < body_start + content_length {
        let n = stream.read(&mut chunk).expect("read request body");
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let body = buf[body_start..body_start + content_length].to_vec();

    RecordedRequest {
        method,
        target,
        headers,
        body,
    }
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "capy-cli-int-{label}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn config_path(&self) -> PathBuf {
        self.path.join("config.toml")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn capy_cmd(config_path: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_capy"));
    cmd.env("CAPY_CONFIG", config_path)
        .env_remove("CAPY_API_KEY")
        .env_remove("CAPY_API_BASE_URL")
        .env_remove("CAPY_PROJECT")
        .stdin(Stdio::null());
    cmd
}

fn run_capy(config_path: &Path, args: &[&str], extra_env: &[(&str, &str)]) -> Output {
    let mut cmd = capy_cmd(config_path);
    cmd.args(args);
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    cmd.output().expect("spawn capy")
}

#[test]
fn bare_capy_prints_help_and_exits_zero() {
    let dir = TempDir::new("bare");
    let out = run_capy(&dir.config_path(), &[], &[]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).expect("utf8");
    assert!(
        stdout.contains("Usage: capy"),
        "stdout:
{stdout}"
    );
}

#[test]
fn flag_and_auth_exit_contracts() {
    let dir = TempDir::new("exits");

    // --json --quiet -> exit 2
    let out = run_capy(
        &dir.config_path(),
        &["--json", "--quiet", "projects", "ls"],
        &[],
    );
    assert_eq!(out.status.code(), Some(2));

    // --delivery queue --wait -> exit 2 (even before auth)
    let out = run_capy(
        &dir.config_path(),
        &["send", "jam_1", "hello", "--delivery", "queue", "--wait"],
        &[],
    );
    assert_eq!(out.status.code(), Some(2));

    // config set api_key -> exit 2
    let out = run_capy(
        &dir.config_path(),
        &["config", "set", "api_key", "capy_secret"],
        &[],
    );
    assert_eq!(out.status.code(), Some(2));

    // unauthenticated non-TTY call -> exit 3 without hanging
    let out = run_capy(&dir.config_path(), &["projects", "ls"], &[]);
    assert_eq!(out.status.code(), Some(3));
}

#[test]
fn auth_login_config_permissions_redaction_and_env_precedence() {
    let dir = TempDir::new("auth-config");
    let server = MockServer::start(vec![
        // 1. auth login validation GET /projects
        StubResponse::json(200, r#"{"items":[]}"#),
        // 2. projects ls using CAPY_API_KEY env override
        StubResponse::json(200, r#"{"items":[]}"#),
        // 3. auth status: GET /projects then 403 on GET /usage/balance (must not fail!)
        StubResponse::json(200, r#"{"items":[]}"#),
        StubResponse::json(
            403,
            r#"{"_tag":"capy/Forbidden","message":"org balance requires admin"}"#,
        ),
    ]);

    // auth login --key-stdin
    let mut child = capy_cmd(&dir.config_path());
    child
        .args(["auth", "login", "--key-stdin"])
        .env("CAPY_API_BASE_URL", &server.base_url)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut proc = child.spawn().expect("spawn auth login");
    proc.stdin
        .take()
        .expect("stdin")
        .write_all(b"capy_stored_secret_123\n")
        .expect("write stdin");
    let login_out = proc.wait_with_output().expect("wait auth login");
    assert_eq!(
        login_out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&login_out.stderr)
    );

    // Check 0600 permissions on Unix
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(dir.config_path())
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    // config show --json redacts api_key as capy_***
    let show_out = run_capy(&dir.config_path(), &["config", "show", "--json"], &[]);
    assert_eq!(show_out.status.code(), Some(0));
    let show_stdout = String::from_utf8(show_out.stdout).expect("utf8");
    assert!(!show_stdout.contains("capy_stored_secret_123"));
    let parsed: Value = serde_json::from_str(&show_stdout).expect("json");
    assert_eq!(parsed["apiKey"], "capy_***");

    // CAPY_API_KEY env overrides stored config key
    let proj_out = run_capy(
        &dir.config_path(),
        &["projects", "ls"],
        &[
            ("CAPY_API_BASE_URL", &server.base_url),
            ("CAPY_API_KEY", "capy_env_override_999"),
        ],
    );
    assert_eq!(proj_out.status.code(), Some(0));

    // auth status tolerates 403 on /usage/balance
    let status_out = run_capy(
        &dir.config_path(),
        &["auth", "status", "--json"],
        &[("CAPY_API_BASE_URL", &server.base_url)],
    );
    assert_eq!(status_out.status.code(), Some(0));
    let status_json: Value = serde_json::from_slice(&status_out.stdout).expect("status json");
    assert_eq!(status_json["authenticated"], true);
    assert_eq!(status_json["apiKey"], "capy_***");
    assert!(status_json["balanceError"].as_str().is_some());

    let reqs = server.requests();
    assert_eq!(
        reqs[0].headers.get("authorization").map(String::as_str),
        Some("Bearer capy_stored_secret_123")
    );
    assert_eq!(
        reqs[1].headers.get("authorization").map(String::as_str),
        Some("Bearer capy_env_override_999")
    );
}

#[test]
fn projects_ls_formats_json_quiet_and_tsv() {
    let dir = TempDir::new("projects");
    let projects_body = r#"{
        "items": [
            {
                "id": "proj_1",
                "name": "Rex\tCapy",
                "description": null,
                "code": "REXC",
                "visibility": "team",
                "repos": [{"repoFullName":"labcoder/capy-ai","baseBranch":"main","mode":"primary"}],
                "createdAt": "2026-12-10T00:00:00Z",
                "updatedAt": "2026-12-10T00:00:00Z"
            },
            {
                "id": "proj_2",
                "name": "Sandbox",
                "description": null,
                "code": "SBX",
                "visibility": "private",
                "repos": [],
                "createdAt": "2026-12-10T00:00:00Z",
                "updatedAt": "2026-12-10T00:00:00Z"
            }
        ]
    }"#;
    let server = MockServer::start(vec![
        StubResponse::json(200, projects_body),
        StubResponse::json(200, projects_body),
        StubResponse::json(200, projects_body),
    ]);
    let env = [
        ("CAPY_API_BASE_URL", server.base_url.as_str()),
        ("CAPY_API_KEY", "capy_test_token"),
    ];

    // --json
    let json_out = run_capy(&dir.config_path(), &["projects", "ls", "--json"], &env);
    assert_eq!(json_out.status.code(), Some(0));
    let json_val: Value = serde_json::from_slice(&json_out.stdout).expect("json");
    assert_eq!(json_val.as_array().expect("array").len(), 2);
    assert_eq!(json_val[0]["code"], "REXC");

    // -q
    let quiet_out = run_capy(&dir.config_path(), &["projects", "ls", "-q"], &env);
    assert_eq!(quiet_out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(quiet_out.stdout).expect("utf8"),
        "proj_1\nproj_2\n"
    );

    // piped TSV (no ANSI, tabs sanitized inside cells)
    let tsv_out = run_capy(&dir.config_path(), &["projects", "ls"], &env);
    assert_eq!(tsv_out.status.code(), Some(0));
    let tsv = String::from_utf8(tsv_out.stdout).expect("utf8");
    assert!(!tsv.contains('\x1b'));
    assert_eq!(
        tsv,
        "REXC\tproj_1\tRex Capy\tteam\t1\nSBX\tproj_2\tSandbox\tprivate\t0\n"
    );
}

#[test]
fn threads_ls_needs_you_and_credits_formatting() {
    let dir = TempDir::new("threads-ls");
    let body = r#"{
        "items": [
            {
                "id": "jam_need",
                "projectId": "proj_1",
                "title": "Blocked on approval",
                "status": "idle",
                "archived": false,
                "usage": {"llmCredits":1.0,"imageCredits":0.0,"vmCredits":0.5,"totalCredits":1.5},
                "createdAt": "2026-12-10T00:00:00Z",
                "updatedAt": "2026-12-10T00:00:00Z",
                "needsYou": true,
                "hasUnreads": true
            },
            {
                "id": "jam_idle",
                "projectId": "proj_1",
                "title": "All done",
                "status": "idle",
                "archived": false,
                "usage": {"llmCredits":0,"imageCredits":0,"vmCredits":0,"totalCredits":0},
                "createdAt": "2026-12-10T00:00:00Z",
                "updatedAt": "2026-12-10T00:00:00Z",
                "needsYou": false,
                "hasUnreads": false
            }
        ],
        "cursor": null
    }"#;
    let server = MockServer::start(vec![StubResponse::json(200, body)]);
    let env = [
        ("CAPY_API_BASE_URL", server.base_url.as_str()),
        ("CAPY_API_KEY", "capy_test_token"),
    ];

    let out = run_capy(&dir.config_path(), &["threads", "ls", "--needs-you"], &env);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).expect("utf8");
    assert_eq!(
        stdout,
        "jam_need\tidle\ttrue\ttrue\t1.50\tproj_1\tBlocked on approval\n"
    );
    assert!(!stdout.contains('$'));
}

#[test]
fn send_defaults_to_steer_and_includes_client_key() {
    let dir = TempDir::new("send-steer");
    let server = MockServer::start(vec![StubResponse::json(
        200,
        r#"{"id":"msg_123","deduped":false}"#,
    )]);
    let env = [
        ("CAPY_API_BASE_URL", server.base_url.as_str()),
        ("CAPY_API_KEY", "capy_test_token"),
    ];

    let out = run_capy(
        &dir.config_path(),
        &["send", "jam_42", "Ship it", "--json"],
        &env,
    );
    assert_eq!(out.status.code(), Some(0));

    let reqs = server.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].method, "POST");
    assert_eq!(reqs[0].target, "/api/v1/threads/jam_42/message");
    let sent_body: Value = serde_json::from_slice(&reqs[0].body).expect("json body");
    assert_eq!(sent_body["text"], "Ship it");
    assert_eq!(sent_body["delivery"], "steer");
    assert!(
        sent_body["clientKey"]
            .as_str()
            .is_some_and(|k| !k.is_empty()),
        "expected non-empty clientKey: {sent_body}"
    );
}

#[test]
fn tail_until_run_fetches_tail_page_and_maps_needs_you_and_failed_exit_codes() {
    let dir = TempDir::new("tail-until-run");
    let messages_page = r#"{
        "items": [
            {
                "id": "01M9F900000000000000000001",
                "source": "user",
                "text": "initial",
                "createdAt": "2026-12-10T00:00:00Z"
            },
            {
                "id": "call_999",
                "source": "tool",
                "tool": "bash",
                "text": "done",
                "createdAt": "2026-12-10T00:00:05Z"
            }
        ],
        "cursor": null,
        "beforeCursor": null
    }"#;
    let sse_events = concat!(
        "event: run\ndata: {\"phase\":\"start\"}\n\n",
        "id: evt_1\nevent: transcript\ndata: {\"id\":\"msg_new\",\"source\":\"assistant\",\"text\":\"Need approval\",\"createdAt\":\"2026-12-10T00:01:00Z\"}\n\n",
        "event: done\ndata: {}\n\n"
    );
    let thread_needs_you = r#"{
        "id": "jam_tail",
        "status": "idle",
        "archived": false,
        "usage": {"llmCredits":0,"imageCredits":0,"vmCredits":0,"totalCredits":0},
        "createdAt": "2026-12-10T00:00:00Z",
        "updatedAt": "2026-12-10T00:01:00Z",
        "needsYou": true,
        "ask": {"key":"ask_1","kind":"conversation","text":"Approve PR?"}
    }"#;
    let thread_failed = r#"{
        "id": "jam_tail",
        "status": "failed",
        "archived": false,
        "usage": {"llmCredits":0,"imageCredits":0,"vmCredits":0,"totalCredits":0},
        "createdAt": "2026-12-10T00:00:00Z",
        "updatedAt": "2026-12-10T00:01:00Z",
        "needsYou": false
    }"#;

    let server = MockServer::start(vec![
        StubResponse::json(200, messages_page),
        StubResponse::sse(sse_events),
        StubResponse::json(200, thread_needs_you),
        StubResponse::json(200, messages_page),
        StubResponse::sse(sse_events),
        StubResponse::json(200, thread_failed),
    ]);
    let env = [
        ("CAPY_API_BASE_URL", server.base_url.as_str()),
        ("CAPY_API_KEY", "capy_test_token"),
    ];

    let out1 = run_capy(
        &dir.config_path(),
        &["tail", "jam_tail", "--until-run", "--json"],
        &env,
    );
    assert_eq!(out1.status.code(), Some(10));
    let stdout1 = String::from_utf8(out1.stdout).expect("utf8");
    let lines: Vec<Value> = stdout1
        .lines()
        .map(|l| serde_json::from_str(l).expect("ndjson line"))
        .collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0]["event"], "run");
    assert_eq!(lines[1]["event"], "transcript");
    assert_eq!(lines[1]["id"], "evt_1");
    assert_eq!(lines[2]["event"], "done");

    let out2 = run_capy(
        &dir.config_path(),
        &["tail", "jam_tail", "--until-run"],
        &env,
    );
    assert_eq!(out2.status.code(), Some(11));

    let reqs = server.requests();
    assert_eq!(
        reqs[0].target,
        "/api/v1/threads/jam_tail/messages?before=7ZZZZZZZZZZZZZZZZZZZZZZZZZ&limit=20"
    );
    assert!(
        reqs[1].target.contains(
            "/api/v1/threads/jam_tail/stream?frames=subagent&after=01M9F900000000000000000001&until=run"
        ),
        "unexpected stream target: {}",
        reqs[1].target
    );
}

#[test]
fn send_wait_passes_ulid_receipt_id_as_stream_after_cursor() {
    let dir = TempDir::new("send-wait");
    let sse_events = concat!(
        "event: run\ndata: {\"phase\":\"start\"}\n\n",
        "id: 01M9F900000000000000000003\nevent: transcript\ndata: {\"id\":\"01M9F900000000000000000003\",\"source\":\"assistant\",\"text\":\"Done\",\"createdAt\":\"2026-12-10T00:01:00Z\"}\n\n",
        "event: done\ndata: {}\n\n"
    );
    let thread_idle = r#"{
        "id": "jam_42",
        "status": "idle",
        "archived": false,
        "usage": {"llmCredits":0,"imageCredits":0,"vmCredits":0,"totalCredits":0},
        "createdAt": "2026-12-10T00:00:00Z",
        "updatedAt": "2026-12-10T00:01:00Z",
        "needsYou": false
    }"#;
    let server = MockServer::start(vec![
        StubResponse::json(
            200,
            r#"{"id":"01M9F900000000000000000002","deduped":false}"#,
        ),
        StubResponse::sse(sse_events),
        StubResponse::json(200, thread_idle),
    ]);
    let env = [
        ("CAPY_API_BASE_URL", server.base_url.as_str()),
        ("CAPY_API_KEY", "capy_test_token"),
    ];

    let out = run_capy(
        &dir.config_path(),
        &["send", "jam_42", "Ship it", "--wait", "--json"],
        &env,
    );
    assert_eq!(out.status.code(), Some(0));

    let reqs = server.requests();
    assert_eq!(reqs[0].target, "/api/v1/threads/jam_42/message");
    assert!(
        reqs[1].target.contains(
            "/api/v1/threads/jam_42/stream?frames=subagent&after=01M9F900000000000000000002&until=run"
        ),
        "unexpected stream target: {}",
        reqs[1].target
    );
}

#[test]
fn attachments_get_downloads_presigned_url_without_authorization_header() {
    let dir = TempDir::new("attachments-get");
    let dest = dir.path.join("downloaded.bin");
    let payload = b"raw-binary-content-\x00-ok";

    let s3 = MockServer::start(vec![StubResponse::bytes(200, payload)]);
    let presigned_url = s3.url("/s3/bucket/file_9?sig=abc");
    let api = MockServer::start(vec![StubResponse::json(
        200,
        &format!(r#"{{"url":"{presigned_url}","expiresAt":"2026-12-10T01:00:00Z"}}"#),
    )]);

    let env = [
        ("CAPY_API_BASE_URL", api.base_url.as_str()),
        ("CAPY_API_KEY", "capy_test_token"),
    ];
    let dest_str = dest.to_string_lossy().into_owned();
    let out = run_capy(
        &dir.config_path(),
        &["attachments", "get", "jam_1", "file_9", "-o", &dest_str],
        &env,
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(fs::read(&dest).expect("read downloaded"), payload);

    let api_reqs = api.requests();
    assert_eq!(
        api_reqs[0].headers.get("authorization").map(String::as_str),
        Some("Bearer capy_test_token")
    );
    let s3_reqs = s3.requests();
    assert_eq!(s3_reqs[0].target, "/s3/bucket/file_9?sig=abc");
    assert!(
        !s3_reqs[0].headers.contains_key("authorization"),
        "presigned download must NEVER send Authorization header"
    );
}

#[test]
fn threads_pin_reports_per_thread_failure_on_http_200() {
    let dir = TempDir::new("pin-outcomes");
    let server = MockServer::start(vec![StubResponse::json(
        200,
        r#"{"outcomes":[{"threadId":"jam_1","outcome":"ok"},{"threadId":"jam_missing","outcome":"not_found"}]}"#,
    )]);
    let env = [
        ("CAPY_API_BASE_URL", server.base_url.as_str()),
        ("CAPY_API_KEY", "capy_test_token"),
    ];

    let out = run_capy(
        &dir.config_path(),
        &["threads", "pin", "jam_1", "jam_missing"],
        &env,
    );
    assert_eq!(out.status.code(), Some(4));
    let stderr = String::from_utf8(out.stderr).expect("utf8");
    assert!(stderr.contains("jam_missing"));
}

#[test]
fn not_found_and_rate_limited_exit_codes() {
    let dir = TempDir::new("404-429");
    let server = MockServer::start(vec![
        StubResponse::json(
            404,
            r#"{"_tag":"capy/ThreadNotFound","threadId":"jam_missing"}"#,
        ),
        StubResponse {
            status: 429,
            content_type: "application/json".to_owned(),
            body: br#"{"retryAfterSeconds":60}"#.to_vec(),
        },
    ]);
    let env = [
        ("CAPY_API_BASE_URL", server.base_url.as_str()),
        ("CAPY_API_KEY", "capy_test_token"),
    ];

    let out_404 = run_capy(
        &dir.config_path(),
        &["threads", "show", "jam_missing"],
        &env,
    );
    assert_eq!(out_404.status.code(), Some(4));

    let out_429 = run_capy(&dir.config_path(), &["projects", "ls"], &env);
    assert_eq!(out_429.status.code(), Some(5));
}

#[test]
fn auth_status_handles_unlimited_and_null_remaining_dollars() {
    let dir = TempDir::new("auth-unlimited");
    let server = MockServer::start(vec![
        StubResponse::json(200, r#"{"items":[]}"#),
        StubResponse::json(
            200,
            r#"{"currency":"USD","remainingDollars":null,"unlimited":true}"#,
        ),
    ]);
    let env = [
        ("CAPY_API_BASE_URL", server.base_url.as_str()),
        ("CAPY_API_KEY", "capy_test_token"),
    ];

    let out = run_capy(&dir.config_path(), &["auth", "status"], &env);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).expect("utf8");
    assert!(stdout.contains("balance\tunlimited\n"), "stdout:\n{stdout}");
}

#[test]
fn captains_crew_add_surfaces_confirm_access_hint_on_409() {
    let dir = TempDir::new("crew-409");
    let captain_json = r##"{
        "id": "jam_cap_1",
        "name": "Falcon",
        "avatar": {"kind":"emoji","value":"🦅","background":"#000"},
        "status": "idle",
        "archived": false,
        "usage": {"llmCredits":0,"imageCredits":0,"vmCredits":0,"totalCredits":0},
        "createdAt": "2026-12-10T00:00:00Z",
        "updatedAt": "2026-12-10T00:00:00Z"
    }"##;
    let server = MockServer::start(vec![
        StubResponse::json(200, captain_json),
        StubResponse::json(
            409,
            r#"{"_tag":"capy/CrewRefused","reason":"owner_outside","message":"adding thread widens access","confirmable":true}"#,
        ),
    ]);
    let env = [
        ("CAPY_API_BASE_URL", server.base_url.as_str()),
        ("CAPY_API_KEY", "capy_test_token"),
    ];

    let out = run_capy(
        &dir.config_path(),
        &["captains", "crew", "add", "jam_cap_1", "jam_thread_1"],
        &env,
    );
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8(out.stderr).expect("utf8");
    assert!(stderr.contains("--confirm-access"), "stderr:\n{stderr}");
}

#[test]
fn issues_ls_resolves_state_case_insensitively_and_rejects_unknown_or_ambiguous_state() {
    let dir = TempDir::new("issues-ls");
    let states_json = r#"{
        "items": [
            {"id":"st_open","name":"In progress","type":"open","icon":"half","color":"blue","isDefault":false},
            {"id":"st_dup_1","name":"Blocked","type":"open","icon":"stop","color":"red","isDefault":false},
            {"id":"st_dup_2","name":"blocked","type":"open","icon":"stop","color":"red","isDefault":false}
        ]
    }"#;
    let issues_json = r#"{
        "items": [{
            "id":"iss_1","code":"OSC-1608","number":1608,"projectId":"proj_1",
            "title":"T3.3","state":{"id":"st_open","name":"In progress","type":"open"},
            "priority":"high","dueAt":null,"parentId":null,"visibility":"org",
            "assignees":[],"labels":[],"subIssueCount":0,"closedSubIssueCount":0,
            "openBlockerCount":0,"createdAt":"2026-12-10T00:00:00Z",
            "updatedAt":"2026-12-10T00:05:00Z","closedAt":null
        }],
        "cursor": null
    }"#;

    let server = MockServer::start(vec![
        StubResponse::json(200, states_json),
        StubResponse::json(200, issues_json),
        StubResponse::json(200, states_json),
        StubResponse::json(200, states_json),
    ]);
    let env = [
        ("CAPY_API_BASE_URL", server.base_url.as_str()),
        ("CAPY_API_KEY", "capy_test_token"),
    ];

    let out = run_capy(
        &dir.config_path(),
        &["issues", "ls", "--open", "--state", "in progress", "--json"],
        &env,
    );
    assert_eq!(out.status.code(), Some(0));
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(parsed[0]["code"], "OSC-1608");

    let unknown = run_capy(
        &dir.config_path(),
        &["issues", "ls", "--state", "NoSuchState"],
        &env,
    );
    assert_eq!(unknown.status.code(), Some(2));

    let ambiguous = run_capy(
        &dir.config_path(),
        &["issues", "ls", "--state", "BLOCKED"],
        &env,
    );
    assert_eq!(ambiguous.status.code(), Some(2));

    let reqs = server.requests();
    assert_eq!(reqs[0].target, "/api/v1/issue-states");
    assert!(
        reqs[1]
            .target
            .contains("/api/v1/issues?status=open&stateIds=st_open")
    );
}

#[test]
fn issues_update_merges_add_and_rm_labels_and_links_issue() {
    let dir = TempDir::new("issues-update");
    let detail_before = r#"{
        "id":"iss_1","code":"OSC-1608","number":1608,"projectId":"proj_1",
        "title":"T3.3","state":{"id":"st_1","name":"In progress","type":"open"},
        "priority":"normal","dueAt":null,"parentId":null,"visibility":"org",
        "assignees":[],"labels":[{"id":"lbl_keep","name":"cli"},{"id":"lbl_old","name":"stale"}],
        "subIssueCount":0,"closedSubIssueCount":0,"openBlockerCount":0,
        "createdAt":"2026-12-10T00:00:00Z","updatedAt":"2026-12-10T00:05:00Z","closedAt":null,
        "description":"","creator":null,"parent":null,"subIssues":[],
        "pullRequests":[],"threads":[],"files":[]
    }"#;
    let labels_json = r#"{
        "items": [
            {"id":"lbl_keep","name":"cli","color":"blue"},
            {"id":"lbl_old","name":"stale","color":"gray"},
            {"id":"lbl_new","name":"bug","color":"red"}
        ],
        "cursor": null
    }"#;

    let server = MockServer::start(vec![
        StubResponse::json(200, detail_before),
        StubResponse::json(200, labels_json),
        StubResponse::json(200, detail_before),
        StubResponse::json(200, detail_before),
    ]);
    let env = [
        ("CAPY_API_BASE_URL", server.base_url.as_str()),
        ("CAPY_API_KEY", "capy_test_token"),
    ];

    let out = run_capy(
        &dir.config_path(),
        &[
            "issues",
            "update",
            "OSC-1608",
            "--add-label",
            "BUG",
            "--rm-label",
            "Stale",
            "--json",
        ],
        &env,
    );
    assert_eq!(out.status.code(), Some(0));

    let unlink_out = run_capy(
        &dir.config_path(),
        &[
            "issues",
            "unlink",
            "OSC-1608",
            "labcoder/capy-ai#10",
            "--json",
        ],
        &env,
    );
    assert_eq!(unlink_out.status.code(), Some(0));

    let reqs = server.requests();
    let patch_req = reqs
        .iter()
        .find(|r| r.method == "PATCH")
        .expect("PATCH /issues/OSC-1608");
    let patch_body: Value = serde_json::from_slice(&patch_req.body).expect("patch json");
    assert_eq!(
        patch_body["labelIds"],
        serde_json::json!(["lbl_keep", "lbl_new"])
    );

    let del_req = reqs
        .iter()
        .find(|r| r.method == "DELETE")
        .expect("DELETE /issues/OSC-1608/links");
    let del_body: Value = serde_json::from_slice(&del_req.body).expect("del json");
    assert_eq!(del_body["ref"], "labcoder/capy-ai#10");
}

#[test]
#[allow(clippy::too_many_lines)]
fn reviews_parses_pr_refs_strictly_and_handles_200_null_and_triage() {
    let dir = TempDir::new("reviews-cli");
    let bad_refs = [
        "capy-ai#10",
        "labcoder/#10",
        "/capy-ai#10",
        "a/b/c#10",
        "labcoder/capy-ai#0",
        "labcoder/capy-ai#-3",
        "labcoder/capy-ai#abc",
        "labcoder/capy-ai",
    ];
    for bad in bad_refs {
        let out = run_capy(&dir.config_path(), &["reviews", "show", bad], &[]);
        assert_eq!(
            out.status.code(),
            Some(2),
            "expected exit code 2 for invalid PR ref `{bad}`"
        );
    }

    let triaged_json = r#"{
        "threadId": "jam_rev_1",
        "reviewedHeadSha": "abc123",
        "currentRequestId": "req_1",
        "rounds": [],
        "findings": [{
            "id": "f_1",
            "ruleId": null,
            "memory": null,
            "telemetry": null,
            "requestId": "req_1",
            "observingHeadSha": "abc123",
            "githubAnchor": null,
            "kind": "issue",
            "severity": "medium",
            "confidence": "confirmed",
            "category": "bug",
            "summary": "Fix edge case",
            "detail": null,
            "suggestion": null,
            "file": "src/main.rs",
            "line": 5,
            "startLine": null,
            "files": null,
            "status": "resolved",
            "statusSource": "user",
            "statusReason": "done",
            "githubCommentId": null,
            "humanResolvedAt": null,
            "githubDeliveryExpired": false,
            "humanResolvedBy": null,
            "humanResolvedHeadSha": null,
            "createdAt": "2026-12-10T00:00:00Z",
            "updatedAt": "2026-12-10T00:01:00Z"
        }]
    }"#;

    let server = MockServer::start(vec![
        StubResponse::json(200, "null"),
        StubResponse::json(200, "null"),
        StubResponse::json(200, triaged_json),
    ]);
    let env = [
        ("CAPY_API_BASE_URL", server.base_url.as_str()),
        ("CAPY_API_KEY", "capy_test_token"),
    ];

    let show_plain = run_capy(
        &dir.config_path(),
        &["reviews", "show", "labcoder/capy-ai#99"],
        &env,
    );
    assert_eq!(show_plain.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&show_plain.stdout).trim(),
        "No review found for labcoder/capy-ai#99"
    );

    let show_json = run_capy(
        &dir.config_path(),
        &["reviews", "show", "labcoder/capy-ai#99", "--json"],
        &env,
    );
    assert_eq!(show_json.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&show_json.stdout).trim(), "null");

    let triage = run_capy(
        &dir.config_path(),
        &[
            "reviews",
            "triage",
            "labcoder/capy-ai#10",
            "f_1",
            "--status",
            "resolved",
            "--reason",
            "done",
            "--json",
        ],
        &env,
    );
    assert_eq!(triage.status.code(), Some(0));
    let reqs = server.requests();
    let triage_body: Value = serde_json::from_slice(&reqs[2].body).expect("triage body");
    assert_eq!(triage_body["repo"], "labcoder/capy-ai");
    assert_eq!(triage_body["prNumber"], 10);
    assert_eq!(triage_body["updates"][0]["findingId"], "f_1");
    assert_eq!(triage_body["updates"][0]["status"], "resolved");
    assert_eq!(triage_body["updates"][0]["reason"], "done");
}

#[test]
fn usage_formats_report_series_and_usd_balance_honestly() {
    let dir = TempDir::new("usage-cli");
    let report_json = r#"{
        "from": "2026-12-01T00:00:00Z",
        "to": "2026-12-10T00:00:00Z",
        "totals": {
            "llmDollars": 5.0,
            "imageDollars": 0.5,
            "vmDollars": 1.25,
            "totalDollars": 6.75,
            "standaloneTokenFeeDollars": 0.0,
            "billedDollars": 6.75
        },
        "tokens": {"inputTokens": 100, "outputTokens": 50, "cacheReadTokens": 0, "cacheWriteTokens": 0},
        "members": [],
        "models": [{
            "model": "google/gemini-4-hydrogen",
            "label": "Gemini 4 Hydrogen",
            "dollars": 5.0,
            "unbilled": false,
            "tokens": {"inputTokens": 100, "outputTokens": 50, "cacheReadTokens": 0, "cacheWriteTokens": 0}
        }],
        "images": []
    }"#;
    let balance_json = r#"{
        "currency": "USD",
        "remainingDollars": 42.5,
        "unlimited": false,
        "periodStart": "2026-12-01T00:00:00Z",
        "periodEnd": "2027-01-01T00:00:00Z"
    }"#;

    let server = MockServer::start(vec![
        StubResponse::json(200, report_json),
        StubResponse::json(200, balance_json),
    ]);
    let env = [
        ("CAPY_API_BASE_URL", server.base_url.as_str()),
        ("CAPY_API_KEY", "capy_test_token"),
    ];

    let rep_out = run_capy(&dir.config_path(), &["usage", "--by", "model"], &env);
    assert_eq!(rep_out.status.code(), Some(0));
    let rep_stdout = String::from_utf8_lossy(&rep_out.stdout);
    assert!(
        rep_stdout.contains("google/gemini-4-hydrogen\tGemini 4 Hydrogen\t$5.00\tfalse\t100\t50"),
        "unexpected usage output:\n{rep_stdout}"
    );

    let bal_out = run_capy(&dir.config_path(), &["usage", "balance"], &env);
    assert_eq!(bal_out.status.code(), Some(0));
    let bal_stdout = String::from_utf8_lossy(&bal_out.stdout);
    assert!(
        bal_stdout.contains("remaining_credit_usd\t$42.50 USD (spendable USD credit)"),
        "unexpected balance output:\n{bal_stdout}"
    );

    let bad_combo = run_capy(
        &dir.config_path(),
        &["usage", "--from", "2026-12-01", "balance"],
        &env,
    );
    assert_eq!(bad_combo.status.code(), Some(2));
}

#[test]
fn models_ls_json_search_quiet_and_tsv() {
    let dir = TempDir::new("models-ls");
    let models_json = r#"{
        "items": [
            {
                "id": "anthropic/claude-sonnet-4-6",
                "name": "Claude Sonnet 4.6",
                "billing": "Claude Sub",
                "route": "member_seat",
                "reasoningModes": ["low", "medium", "high"],
                "fast": false,
                "pro": true,
                "ultrafast": false
            },
            {
                "id": "google/gemini-4-hydrogen",
                "name": "Gemini 4 Hydrogen",
                "billing": "Capy API",
                "route": "capy",
                "reasoningModes": ["minimal", "low", "high"],
                "fast": true,
                "pro": false,
                "ultrafast": false
            }
        ],
        "default": {
            "modelId": "anthropic/claude-sonnet-4-6",
            "source": "personal",
            "skipped": []
        }
    }"#;

    let server = MockServer::start(vec![
        StubResponse::json(200, models_json),
        StubResponse::json(200, models_json),
        StubResponse::json(200, models_json),
        StubResponse::json(200, models_json),
    ]);
    let env = [
        ("CAPY_API_KEY", "capy_test_models"),
        ("CAPY_API_BASE_URL", server.base_url.as_str()),
    ];

    let json_out = run_capy(&dir.config_path(), &["models", "ls", "--json"], &env);
    assert_eq!(json_out.status.code(), Some(0));
    let parsed: Value = serde_json::from_slice(&json_out.stdout).expect("parse models json");
    assert_eq!(parsed["items"].as_array().map(Vec::len), Some(2));
    assert_eq!(
        parsed["default"]["modelId"].as_str(),
        Some("anthropic/claude-sonnet-4-6")
    );

    let search_out = run_capy(
        &dir.config_path(),
        &["models", "ls", "--search", "hydrogen", "--json"],
        &env,
    );
    assert_eq!(search_out.status.code(), Some(0));
    let filtered: Value = serde_json::from_slice(&search_out.stdout).expect("parse search json");
    assert_eq!(filtered["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        filtered["items"][0]["id"].as_str(),
        Some("google/gemini-4-hydrogen")
    );

    let quiet_out = run_capy(&dir.config_path(), &["models", "ls", "-q"], &env);
    assert_eq!(quiet_out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&quiet_out.stdout),
        "anthropic/claude-sonnet-4-6
google/gemini-4-hydrogen
"
    );

    let tsv_out = run_capy(&dir.config_path(), &["models", "ls"], &env);
    assert_eq!(tsv_out.status.code(), Some(0));
    let tsv = String::from_utf8_lossy(&tsv_out.stdout);
    assert!(
        tsv.contains("google/gemini-4-hydrogen	Gemini 4 Hydrogen	Capy API	capy	minimal, low, high")
    );
}

#[test]
fn config_set_ui_theme_and_splash_persist_and_show_in_json() {
    let dir = TempDir::new("config-ui");

    let set_theme = run_capy(
        &dir.config_path(),
        &["config", "set", "ui.theme", "capy-warm"],
        &[],
    );
    assert_eq!(set_theme.status.code(), Some(0));

    let set_splash = run_capy(
        &dir.config_path(),
        &["config", "set", "ui.splash", "false"],
        &[],
    );
    assert_eq!(set_splash.status.code(), Some(0));

    let bad_theme = run_capy(
        &dir.config_path(),
        &["config", "set", "ui.theme", "not-a-theme"],
        &[],
    );
    assert_eq!(bad_theme.status.code(), Some(2));

    let show_out = run_capy(&dir.config_path(), &["config", "show", "--json"], &[]);
    assert_eq!(show_out.status.code(), Some(0));
    let parsed: Value = serde_json::from_slice(&show_out.stdout).expect("config json");
    assert_eq!(parsed["uiTheme"].as_str(), Some("capy-warm"));
    assert_eq!(parsed["uiSplash"].as_bool(), Some(false));
}
