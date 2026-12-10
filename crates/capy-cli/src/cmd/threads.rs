//! Thread lifecycle, listing, creation, and housekeeping commands.

use capy_api::CapyClient;
use capy_api::models::{
    CreateThreadRequest, DeviceTarget, DeviceWorkspace, ListThreadsQuery, ModelSelection,
    RenameThreadRequest, Thread, ThreadOutcomeKind, ThreadStatus,
};
use capy_api::stream::TranscriptReducer;

use crate::cli::{ReasoningArg, ThreadStatusArg, ThreadsCommand, WorkspaceArg};
use crate::config::{resolve_project_for_read, resolve_project_for_write};
use crate::exit::{CliError, ExitCode};
use crate::output::{OutputConfig, enum_label, format_credits};
use crate::term::sanitize::sanitize_single_line;

const MAX_THREAD_PAGES: usize = 25;

#[allow(clippy::too_many_lines)]
pub async fn run(command: ThreadsCommand, out: OutputConfig) -> Result<ExitCode, CliError> {
    let (client, cfg) = super::load_authenticated_client()?;
    match command {
        ThreadsCommand::Ls {
            project,
            captain,
            status,
            needs_you,
            unread,
            archived,
            limit,
        } => {
            let filter_project = resolve_project_for_read(&client, project.as_deref()).await?;
            let filter_project_id = filter_project.map(|p| p.id);

            let (mut threads, truncated) = if let Some(cap_sel) = captain {
                let cap = super::captains::resolve_captain(&client, &cap_sel).await?;
                let mut crew = client.list_captain_crew(&cap.id).await?;
                if let Some(ref pid) = filter_project_id {
                    crew.retain(|t| t.project_id.as_deref() == Some(pid.as_str()));
                }
                retain_threads(&mut crew, status, needs_you, unread, archived);
                if let Some(max) = limit {
                    crew.truncate(max);
                }
                (crew, false)
            } else {
                list_threads_filtered(
                    &client,
                    filter_project_id,
                    status,
                    needs_you,
                    unread,
                    archived,
                    limit,
                )
                .await?
            };

            if let Some(max) = limit {
                threads.truncate(max);
            }

            if truncated {
                eprintln!(
                    "note: results may be partial (stopped after {MAX_THREAD_PAGES} pages); pass --project or --limit to narrow"
                );
            }

            print_threads(&threads, out)?;
        }
        ThreadsCommand::Show { thread_id } => {
            let thread = client.get_thread(&thread_id).await?;
            print_thread_detail(&thread, out)?;
        }
        ThreadsCommand::New {
            prompt,
            project,
            captain,
            model,
            reasoning,
            device_id,
            workspace,
            workspace_root,
            until_run,
        } => {
            let proj = resolve_project_for_write(&client, project.as_deref(), &cfg).await?;
            let mut req = CreateThreadRequest::new(prompt);
            req.project_id = Some(proj.id);

            if let Some(cap_sel) = captain {
                let cap = super::captains::resolve_captain(&client, &cap_sel).await?;
                req.captain_id = Some(cap.id);
            }

            req.model = model.map(|model_id| ModelSelection {
                model_id,
                reasoning_mode: reasoning.map(ReasoningArg::to_api),
                modes: None,
            });

            if let (Some(dev_id), Some(ws)) = (device_id, workspace) {
                let ws_spec = match ws {
                    WorkspaceArg::Linked => {
                        let root = match workspace_root {
                            Some(r) => r,
                            None => std::env::current_dir()?.to_string_lossy().into_owned(),
                        };
                        DeviceWorkspace::Linked { root, roots: None }
                    }
                    WorkspaceArg::Worktree => DeviceWorkspace::Worktree {
                        base: None,
                        repos: None,
                        start_from_origin: None,
                        root: workspace_root,
                    },
                };
                req.device = Some(DeviceTarget {
                    device_id: dev_id,
                    workspace: ws_spec,
                });
            }

            let thread = client.create_thread(&req).await?;

            if until_run {
                if out.is_tty() {
                    eprintln!("Created thread {}; waiting for run...", thread.id);
                }
                return super::messages::tail_until_run(
                    &client,
                    &thread.id,
                    None,
                    false,
                    TranscriptReducer::new(),
                    out,
                )
                .await;
            }

            if out.is_json() {
                out.print_json(&thread)?;
            } else if out.is_quiet() {
                out.print_ids([thread.id.as_str()])?;
            } else {
                print_thread_detail(&thread, out)?;
            }
        }
        ThreadsCommand::Rename { thread_id, title } => {
            let req = RenameThreadRequest { title: Some(title) };
            let thread = client.rename_thread(&thread_id, &req).await?;
            print_thread_summary(&thread, out)?;
        }
        ThreadsCommand::RegenerateTitle { thread_id } => {
            let thread = client.regenerate_thread_title(&thread_id).await?;
            print_thread_summary(&thread, out)?;
        }
        ThreadsCommand::Archive { thread_ids } => {
            let mut results = Vec::with_capacity(thread_ids.len());
            for id in &thread_ids {
                results.push(client.archive_thread(id).await?);
            }
            if out.is_json() {
                if results.len() == 1 {
                    out.print_json(&results[0])?;
                } else {
                    out.print_json(&results)?;
                }
            } else if out.is_quiet() {
                out.print_ids(results.iter().map(|r| r.thread.id.as_str()))?;
            } else {
                let rows: Vec<Vec<String>> = results
                    .iter()
                    .map(|r| {
                        let paused = r
                            .automation
                            .as_ref()
                            .map(|a| format!("paused automation {}", a.name))
                            .unwrap_or_default();
                        vec![
                            r.thread.id.clone(),
                            enum_label(&r.thread.status),
                            r.thread.archived.to_string(),
                            paused,
                        ]
                    })
                    .collect();
                out.print_table(&["ID", "STATUS", "ARCHIVED", "NOTE"], &rows)?;
            }
        }
        ThreadsCommand::Unarchive { thread_ids } => {
            let mut threads = Vec::with_capacity(thread_ids.len());
            for id in &thread_ids {
                threads.push(client.unarchive_thread(id).await?);
            }
            print_thread_batch(&threads, out)?;
        }
        ThreadsCommand::Read {
            thread_id,
            event_id,
        } => {
            let thread = client.mark_thread_read(&thread_id, &event_id).await?;
            print_thread_summary(&thread, out)?;
        }
        ThreadsCommand::Unread { thread_ids } => {
            let mut threads = Vec::with_capacity(thread_ids.len());
            for id in &thread_ids {
                threads.push(client.mark_thread_unread(id).await?);
            }
            print_thread_batch(&threads, out)?;
        }
        ThreadsCommand::Pin {
            thread_ids,
            user_id,
        } => {
            let res = client.pin_threads(&thread_ids, user_id.as_deref()).await?;
            return handle_pin_result(&res, out);
        }
        ThreadsCommand::Unpin {
            thread_ids,
            user_id,
        } => {
            let res = client
                .unpin_threads(&thread_ids, user_id.as_deref())
                .await?;
            return handle_pin_result(&res, out);
        }
        ThreadsCommand::Subscribe { thread_id } => {
            let thread = client.subscribe_thread(&thread_id).await?;
            print_thread_summary(&thread, out)?;
        }
        ThreadsCommand::Unsubscribe { thread_id } => {
            let thread = client.unsubscribe_thread(&thread_id).await?;
            print_thread_summary(&thread, out)?;
        }
        ThreadsCommand::Takeover { thread_id } => {
            let thread = client.takeover_thread(&thread_id).await?;
            print_thread_summary(&thread, out)?;
        }
    }

    Ok(ExitCode::Ok)
}

async fn list_threads_filtered(
    client: &CapyClient,
    project_id: Option<String>,
    status: Option<ThreadStatusArg>,
    needs_you: bool,
    unread: bool,
    archived: bool,
    limit: Option<usize>,
) -> Result<(Vec<Thread>, bool), CliError> {
    let has_filters = status.is_some() || needs_you || unread || archived;
    let mut collected = Vec::new();
    let mut cursor: Option<String> = None;
    let mut pages_fetched = 0usize;
    let has_more;

    loop {
        let page_limit = if has_filters {
            Some(200)
        } else {
            limit
                .and_then(|n| u32::try_from(n).ok())
                .map(|n| n.min(200))
                .or(Some(200))
        };

        let page = client
            .list_threads(&ListThreadsQuery {
                project_id: project_id.clone(),
                limit: page_limit,
                cursor: cursor.clone(),
            })
            .await?;
        pages_fetched += 1;

        let mut items = page.items;
        retain_threads(&mut items, status, needs_you, unread, archived);
        collected.extend(items);

        if let Some(max) = limit
            && collected.len() >= max
        {
            collected.truncate(max);
            has_more = false;
            break;
        }

        match page.cursor {
            Some(next) if cursor.as_deref() != Some(next.as_str()) => {
                cursor = Some(next);
                if pages_fetched >= MAX_THREAD_PAGES {
                    has_more = true;
                    break;
                }
            }
            _ => {
                has_more = false;
                break;
            }
        }
    }

    Ok((collected, has_more))
}

fn retain_threads(
    threads: &mut Vec<Thread>,
    status: Option<ThreadStatusArg>,
    needs_you: bool,
    unread: bool,
    archived: bool,
) {
    threads.retain(|t| {
        if archived {
            if !t.archived {
                return false;
            }
        } else if matches!(status, Some(ThreadStatusArg::Archived)) {
            if !t.archived && t.status != ThreadStatus::Archived {
                return false;
            }
        } else if t.archived {
            return false;
        }

        if let Some(st) = status
            && t.status != st.to_api()
        {
            return false;
        }
        if needs_you && !t.needs_you {
            return false;
        }
        if unread && !t.has_unreads {
            return false;
        }
        true
    });
}

fn print_threads(threads: &[Thread], out: OutputConfig) -> Result<(), CliError> {
    if out.is_json() {
        return out.print_json(threads);
    }
    if out.is_quiet() {
        return out.print_ids(threads.iter().map(|t| t.id.as_str()));
    }
    let rows: Vec<Vec<String>> = threads
        .iter()
        .map(|t| {
            vec![
                t.id.clone(),
                enum_label(&t.status),
                t.needs_you.to_string(),
                t.has_unreads.to_string(),
                format_credits(t.usage.total_credits),
                t.project_id.clone().unwrap_or_default(),
                t.title.clone().unwrap_or_default(),
            ]
        })
        .collect();
    out.print_table(
        &[
            "ID",
            "STATUS",
            "NEEDS_YOU",
            "UNREAD",
            "CREDITS",
            "PROJECT",
            "TITLE",
        ],
        &rows,
    )
}

fn print_thread_detail(thread: &Thread, out: OutputConfig) -> Result<(), CliError> {
    if out.is_json() {
        return out.print_json(thread);
    }
    if out.is_quiet() {
        return out.print_ids([thread.id.as_str()]);
    }

    let mut pairs = vec![
        ("id", thread.id.clone()),
        (
            "title",
            thread
                .title
                .clone()
                .unwrap_or_else(|| "(untitled)".to_owned()),
        ),
        ("status", enum_label(&thread.status)),
        ("archived", thread.archived.to_string()),
        ("needs_you", thread.needs_you.to_string()),
        ("unread", thread.has_unreads.to_string()),
        (
            "project_id",
            thread
                .project_id
                .clone()
                .unwrap_or_else(|| "(none)".to_owned()),
        ),
        (
            "captain",
            thread.captain.as_ref().map_or_else(
                || "(none)".to_owned(),
                |c| format!("{} ({})", c.name, c.jam_id),
            ),
        ),
        (
            "credits_total",
            format!("{} credits", format_credits(thread.usage.total_credits)),
        ),
        (
            "credits_breakdown",
            format!(
                "llm={} image={} vm={} credits",
                format_credits(thread.usage.llm_credits),
                format_credits(thread.usage.image_credits),
                format_credits(thread.usage.vm_credits),
            ),
        ),
        ("created_at", thread.created_at.clone()),
        ("updated_at", thread.updated_at.clone()),
    ];

    if let Some(ref ask) = thread.ask {
        pairs.push(("ask_kind", enum_label(&ask.kind)));
        if let Some(ref text) = ask.text {
            pairs.push(("ask_text", text.clone()));
        }
    }
    if let Some(ref issue) = thread.linear_issue {
        pairs.push(("issue", issue.key.clone()));
    }
    if let Some(ref model) = thread.last_model_id {
        pairs.push(("last_model", model.clone()));
    }
    if let Some(ref activity) = thread.last_activity_at {
        pairs.push(("last_activity_at", activity.clone()));
    }

    out.print_kv(&pairs)
}

fn print_thread_summary(thread: &Thread, out: OutputConfig) -> Result<(), CliError> {
    if out.is_json() {
        return out.print_json(thread);
    }
    if out.is_quiet() {
        return out.print_ids([thread.id.as_str()]);
    }
    out.print_kv(&[
        ("id", thread.id.clone()),
        ("status", enum_label(&thread.status)),
        ("archived", thread.archived.to_string()),
        ("unread", thread.has_unreads.to_string()),
        ("subscribed", thread.subscribed.to_string()),
        ("title", thread.title.clone().unwrap_or_default()),
    ])
}

fn print_thread_batch(threads: &[Thread], out: OutputConfig) -> Result<(), CliError> {
    if out.is_json() {
        if threads.len() == 1 {
            return out.print_json(&threads[0]);
        }
        return out.print_json(threads);
    }
    if out.is_quiet() {
        return out.print_ids(threads.iter().map(|t| t.id.as_str()));
    }
    let rows: Vec<Vec<String>> = threads
        .iter()
        .map(|t| {
            vec![
                t.id.clone(),
                enum_label(&t.status),
                t.archived.to_string(),
                t.has_unreads.to_string(),
                t.title.clone().unwrap_or_default(),
            ]
        })
        .collect();
    out.print_table(&["ID", "STATUS", "ARCHIVED", "UNREAD", "TITLE"], &rows)
}

fn handle_pin_result(
    res: &capy_api::models::FileThreadsResult,
    out: OutputConfig,
) -> Result<ExitCode, CliError> {
    if out.is_json() {
        out.print_json(res)?;
    } else if out.is_quiet() {
        let ok_ids = res
            .outcomes
            .iter()
            .filter(|o| o.outcome == ThreadOutcomeKind::Ok)
            .map(|o| o.thread_id.as_str());
        out.print_ids(ok_ids)?;
    } else {
        let rows: Vec<Vec<String>> = res
            .outcomes
            .iter()
            .map(|o| vec![o.thread_id.clone(), enum_label(&o.outcome)])
            .collect();
        out.print_table(&["THREAD_ID", "OUTCOME"], &rows)?;
    }

    let failures: Vec<_> = res
        .outcomes
        .iter()
        .filter(|o| o.outcome != ThreadOutcomeKind::Ok)
        .collect();

    if failures.is_empty() {
        return Ok(ExitCode::Ok);
    }

    for f in &failures {
        eprintln!(
            "error: {} -> {}",
            sanitize_single_line(&f.thread_id),
            enum_label(&f.outcome)
        );
    }

    if failures
        .iter()
        .any(|f| f.outcome == ThreadOutcomeKind::NotAllowed)
    {
        return Ok(ExitCode::Auth);
    }
    if failures
        .iter()
        .all(|f| f.outcome == ThreadOutcomeKind::NotFound)
    {
        return Ok(ExitCode::NotFound);
    }
    Ok(ExitCode::Runtime)
}
