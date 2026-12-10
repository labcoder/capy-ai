//! Background SSE stream workers (1 root thread + at most 1 subagent) with 429 polling fallback.

use std::time::{Duration, Instant};

use capy_api::models::{Message, Thread};
use capy_api::stream::{StreamEvent, StreamFrame, StreamOptions};
use capy_api::{ApiError, CapyClient, ForwardPageParams, RawSseFrame, TranscriptPageParams};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::cmd::messages::{MAX_ULID_CURSOR, is_ulid_cursor, select_tail_cursor};
use crate::tui::state::{AttachAction, StreamHealth};

const COALESCE_WINDOW: Duration = Duration::from_millis(12);
const MAX_COALESCE_FRAMES: usize = 64;
const DEFAULT_POLL_FALLBACK: Duration = Duration::from_secs(5);

/// Incremental update emitted by [`run_thread_stream_loop`].
pub(crate) enum ThreadStreamUpdate {
    Frames(Vec<StreamFrame>),
    Health(StreamHealth),
    ThreadRefreshed(Box<Thread>),
}

/// Incremental update emitted by [`run_subagent_stream_loop`].
pub(crate) enum SubagentStreamUpdate {
    Loaded(Vec<Message>),
    Frames(Vec<StreamFrame>),
}

/// Spawns the root thread SSE worker with burst coalescing and 429 polling fallback.
pub(crate) fn spawn_root_stream(
    client: CapyClient,
    thread_id: String,
    initial_cursor: Option<String>,
    tx: mpsc::UnboundedSender<AttachAction>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        run_thread_stream_loop(client, thread_id, initial_cursor, |update| {
            let action = match update {
                ThreadStreamUpdate::Frames(frames) => AttachAction::StreamFrames(frames),
                ThreadStreamUpdate::Health(health) => AttachAction::StreamHealthChanged(health),
                ThreadStreamUpdate::ThreadRefreshed(thread) => {
                    AttachAction::ThreadRefreshed(thread)
                }
            };
            tx.send(action).is_ok()
        })
        .await;
    })
}

/// Runs a single-thread SSE loop with burst coalescing and 429 polling fallback.
///
/// Stops cleanly when `emit` returns `false` (receiver dropped).
pub(crate) async fn run_thread_stream_loop<F>(
    client: CapyClient,
    thread_id: String,
    initial_cursor: Option<String>,
    mut emit: F,
) where
    F: FnMut(ThreadStreamUpdate) -> bool,
{
    let mut cursor = initial_cursor;
    let mut backoff = Duration::from_secs(2);

    loop {
        let stream_res = client
            .stream_thread(
                &thread_id,
                StreamOptions {
                    after: cursor.clone(),
                    until_run: false,
                    max_reconnects: None,
                },
            )
            .await;

        match stream_res {
            Ok(mut stream) => {
                backoff = Duration::from_secs(2);
                if !emit(ThreadStreamUpdate::Health(StreamHealth::Live)) {
                    return;
                }

                loop {
                    match stream.next().await {
                        Some(Ok(frame)) => {
                            if let Some(id) = frame.id() {
                                cursor = Some(id.to_owned());
                            }
                            let (batch, pending_err) =
                                coalesce_frames(&mut stream, frame, &mut cursor).await;
                            if !emit(ThreadStreamUpdate::Frames(batch)) {
                                return;
                            }
                            if let Some(err) = pending_err {
                                if !handle_stream_error(
                                    &client,
                                    &thread_id,
                                    &mut cursor,
                                    &mut backoff,
                                    err,
                                    &mut emit,
                                )
                                .await
                                {
                                    return;
                                }
                                break;
                            }
                        }
                        Some(Err(err)) => {
                            if !handle_stream_error(
                                &client,
                                &thread_id,
                                &mut cursor,
                                &mut backoff,
                                err,
                                &mut emit,
                            )
                            .await
                            {
                                return;
                            }
                            break;
                        }
                        None => {
                            tokio::time::sleep(backoff).await;
                            break;
                        }
                    }
                }
            }
            Err(err) => {
                if !handle_stream_error(
                    &client,
                    &thread_id,
                    &mut cursor,
                    &mut backoff,
                    err,
                    &mut emit,
                )
                .await
                {
                    return;
                }
            }
        }
    }
}

async fn coalesce_frames(
    stream: &mut capy_api::EventStream,
    first: StreamFrame,
    cursor: &mut Option<String>,
) -> (Vec<StreamFrame>, Option<ApiError>) {
    let mut batch = vec![first];
    let mut pending_err = None;
    let deadline = Instant::now() + COALESCE_WINDOW;

    while batch.len() < MAX_COALESCE_FRAMES {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            break;
        }
        match tokio::time::timeout(rem, stream.next()).await {
            Ok(Some(Ok(next_frame))) => {
                if let Some(id) = next_frame.id() {
                    *cursor = Some(id.to_owned());
                }
                batch.push(next_frame);
            }
            Ok(Some(Err(err))) => {
                pending_err = Some(err);
                break;
            }
            Ok(None) | Err(_) => break,
        }
    }

    (batch, pending_err)
}

async fn handle_stream_error<F>(
    client: &CapyClient,
    thread_id: &str,
    cursor: &mut Option<String>,
    backoff: &mut Duration,
    err: ApiError,
    emit: &mut F,
) -> bool
where
    F: FnMut(ThreadStreamUpdate) -> bool,
{
    match err {
        ApiError::RateLimited { retry_after } => {
            let wait = retry_after
                .unwrap_or(DEFAULT_POLL_FALLBACK)
                .max(Duration::from_secs(2));
            if !emit(ThreadStreamUpdate::Health(StreamHealth::PollingFallback {
                reason: format!("rate limited (429), polling every {}s", wait.as_secs()),
            })) {
                return false;
            }
            tokio::time::sleep(wait).await;

            // Bounded polling fallback step while 429 holds.
            if let Ok(thread) = client.get_thread(thread_id).await
                && !emit(ThreadStreamUpdate::ThreadRefreshed(Box::new(thread)))
            {
                return false;
            }
            if let Ok(page) = client
                .list_messages(
                    thread_id,
                    &TranscriptPageParams {
                        after: cursor.clone(),
                        before: cursor.is_none().then(|| MAX_ULID_CURSOR.to_owned()),
                        limit: Some(50),
                    },
                )
                .await
            {
                if let Some(next_cursor) = select_tail_cursor(&page) {
                    *cursor = Some(next_cursor);
                }
                let frames: Vec<StreamFrame> = page
                    .items
                    .into_iter()
                    .map(|msg| StreamFrame {
                        raw: RawSseFrame {
                            event: "transcript".to_owned(),
                            id: Some(msg.id.clone()),
                            data: String::new(),
                        },
                        event: StreamEvent::Transcript(Box::new(msg)),
                    })
                    .collect();
                if !frames.is_empty() && !emit(ThreadStreamUpdate::Frames(frames)) {
                    return false;
                }
            }
        }
        other => {
            if !emit(ThreadStreamUpdate::Health(StreamHealth::Reconnecting {
                message: other.to_string(),
            })) {
                return false;
            }
            tokio::time::sleep(*backoff).await;
            *backoff = (*backoff * 2).min(Duration::from_secs(15));
        }
    }
    true
}

/// Spawns the focused subagent SSE worker (at most one active per pane).
pub(crate) fn spawn_subagent_stream(
    client: CapyClient,
    subagent_id: String,
    tx: mpsc::UnboundedSender<AttachAction>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let id = subagent_id.clone();
        run_subagent_stream_loop(client, subagent_id, |update| {
            let action = match update {
                SubagentStreamUpdate::Loaded(messages) => AttachAction::SubagentLoaded {
                    subagent_id: id.clone(),
                    messages,
                },
                SubagentStreamUpdate::Frames(frames) => AttachAction::SubagentStreamFrames {
                    subagent_id: id.clone(),
                    frames,
                },
            };
            tx.send(action).is_ok()
        })
        .await;
    })
}

/// Runs a single-subagent seed + SSE loop with 429 backoff.
pub(crate) async fn run_subagent_stream_loop<F>(
    client: CapyClient,
    subagent_id: String,
    mut emit: F,
) where
    F: FnMut(SubagentStreamUpdate) -> bool,
{
    let mut cursor = match client
        .list_subagent_messages(
            &subagent_id,
            &ForwardPageParams {
                after: None,
                limit: Some(50),
            },
        )
        .await
    {
        Ok(page) => {
            let next = page
                .cursor
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .or_else(|| {
                    page.items
                        .iter()
                        .rev()
                        .find(|m| is_ulid_cursor(&m.id))
                        .map(|m| m.id.clone())
                });
            if !emit(SubagentStreamUpdate::Loaded(page.items)) {
                return;
            }
            next
        }
        Err(_) => None,
    };

    let mut backoff = Duration::from_secs(2);
    loop {
        match client
            .stream_subagent(
                &subagent_id,
                StreamOptions {
                    after: cursor.clone(),
                    until_run: false,
                    max_reconnects: None,
                },
            )
            .await
        {
            Ok(mut stream) => {
                backoff = Duration::from_secs(2);
                while let Some(item) = stream.next().await {
                    match item {
                        Ok(frame) => {
                            if let Some(id) = frame.id() {
                                cursor = Some(id.to_owned());
                            }
                            if !emit(SubagentStreamUpdate::Frames(vec![frame])) {
                                return;
                            }
                        }
                        Err(ApiError::RateLimited { retry_after }) => {
                            tokio::time::sleep(retry_after.unwrap_or(DEFAULT_POLL_FALLBACK)).await;
                            break;
                        }
                        Err(_) => break,
                    }
                }
            }
            Err(ApiError::RateLimited { retry_after }) => {
                tokio::time::sleep(retry_after.unwrap_or(DEFAULT_POLL_FALLBACK)).await;
            }
            Err(_) => {
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(15));
            }
        }
    }
}
