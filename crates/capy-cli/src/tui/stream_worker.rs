//! Background SSE stream workers (1 root thread + at most 1 subagent) with 429 polling fallback.

use std::time::{Duration, Instant};

use capy_api::stream::{StreamEvent, StreamFrame, StreamOptions};
use capy_api::{ApiError, CapyClient, ForwardPageParams, RawSseFrame, TranscriptPageParams};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::cmd::messages::{MAX_ULID_CURSOR, is_ulid_cursor, select_tail_cursor};
use crate::tui::state::{AttachAction, StreamHealth};

const COALESCE_WINDOW: Duration = Duration::from_millis(12);
const MAX_COALESCE_FRAMES: usize = 64;
const DEFAULT_POLL_FALLBACK: Duration = Duration::from_secs(5);

/// Spawns the root thread SSE worker with burst coalescing and 429 polling fallback.
pub(crate) fn spawn_root_stream(
    client: CapyClient,
    thread_id: String,
    initial_cursor: Option<String>,
    tx: mpsc::UnboundedSender<AttachAction>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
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
                    let _ = tx.send(AttachAction::StreamHealthChanged(StreamHealth::Live));

                    loop {
                        match stream.next().await {
                            Some(Ok(frame)) => {
                                if let Some(id) = frame.id() {
                                    cursor = Some(id.to_owned());
                                }
                                let (batch, pending_err) =
                                    coalesce_frames(&mut stream, frame, &mut cursor).await;
                                if tx.send(AttachAction::StreamFrames(batch)).is_err() {
                                    return;
                                }
                                if let Some(err) = pending_err {
                                    handle_stream_error(
                                        &client,
                                        &thread_id,
                                        &mut cursor,
                                        &mut backoff,
                                        err,
                                        &tx,
                                    )
                                    .await;
                                    break;
                                }
                            }
                            Some(Err(err)) => {
                                handle_stream_error(
                                    &client,
                                    &thread_id,
                                    &mut cursor,
                                    &mut backoff,
                                    err,
                                    &tx,
                                )
                                .await;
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
                    handle_stream_error(&client, &thread_id, &mut cursor, &mut backoff, err, &tx)
                        .await;
                }
            }
        }
    })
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

async fn handle_stream_error(
    client: &CapyClient,
    thread_id: &str,
    cursor: &mut Option<String>,
    backoff: &mut Duration,
    err: ApiError,
    tx: &mpsc::UnboundedSender<AttachAction>,
) {
    match err {
        ApiError::RateLimited { retry_after } => {
            let wait = retry_after
                .unwrap_or(DEFAULT_POLL_FALLBACK)
                .max(Duration::from_secs(2));
            let _ = tx.send(AttachAction::StreamHealthChanged(
                StreamHealth::PollingFallback {
                    reason: format!("rate limited (429), polling every {}s", wait.as_secs()),
                },
            ));
            tokio::time::sleep(wait).await;

            // Bounded polling fallback step while 429 holds.
            if let Ok(thread) = client.get_thread(thread_id).await {
                let _ = tx.send(AttachAction::ThreadRefreshed(Box::new(thread)));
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
                if !frames.is_empty() {
                    let _ = tx.send(AttachAction::StreamFrames(frames));
                }
            }
        }
        other => {
            let _ = tx.send(AttachAction::StreamHealthChanged(
                StreamHealth::Reconnecting {
                    message: other.to_string(),
                },
            ));
            tokio::time::sleep(*backoff).await;
            *backoff = (*backoff * 2).min(Duration::from_secs(15));
        }
    }
}

/// Spawns the focused subagent SSE worker (at most one active per `capy attach` pane).
pub(crate) fn spawn_subagent_stream(
    client: CapyClient,
    subagent_id: String,
    tx: mpsc::UnboundedSender<AttachAction>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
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
                let _ = tx.send(AttachAction::SubagentLoaded {
                    subagent_id: subagent_id.clone(),
                    messages: page.items,
                });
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
                                if tx
                                    .send(AttachAction::SubagentStreamFrames {
                                        subagent_id: subagent_id.clone(),
                                        frames: vec![frame],
                                    })
                                    .is_err()
                                {
                                    return;
                                }
                            }
                            Err(ApiError::RateLimited { retry_after }) => {
                                tokio::time::sleep(retry_after.unwrap_or(DEFAULT_POLL_FALLBACK))
                                    .await;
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
    })
}
