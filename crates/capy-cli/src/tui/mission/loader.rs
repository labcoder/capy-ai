//! Bounded snapshot refresh and `1 + 1` SSE worker coordination for `capy tui`.

use std::path::PathBuf;
use std::time::Duration;

use capy_api::models::{
    Captain, DeliveryMode, IssueStatusFilter, ListIssuesQuery, ListThreadsQuery, MessageFile,
    ModelSelection, SendMessageRequest, Thread,
};
use capy_api::{ApiError, CapyClient, ForwardPageParams, PageParams, TranscriptPageParams};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::cmd::messages::{MAX_ULID_CURSOR, select_tail_cursor, upload_attachments};
use crate::tui::mission::overview::UsageBalanceStatus;
use crate::tui::mission::state::MissionAction;
use crate::tui::stream_worker::{
    SubagentStreamUpdate, ThreadStreamUpdate, run_subagent_stream_loop, run_thread_stream_loop,
};

/// Default bounded interval for periodic Captains & Threads snapshot refreshes.
pub const SNAPSHOT_REFRESH_INTERVAL: Duration = Duration::from_secs(30);

/// Fetches one bounded snapshot of Captains and Threads (2 requests total, zero N+1).
pub(crate) async fn fetch_snapshot(
    client: &CapyClient,
    project_id: Option<&str>,
) -> Result<(Vec<Captain>, Vec<Thread>), ApiError> {
    let cap_params = PageParams {
        cursor: None,
        limit: Some(200),
    };
    let thread_query = ListThreadsQuery {
        project_id: project_id.map(ToOwned::to_owned),
        limit: Some(100),
        cursor: None,
    };
    let (cap_page, thread_page) = tokio::try_join!(
        client.list_captains(&cap_params),
        client.list_threads(&thread_query),
    )?;
    let mut captains = cap_page.items;
    if let Some(pid) = project_id {
        captains.retain(|c| c.project_id.as_deref() == Some(pid));
    }
    Ok((captains, thread_page.items))
}

/// Spawns a bounded background snapshot refresh.
pub(crate) fn spawn_snapshot_refresh(
    client: CapyClient,
    project_id: Option<String>,
    tx: mpsc::UnboundedSender<MissionAction>,
) {
    tokio::spawn(async move {
        match fetch_snapshot(&client, project_id.as_deref()).await {
            Ok((captains, threads)) => {
                let _ = tx.send(MissionAction::SnapshotLoaded { captains, threads });
            }
            Err(err) => {
                let _ = tx.send(MissionAction::SnapshotFailed(err.to_string()));
            }
        }
    });
}

/// Lazily loads one Captain's crew list when expanded (`GET /captains/{id}/crew`).
pub(crate) fn spawn_crew_loader(
    client: CapyClient,
    captain_id: String,
    tx: mpsc::UnboundedSender<MissionAction>,
) {
    tokio::spawn(async move {
        match client.list_captain_crew(&captain_id).await {
            Ok(crew) => {
                let _ = tx.send(MissionAction::CrewLoaded { captain_id, crew });
            }
            Err(err) => {
                let _ = tx.send(MissionAction::CrewLoadFailed {
                    captain_id,
                    error: err.to_string(),
                });
            }
        }
    });
}

/// Lazily loads View 3 (Project Overview) data: projects, org issue states, open issues,
/// and optional org-wide usage balance (never failing the view on `403`).
pub(crate) fn spawn_overview_loader(
    client: CapyClient,
    project_id: Option<String>,
    tx: mpsc::UnboundedSender<MissionAction>,
) {
    tokio::spawn(async move {
        let issues_query = ListIssuesQuery {
            project_id: project_id.clone(),
            status: Some(IssueStatusFilter::Open),
            limit: Some(200),
            ..ListIssuesQuery::default()
        };
        let (core_res, balance_res) = tokio::join!(
            async {
                tokio::try_join!(
                    client.list_projects(),
                    client.list_issue_states(),
                    client.list_issues(&issues_query),
                )
            },
            client.get_usage_balance(),
        );

        match core_res {
            Ok((mut projects, issue_states, issue_page)) => {
                if let Some(pid) = project_id.as_deref() {
                    projects.retain(|p| p.id == pid);
                }
                let balance = match balance_res {
                    Ok(b) => UsageBalanceStatus::Loaded(b),
                    Err(ApiError::Forbidden { .. }) => UsageBalanceStatus::Forbidden,
                    Err(err) => UsageBalanceStatus::Unavailable(err.to_string()),
                };
                let _ = tx.send(MissionAction::OverviewLoaded {
                    projects,
                    issue_states,
                    open_issues: issue_page.items,
                    balance,
                });
            }
            Err(err) => {
                let _ = tx.send(MissionAction::OverviewFailed(err.to_string()));
            }
        }
    });
}

/// Lazily loads one Captain's Drive digest (`GET /captains/{id}/digest`).
pub(crate) fn spawn_digest_loader(
    client: CapyClient,
    captain_id: String,
    tx: mpsc::UnboundedSender<MissionAction>,
) {
    tokio::spawn(async move {
        match client.get_captain_digest(&captain_id).await {
            Ok(digest) => {
                let _ = tx.send(MissionAction::DigestLoaded { captain_id, digest });
            }
            Err(err) => {
                let _ = tx.send(MissionAction::DigestLoadFailed {
                    captain_id,
                    error: err.to_string(),
                });
            }
        }
    });
}

/// Spawns the single focused-thread seed + SSE worker (caller aborts any prior worker first).
pub(crate) fn spawn_focused_thread_worker(
    client: CapyClient,
    thread_id: String,
    tx: mpsc::UnboundedSender<MissionAction>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let msg_params = TranscriptPageParams {
            after: None,
            before: Some(MAX_ULID_CURSOR.to_owned()),
            limit: Some(50),
        };
        let sa_params = ForwardPageParams {
            after: None,
            limit: Some(100),
        };

        let initial_cursor = match tokio::try_join!(
            client.get_thread(&thread_id),
            client.list_messages(&thread_id, &msg_params),
            client.list_subagents(&thread_id, &sa_params),
        ) {
            Ok((thread, msg_page, sa_page)) => {
                let cursor = select_tail_cursor(&msg_page);
                if tx
                    .send(MissionAction::ThreadLoaded {
                        thread_id: thread_id.clone(),
                        thread: Box::new(thread),
                        messages: msg_page.items,
                        subagents: sa_page.items,
                        before_cursor: msg_page.before_cursor,
                    })
                    .is_err()
                {
                    return;
                }
                cursor
            }
            Err(err) => {
                let _ = tx.send(MissionAction::ThreadStreamHealth {
                    thread_id: thread_id.clone(),
                    health: crate::tui::state::StreamHealth::Reconnecting {
                        message: err.to_string(),
                    },
                });
                None
            }
        };

        let tid = thread_id.clone();
        run_thread_stream_loop(client, thread_id, initial_cursor, |update| {
            let action = match update {
                ThreadStreamUpdate::Frames(frames) => MissionAction::ThreadStreamFrames {
                    thread_id: tid.clone(),
                    frames,
                },
                ThreadStreamUpdate::Health(health) => MissionAction::ThreadStreamHealth {
                    thread_id: tid.clone(),
                    health,
                },
                ThreadStreamUpdate::ThreadRefreshed(thread) => MissionAction::ThreadRefreshed {
                    thread_id: tid.clone(),
                    thread,
                },
            };
            tx.send(action).is_ok()
        })
        .await;
    })
}

/// Spawns the single expanded-subagent SSE worker (caller aborts any prior worker first).
pub(crate) fn spawn_subagent_worker(
    client: CapyClient,
    thread_id: String,
    subagent_id: String,
    tx: mpsc::UnboundedSender<MissionAction>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let sid = subagent_id.clone();
        run_subagent_stream_loop(client, subagent_id, |update| {
            let action = match update {
                SubagentStreamUpdate::Loaded(messages) => MissionAction::SubagentLoaded {
                    thread_id: thread_id.clone(),
                    subagent_id: sid.clone(),
                    messages,
                },
                SubagentStreamUpdate::Frames(frames) => MissionAction::SubagentStreamFrames {
                    thread_id: thread_id.clone(),
                    subagent_id: sid.clone(),
                    frames,
                },
            };
            tx.send(action).is_ok()
        })
        .await;
    })
}

/// Sends a chat message from View 1 with explicit `delivery` and idempotent `client_key`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_send_message(
    client: CapyClient,
    thread_id: String,
    tx: mpsc::UnboundedSender<MissionAction>,
    text: String,
    files: Vec<MessageFile>,
    delivery: DeliveryMode,
    model: Option<String>,
    client_key: String,
    was_conversation_ask: bool,
) {
    tokio::spawn(async move {
        let mut req = SendMessageRequest::new(text);
        req.delivery = Some(delivery);
        req.client_key = Some(client_key);
        if !files.is_empty() {
            req.files = Some(files);
        }
        req.model = model.map(|model_id| ModelSelection {
            model_id,
            reasoning_mode: None,
            modes: None,
        });
        match client.send_message(&thread_id, &req).await {
            Ok(receipt) => {
                let _ = tx.send(MissionAction::MessageSent {
                    thread_id,
                    receipt_id: receipt.id,
                    deduped: receipt.deduped,
                    was_conversation_ask,
                });
            }
            Err(err) => {
                let _ = tx.send(MissionAction::MessageSendFailed {
                    thread_id,
                    error: err.to_string(),
                });
            }
        }
    });
}

/// Sends an inline `conversation` ask reply from View 2 (Needs-You Inbox).
pub(crate) fn spawn_inbox_reply(
    client: CapyClient,
    thread_id: String,
    tx: mpsc::UnboundedSender<MissionAction>,
    text: String,
    delivery: DeliveryMode,
    client_key: String,
) {
    tokio::spawn(async move {
        let mut req = SendMessageRequest::new(text);
        req.delivery = Some(delivery);
        req.client_key = Some(client_key);
        match client.send_message(&thread_id, &req).await {
            Ok(receipt) => {
                let _ = tx.send(MissionAction::InboxReplySent {
                    thread_id,
                    receipt_id: receipt.id,
                });
            }
            Err(err) => {
                let _ = tx.send(MissionAction::InboxReplyFailed {
                    thread_id,
                    error: err.to_string(),
                });
            }
        }
    });
}

/// Uploads one explicitly confirmed attach chip via `POST /files` + presigned `PUT`.
pub(crate) fn spawn_upload_file(
    client: CapyClient,
    thread_id: String,
    tx: mpsc::UnboundedSender<MissionAction>,
    chip_id: u64,
    path: PathBuf,
) {
    tokio::spawn(async move {
        match upload_attachments(&client, &[path]).await {
            Ok(mut files) => {
                if let Some(file) = files.pop() {
                    let _ = tx.send(MissionAction::ChipUploaded {
                        thread_id,
                        chip_id,
                        file,
                    });
                } else {
                    let _ = tx.send(MissionAction::ChipUploadFailed {
                        thread_id,
                        chip_id,
                        error: "empty upload response".to_owned(),
                    });
                }
            }
            Err(err) => {
                let _ = tx.send(MissionAction::ChipUploadFailed {
                    thread_id,
                    chip_id,
                    error: err.to_string(),
                });
            }
        }
    });
}

/// Refreshes one thread's metadata (and optionally its subagents).
pub(crate) fn spawn_refresh_thread(
    client: CapyClient,
    thread_id: String,
    tx: mpsc::UnboundedSender<MissionAction>,
    include_subagents: bool,
) {
    tokio::spawn(async move {
        if let Ok(thread) = client.get_thread(&thread_id).await {
            let _ = tx.send(MissionAction::ThreadRefreshed {
                thread_id: thread_id.clone(),
                thread: Box::new(thread),
            });
        }
        if include_subagents
            && let Ok(page) = client
                .list_subagents(
                    &thread_id,
                    &ForwardPageParams {
                        after: None,
                        limit: Some(100),
                    },
                )
                .await
        {
            let _ = tx.send(MissionAction::SubagentsRefreshed {
                thread_id,
                subagents: page.items,
            });
        }
    });
}

/// Loads one older page of messages (`GET /threads/{id}/messages?before=<cursor>`).
pub(crate) fn spawn_load_older_messages(
    client: CapyClient,
    thread_id: String,
    before: String,
    tx: mpsc::UnboundedSender<MissionAction>,
) {
    tokio::spawn(async move {
        let params = TranscriptPageParams {
            after: None,
            before: Some(before),
            limit: Some(50),
        };
        match client.list_messages(&thread_id, &params).await {
            Ok(page) => {
                let _ = tx.send(MissionAction::OlderMessagesLoaded {
                    thread_id,
                    messages: page.items,
                    before_cursor: page.before_cursor,
                });
            }
            Err(err) => {
                let _ = tx.send(MissionAction::OlderMessagesFailed {
                    thread_id,
                    error: err.to_string(),
                });
            }
        }
    });
}

/// Sends `POST /threads/{id}/interrupt`.
pub(crate) fn spawn_interrupt(
    client: CapyClient,
    thread_id: String,
    tx: mpsc::UnboundedSender<MissionAction>,
) {
    tokio::spawn(async move {
        match client.interrupt_thread(&thread_id).await {
            Ok(_) => {
                let _ = tx.send(MissionAction::InterruptSent(thread_id));
            }
            Err(err) => {
                let _ = tx.send(MissionAction::InterruptFailed(err.to_string()));
            }
        }
    });
}
