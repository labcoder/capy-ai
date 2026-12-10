//! Reconnecting SSE stream handle and verified `until=run` completion helper.

use std::collections::VecDeque;
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::{ACCEPT, HeaderName, HeaderValue};
use serde_json::Value;

use crate::client::CapyClient;
use crate::error::{ApiError, parse_retry_after};
use crate::models::thread::{Thread, ThreadStatus};
use crate::stream::events::{RunPhase, StreamEvent, StreamFrame};
use crate::stream::parser::{DEFAULT_RETRY_DELAY, SseParser};

/// Default upper bound on consecutive failed reconnect/retry attempts.
pub const DEFAULT_MAX_STREAM_RECONNECTS: u32 = 5;

const IDLE_GRACE_DELAY: Duration = Duration::from_millis(250);
const WAIT_RECONNECT_POLL_DELAY: Duration = Duration::from_millis(200);
const LAST_EVENT_ID_HEADER: HeaderName = HeaderName::from_static("last-event-id");

/// Options controlling a thread or subagent SSE stream.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StreamOptions {
    /// Initial resume cursor sent as `after=<cursor>` before any SSE `id:` is seen.
    pub after: Option<String>,
    /// When `true`, passes `until=run` so the server ends the stream with `done` when the run finishes.
    pub until_run: bool,
    /// Maximum consecutive failed reconnect/retry attempts on transient disconnects, `429`, or `503`.
    /// Defaults to [`DEFAULT_MAX_STREAM_RECONNECTS`] when `None`.
    pub max_reconnects: Option<u32>,
}

/// Final confirmed thread state returned by [`CapyClient::wait_for_run_completion`].
#[derive(Debug, Clone, PartialEq)]
pub enum RunCompletion {
    /// Thread settled at rest with no open ask (`needs_you == false`).
    Idle { thread: Box<Thread> },
    /// Thread stopped with an open user ask (`needs_you == true`).
    NeedsYou { thread: Box<Thread> },
    /// Thread reached `status == ThreadStatus::Failed`.
    Failed { thread: Box<Thread> },
    /// Thread is archived (`archived == true` or `status == ThreadStatus::Archived`).
    Archived { thread: Box<Thread> },
}

impl RunCompletion {
    /// Returns the confirmed [`Thread`] snapshot fetched from `GET /threads/{id}`.
    pub fn thread(&self) -> &Thread {
        match self {
            Self::Idle { thread }
            | Self::NeedsYou { thread }
            | Self::Failed { thread }
            | Self::Archived { thread } => thread,
        }
    }
}

#[derive(Debug, Clone)]
enum StreamTarget {
    Thread(String),
    Subagent(String),
}

/// Live Capy SSE stream with transparent `Last-Event-ID` resume and bounded backoff.
///
/// Dropping this handle closes the underlying HTTP stream immediately.
#[derive(Debug)]
pub struct EventStream {
    client: CapyClient,
    target: StreamTarget,
    initial_after: Option<String>,
    until_run: bool,
    max_reconnects: u32,
    parser: SseParser,
    pending: VecDeque<StreamFrame>,
    response: Option<reqwest::Response>,
    received_frame_on_conn: bool,
    consecutive_failures: u32,
    closed: bool,
}

impl EventStream {
    async fn open(
        client: CapyClient,
        target: StreamTarget,
        opts: StreamOptions,
    ) -> Result<Self, ApiError> {
        let max_reconnects = opts.max_reconnects.unwrap_or(DEFAULT_MAX_STREAM_RECONNECTS);
        let mut stream = Self {
            client,
            target,
            initial_after: opts.after,
            until_run: opts.until_run,
            max_reconnects,
            parser: SseParser::new(),
            pending: VecDeque::new(),
            response: None,
            received_frame_on_conn: false,
            consecutive_failures: 0,
            closed: false,
        };
        stream.connect().await?;
        Ok(stream)
    }

    /// Returns the most recent SSE `id:` cursor observed on this stream.
    pub fn last_event_id(&self) -> Option<&str> {
        self.parser.last_event_id()
    }

    /// Returns the active reconnect base delay (server-advertised `retry:` or 2000ms default).
    pub fn retry_delay(&self) -> Duration {
        self.parser.retry_delay().unwrap_or(DEFAULT_RETRY_DELAY)
    }

    /// Reads the next decoded [`StreamFrame`], transparently reconnecting with
    /// `Last-Event-ID` on unexpected EOF or transport failures before `done`/`error`.
    ///
    /// Returns `None` after a terminal `done` or `error` frame has been yielded.
    pub async fn next(&mut self) -> Option<Result<StreamFrame, ApiError>> {
        if self.closed {
            return None;
        }

        loop {
            if let Some(frame) = self.pending.pop_front() {
                if matches!(frame.event, StreamEvent::Done | StreamEvent::Error(_)) {
                    self.closed = true;
                    self.response = None;
                }
                return Some(Ok(frame));
            }

            if self.response.is_none()
                && let Err(err) = self.connect().await
            {
                self.closed = true;
                return Some(Err(err));
            }

            let chunk_result = match self.response.as_mut() {
                Some(resp) => resp.chunk().await,
                None => continue,
            };

            match chunk_result {
                Ok(Some(bytes)) => {
                    let raw_frames = match self.parser.push(&bytes) {
                        Ok(frames) => frames,
                        Err(err) => {
                            self.closed = true;
                            self.response = None;
                            return Some(Err(err.into()));
                        }
                    };
                    if !raw_frames.is_empty() {
                        self.received_frame_on_conn = true;
                        self.consecutive_failures = 0;
                    }
                    for raw in raw_frames {
                        match raw.decode() {
                            Ok(event) => self.pending.push_back(StreamFrame { raw, event }),
                            Err(err) => {
                                self.closed = true;
                                self.response = None;
                                return Some(Err(err));
                            }
                        }
                    }
                }
                Ok(None) => {
                    // Server closed the TCP stream without a terminal `done` or `error` frame.
                    if let Err(err) = self.prepare_reconnect(None).await {
                        self.closed = true;
                        return Some(Err(err));
                    }
                }
                Err(err) => {
                    if let Err(fatal) = self.prepare_reconnect(Some(err)).await {
                        self.closed = true;
                        return Some(Err(fatal));
                    }
                }
            }
        }
    }

    async fn prepare_reconnect(
        &mut self,
        transport_err: Option<reqwest::Error>,
    ) -> Result<(), ApiError> {
        self.response = None;
        self.parser.reset_connection_buffers();

        let attempt = if self.received_frame_on_conn {
            self.received_frame_on_conn = false;
            self.consecutive_failures = 0;
            0
        } else {
            self.consecutive_failures
        };

        if attempt >= self.max_reconnects {
            return Err(match transport_err {
                Some(err) => ApiError::Transport(err),
                None => ApiError::Stream {
                    message: "SSE stream closed unexpectedly before done or error".to_owned(),
                },
            });
        }
        self.consecutive_failures = attempt + 1;

        let delay = self.reconnect_backoff(attempt);
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        Ok(())
    }

    async fn connect(&mut self) -> Result<(), ApiError> {
        let mut attempt: u32 = 0;
        loop {
            let (segments, mut query) = match &self.target {
                StreamTarget::Thread(id) => (
                    vec!["threads", id.as_str(), "stream"],
                    vec![("frames", "subagent")],
                ),
                StreamTarget::Subagent(id) => {
                    (vec!["subagents", id.as_str(), "stream"], Vec::new())
                }
            };

            let sse_cursor = self.parser.last_event_id().map(ToOwned::to_owned);
            if sse_cursor.is_none()
                && let Some(after) = self.initial_after.as_deref()
            {
                query.push(("after", after));
            }
            if self.until_run {
                query.push(("until", "run"));
            }

            let url = self.client.endpoint_url(&segments, &query)?;
            let mut req = self
                .client
                .http_client()
                .get(url.clone())
                .bearer_auth(self.client.api_key().as_str())
                .header(ACCEPT, "text/event-stream");

            if let Some(ref last_id) = sse_cursor {
                let value = HeaderValue::from_str(last_id).map_err(|err| {
                    ApiError::InvalidConfig(format!("invalid Last-Event-ID header value: {err}"))
                })?;
                req = req.header(LAST_EVENT_ID_HEADER, value);
            }

            let resp = match req.send().await {
                Ok(resp) => resp,
                Err(err) => {
                    if attempt < self.max_reconnects {
                        let delay = self.reconnect_backoff(attempt);
                        if !delay.is_zero() {
                            tokio::time::sleep(delay).await;
                        }
                        attempt += 1;
                        continue;
                    }
                    return Err(ApiError::Transport(err));
                }
            };

            let status = resp.status();
            if status.is_success() {
                self.response = Some(resp);
                self.received_frame_on_conn = false;
                return Ok(());
            }

            let headers = resp.headers().clone();
            let body_text = resp.text().await.unwrap_or_default();
            let err = ApiError::from_http_response(status, &headers, &body_text, url.path());

            let delay = match status {
                StatusCode::TOO_MANY_REQUESTS => match &err {
                    ApiError::RateLimited {
                        retry_after: Some(d),
                    } => Some(*d),
                    _ => Some(self.reconnect_backoff(attempt)),
                },
                StatusCode::BAD_GATEWAY
                | StatusCode::SERVICE_UNAVAILABLE
                | StatusCode::GATEWAY_TIMEOUT => {
                    let parsed = parse_retry_after(
                        &headers,
                        serde_json::from_str::<Value>(&body_text).ok().as_ref(),
                    );
                    Some(parsed.unwrap_or_else(|| self.reconnect_backoff(attempt)))
                }
                // 401, 403, 404, 400, 500, etc. fail immediately without retrying.
                _ => None,
            };

            if let Some(wait_for) = delay
                && attempt < self.max_reconnects
                && wait_for <= self.client.max_retry_delay()
            {
                if !wait_for.is_zero() {
                    tokio::time::sleep(wait_for).await;
                }
                attempt += 1;
                continue;
            }

            return Err(err);
        }
    }

    fn reconnect_backoff(&self, attempt: u32) -> Duration {
        let base = self.retry_delay();
        let factor = 1_u32.checked_shl(attempt.min(5)).unwrap_or(32);
        let scaled = base.saturating_mul(factor);
        scaled.min(self.client.max_retry_delay())
    }
}

impl CapyClient {
    /// Opens an SSE stream for a thread (`GET /threads/{threadId}/stream?frames=subagent`).
    ///
    /// Uses the client's shared `reqwest::Client` (45s read timeout, no total request timeout)
    /// and transparently resumes via `Last-Event-ID` on unexpected mid-stream disconnects.
    pub async fn stream_thread(
        &self,
        thread_id: &str,
        opts: StreamOptions,
    ) -> Result<EventStream, ApiError> {
        EventStream::open(
            self.clone(),
            StreamTarget::Thread(thread_id.to_owned()),
            opts,
        )
        .await
    }

    /// Opens an SSE stream for a subagent (`GET /subagents/{subagentId}/stream`).
    pub async fn stream_subagent(
        &self,
        subagent_id: &str,
        opts: StreamOptions,
    ) -> Result<EventStream, ApiError> {
        EventStream::open(
            self.clone(),
            StreamTarget::Subagent(subagent_id.to_owned()),
            opts,
        )
        .await
    }

    /// Streams a thread with `until=run` until the active run settles, then confirms the final
    /// thread state via `GET /threads/{threadId}` (looping while `Working`/`Waiting` or
    /// `queued_at.is_some()`, with a bounded grace check for brief post-create/send `idle` races).
    pub async fn wait_for_run_completion(
        &self,
        thread_id: &str,
        opts: StreamOptions,
    ) -> Result<RunCompletion, ApiError> {
        self.wait_for_run_completion_with(thread_id, opts, |_| {})
            .await
    }

    /// Same as [`Self::wait_for_run_completion`], invoking `on_frame` for every decoded frame
    /// received across stream cycles.
    pub async fn wait_for_run_completion_with<F>(
        &self,
        thread_id: &str,
        mut opts: StreamOptions,
        mut on_frame: F,
    ) -> Result<RunCompletion, ApiError>
    where
        F: FnMut(&StreamFrame),
    {
        opts.until_run = true;
        let mut cursor = opts.after.clone();
        let mut saw_run_activity = false;
        let mut did_idle_grace_check = false;

        loop {
            let stream_opts = StreamOptions {
                after: cursor.clone(),
                until_run: true,
                max_reconnects: opts.max_reconnects,
            };
            let mut stream = self.stream_thread(thread_id, stream_opts).await?;
            let mut cycle_had_activity = false;

            while let Some(frame_res) = stream.next().await {
                let frame = frame_res?;
                if let Some(id) = frame.id() {
                    cursor = Some(id.to_owned());
                }
                match &frame.event {
                    StreamEvent::Run(run) if run.phase == RunPhase::Start => {
                        saw_run_activity = true;
                        cycle_had_activity = true;
                    }
                    StreamEvent::Status(status)
                        if matches!(
                            status.status,
                            ThreadStatus::Working | ThreadStatus::Waiting
                        ) =>
                    {
                        saw_run_activity = true;
                        cycle_had_activity = true;
                    }
                    StreamEvent::Transcript(_)
                    | StreamEvent::Assistant(_)
                    | StreamEvent::ToolCall(_) => {
                        saw_run_activity = true;
                        cycle_had_activity = true;
                    }
                    StreamEvent::Error(err) => {
                        on_frame(&frame);
                        return Err(err.clone().into_api_error());
                    }
                    _ => {}
                }
                on_frame(&frame);
            }

            if let Some(id) = stream.last_event_id() {
                cursor = Some(id.to_owned());
            }

            let mut thread = self.get_thread(thread_id).await?;
            loop {
                if let Some(completion) = classify_terminal_thread(&thread) {
                    return Ok(completion);
                }
                if is_thread_active(&thread) {
                    saw_run_activity = true;
                    if !cycle_had_activity {
                        tokio::time::sleep(WAIT_RECONNECT_POLL_DELAY).await;
                    }
                    break;
                }
                if !saw_run_activity && !did_idle_grace_check {
                    did_idle_grace_check = true;
                    tokio::time::sleep(IDLE_GRACE_DELAY).await;
                    thread = self.get_thread(thread_id).await?;
                    continue;
                }
                return Ok(RunCompletion::Idle {
                    thread: Box::new(thread),
                });
            }
        }
    }
}

fn is_thread_active(thread: &Thread) -> bool {
    matches!(thread.status, ThreadStatus::Working | ThreadStatus::Waiting)
        || thread.queued_at.is_some()
}

fn classify_terminal_thread(thread: &Thread) -> Option<RunCompletion> {
    if thread.archived || thread.status == ThreadStatus::Archived {
        return Some(RunCompletion::Archived {
            thread: Box::new(thread.clone()),
        });
    }
    if thread.status == ThreadStatus::Failed {
        return Some(RunCompletion::Failed {
            thread: Box::new(thread.clone()),
        });
    }
    if !is_thread_active(thread) && thread.needs_you {
        return Some(RunCompletion::NeedsYou {
            thread: Box::new(thread.clone()),
        });
    }
    None
}
