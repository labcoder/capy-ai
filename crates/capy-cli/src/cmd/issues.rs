//! Issue commands: ls, show, create, update, comment, link, unlink.

use capy_api::CapyClient;
use capy_api::models::{
    CommentIssueRequest, CreateIssueRequest, Issue, IssueActor, IssueComment, IssueDetail,
    IssueLabel, IssueState, IssueStatusFilter, IssueTimelineEvent, ListIssuesQuery,
    UpdateIssueRequest,
};
use serde::Serialize;

use crate::cli::{IssuePriorityArg, IssuesCommand};
use crate::config::{resolve_project_for_read, resolve_project_for_write};
use crate::exit::{CliError, ExitCode};
use crate::output::{OutputConfig, enum_label};
use crate::term::sanitize::sanitize_single_line;

const MAX_ISSUE_PAGES: usize = 25;

pub struct IssueLsParams {
    pub project: Option<String>,
    pub open: bool,
    pub closed: bool,
    pub all: bool,
    pub state: Option<String>,
    pub priority: Option<IssuePriorityArg>,
    pub search: Option<String>,
    pub limit: Option<usize>,
}

pub struct IssueCreateParams {
    pub project: Option<String>,
    pub title: String,
    pub desc: Option<String>,
    pub state: Option<String>,
    pub priority: Option<IssuePriorityArg>,
    pub parent: Option<String>,
}

pub struct IssueUpdateParams {
    pub code: String,
    pub state: Option<String>,
    pub priority: Option<IssuePriorityArg>,
    pub title: Option<String>,
    pub add_labels: Vec<String>,
    pub rm_labels: Vec<String>,
}

pub async fn run(command: IssuesCommand, out: OutputConfig) -> Result<ExitCode, CliError> {
    let (client, cfg) = super::load_authenticated_client()?;
    match command {
        IssuesCommand::Ls {
            project,
            open,
            closed,
            all,
            state,
            priority,
            search,
            limit,
        } => {
            run_ls(
                &client,
                IssueLsParams {
                    project,
                    open,
                    closed,
                    all,
                    state,
                    priority,
                    search,
                    limit,
                },
                out,
            )
            .await?;
        }
        IssuesCommand::Show {
            code,
            comments,
            timeline,
        } => {
            run_show(&client, &code, comments, timeline, out).await?;
        }
        IssuesCommand::Create {
            project,
            title,
            desc,
            state,
            priority,
            parent,
        } => {
            run_create(
                &client,
                &cfg,
                IssueCreateParams {
                    project,
                    title,
                    desc,
                    state,
                    priority,
                    parent,
                },
                out,
            )
            .await?;
        }
        IssuesCommand::Update {
            code,
            state,
            priority,
            title,
            add_label,
            rm_label,
        } => {
            run_update(
                &client,
                IssueUpdateParams {
                    code,
                    state,
                    priority,
                    title,
                    add_labels: add_label,
                    rm_labels: rm_label,
                },
                out,
            )
            .await?;
        }
        IssuesCommand::Comment {
            code,
            body,
            reply_to,
            files,
        } => {
            run_comment(&client, &code, body, reply_to, &files, out).await?;
        }
        IssuesCommand::Link { code, target } => {
            let detail = client.link_issue(&code, &target).await?;
            print_issue_detail(&detail, None, None, out)?;
        }
        IssuesCommand::Unlink { code, target } => {
            let detail = client.unlink_issue(&code, &target).await?;
            print_issue_detail(&detail, None, None, out)?;
        }
    }
    Ok(ExitCode::Ok)
}

async fn run_ls(
    client: &CapyClient,
    params: IssueLsParams,
    out: OutputConfig,
) -> Result<(), CliError> {
    let filter_project = resolve_project_for_read(client, params.project.as_deref()).await?;
    let status = if params.open {
        Some(IssueStatusFilter::Open)
    } else if params.closed {
        Some(IssueStatusFilter::Closed)
    } else if params.all {
        Some(IssueStatusFilter::All)
    } else {
        None
    };

    let state_ids = match params.state.as_deref() {
        Some(sel) => {
            let org_states = client.list_issue_states().await?;
            vec![resolve_state_id(&org_states, sel)?]
        }
        None => Vec::new(),
    };

    let priorities = params
        .priority
        .map(|p| vec![p.to_api()])
        .unwrap_or_default();

    let (issues, truncated) = collect_issues(
        client,
        ListIssuesQuery {
            project_id: filter_project.map(|p| p.id),
            status,
            state_ids,
            priorities,
            search: params.search,
            limit: params
                .limit
                .map(|l| u32::try_from(l.min(200)).unwrap_or(200)),
            cursor: None,
        },
        params.limit,
    )
    .await?;

    if truncated {
        eprintln!(
            "note: results may be partial (stopped after {MAX_ISSUE_PAGES} pages); pass --project or --limit to narrow"
        );
    }

    if out.is_json() {
        out.print_json(&issues)?;
    } else if out.is_quiet() {
        out.print_ids(issues.iter().map(|i| i.code.as_str()))?;
    } else {
        let rows: Vec<Vec<String>> = issues
            .iter()
            .map(|i| {
                vec![
                    i.code.clone(),
                    i.state.name.clone(),
                    enum_label(&i.priority),
                    i.title.clone(),
                    format_actors(&i.assignees),
                    i.updated_at.clone(),
                ]
            })
            .collect();
        out.print_table(
            &["CODE", "STATE", "PRIORITY", "TITLE", "ASSIGNEES", "UPDATED"],
            &rows,
        )?;
    }
    Ok(())
}

async fn collect_issues(
    client: &CapyClient,
    mut query: ListIssuesQuery,
    limit: Option<usize>,
) -> Result<(Vec<Issue>, bool), CliError> {
    let mut issues = Vec::new();
    let mut cursor: Option<String> = None;
    let mut truncated = false;

    for _ in 0..MAX_ISSUE_PAGES {
        query.cursor = cursor.clone();
        let page = client.list_issues(&query).await?;
        issues.extend(page.items);
        if let Some(max) = limit
            && issues.len() >= max
        {
            issues.truncate(max);
            break;
        }
        match page.cursor {
            Some(next) if cursor.as_deref() != Some(next.as_str()) => {
                cursor = Some(next);
            }
            _ => break,
        }
        if issues.len() >= MAX_ISSUE_PAGES * 200 {
            truncated = true;
            break;
        }
    }

    if cursor.is_some() && limit.is_none_or(|max| issues.len() < max) {
        truncated = true;
    }

    Ok((issues, truncated))
}

async fn run_show(
    client: &CapyClient,
    code: &str,
    include_comments: bool,
    include_timeline: bool,
    out: OutputConfig,
) -> Result<(), CliError> {
    let detail = client.get_issue(code).await?;
    let comments = if include_comments {
        Some(client.list_issue_comments(code).await?)
    } else {
        None
    };
    let timeline = if include_timeline {
        Some(client.list_issue_timeline(code).await?)
    } else {
        None
    };

    print_issue_detail(&detail, comments.as_deref(), timeline.as_deref(), out)
}

async fn run_create(
    client: &CapyClient,
    cfg: &crate::config::Config,
    params: IssueCreateParams,
    out: OutputConfig,
) -> Result<(), CliError> {
    let title = params.title.trim().to_owned();
    if title.is_empty() {
        return Err(CliError::Usage("issue title cannot be empty".to_owned()));
    }
    let proj = resolve_project_for_write(client, params.project.as_deref(), cfg).await?;
    let mut req = CreateIssueRequest::new(proj.id, title);
    req.description = params.desc;
    req.priority = params.priority.map(IssuePriorityArg::to_api);
    req.parent = params.parent;
    if let Some(state_sel) = params.state.as_deref() {
        let states = client.list_issue_states().await?;
        req.state_id = Some(resolve_state_id(&states, state_sel)?);
    }

    let detail = client.create_issue(&req).await?;
    print_issue_detail(&detail, None, None, out)
}

async fn run_update(
    client: &CapyClient,
    params: IssueUpdateParams,
    out: OutputConfig,
) -> Result<(), CliError> {
    let mut req = UpdateIssueRequest::default();
    if let Some(title) = params.title {
        let trimmed = title.trim().to_owned();
        if trimmed.is_empty() {
            return Err(CliError::Usage("issue title cannot be empty".to_owned()));
        }
        req.title = Some(trimmed);
    }
    req.priority = params.priority.map(IssuePriorityArg::to_api);

    if let Some(state_sel) = params.state.as_deref() {
        let states = client.list_issue_states().await?;
        req.state_id = Some(resolve_state_id(&states, state_sel)?);
    }

    if !params.add_labels.is_empty() || !params.rm_labels.is_empty() {
        let (current, org_labels) =
            tokio::try_join!(client.get_issue(&params.code), client.list_issue_labels())?;
        let mut next_ids: Vec<String> = current.labels.into_iter().map(|l| l.id).collect();
        for add in &params.add_labels {
            let id = resolve_label_id(&org_labels, add)?;
            if !next_ids.contains(&id) {
                next_ids.push(id);
            }
        }
        for rm in &params.rm_labels {
            let id = resolve_label_id(&org_labels, rm)?;
            next_ids.retain(|existing| existing != &id);
        }
        req.label_ids = Some(next_ids);
    }

    let detail = client.update_issue(&params.code, &req).await?;
    print_issue_detail(&detail, None, None, out)
}

async fn run_comment(
    client: &CapyClient,
    code: &str,
    body: String,
    reply_to: Option<String>,
    files: &[std::path::PathBuf],
    out: OutputConfig,
) -> Result<(), CliError> {
    if body.trim().is_empty() {
        return Err(CliError::Usage("comment body cannot be empty".to_owned()));
    }
    let uploaded = super::messages::upload_attachments(client, files).await?;
    let req = CommentIssueRequest {
        body,
        reply_to,
        files: (!uploaded.is_empty()).then_some(uploaded),
    };
    let comment = client.comment_on_issue(code, &req).await?;

    if out.is_json() {
        out.print_json(&comment)?;
    } else if out.is_quiet() {
        out.print_ids([comment.id.as_str()])?;
    } else {
        let mut pairs = vec![
            ("id", comment.id),
            ("author", format_actor(&comment.author)),
            ("created_at", comment.created_at),
        ];
        if let Some(reply) = comment.reply_to_comment_id {
            pairs.push(("reply_to", reply));
        }
        pairs.push(("body", comment.body));
        out.print_kv(&pairs)?;
    }
    Ok(())
}

/// Resolves a state name (case-insensitive) or ID against organization workflow states.
pub fn resolve_state_id(states: &[IssueState], selector: &str) -> Result<String, CliError> {
    let sel = selector.trim();
    if sel.is_empty() {
        return Err(CliError::Usage("issue state cannot be empty".to_owned()));
    }
    if let Some(exact) = states.iter().find(|s| s.id == sel) {
        return Ok(exact.id.clone());
    }
    let exact_name: Vec<&IssueState> = states.iter().filter(|s| s.name == sel).collect();
    if let [only] = exact_name.as_slice() {
        return Ok(only.id.clone());
    }
    if exact_name.len() > 1 {
        return Err(CliError::Usage(format!(
            "ambiguous issue state '{sel}'; pass an explicit state ID"
        )));
    }
    let ci_name: Vec<&IssueState> = states
        .iter()
        .filter(|s| s.name.eq_ignore_ascii_case(sel))
        .collect();
    match ci_name.as_slice() {
        [only] => Ok(only.id.clone()),
        [] => {
            let available: Vec<&str> = states.iter().map(|s| s.name.as_str()).collect();
            let suffix = if available.is_empty() {
                String::new()
            } else {
                format!("; available: {}", available.join(", "))
            };
            Err(CliError::Usage(format!(
                "unknown issue state '{sel}'{suffix}"
            )))
        }
        _ => Err(CliError::Usage(format!(
            "ambiguous issue state '{sel}'; pass an explicit state ID"
        ))),
    }
}

/// Resolves a label name (case-insensitive) or ID against organization issue labels.
pub fn resolve_label_id(labels: &[IssueLabel], selector: &str) -> Result<String, CliError> {
    let sel = selector.trim();
    if sel.is_empty() {
        return Err(CliError::Usage("issue label cannot be empty".to_owned()));
    }
    if let Some(exact) = labels.iter().find(|l| l.id == sel) {
        return Ok(exact.id.clone());
    }
    let exact_name: Vec<&IssueLabel> = labels.iter().filter(|l| l.name == sel).collect();
    if let [only] = exact_name.as_slice() {
        return Ok(only.id.clone());
    }
    if exact_name.len() > 1 {
        return Err(CliError::Usage(format!(
            "ambiguous issue label '{sel}'; pass an explicit label ID"
        )));
    }
    let ci_name: Vec<&IssueLabel> = labels
        .iter()
        .filter(|l| l.name.eq_ignore_ascii_case(sel))
        .collect();
    match ci_name.as_slice() {
        [only] => Ok(only.id.clone()),
        [] => {
            let available: Vec<&str> = labels.iter().map(|l| l.name.as_str()).collect();
            let suffix = if available.is_empty() {
                String::new()
            } else {
                format!("; available: {}", available.join(", "))
            };
            Err(CliError::Usage(format!(
                "unknown issue label '{sel}'{suffix}"
            )))
        }
        _ => Err(CliError::Usage(format!(
            "ambiguous issue label '{sel}'; pass an explicit label ID"
        ))),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct IssueShowJson<'a> {
    #[serde(flatten)]
    issue: &'a IssueDetail,
    #[serde(skip_serializing_if = "Option::is_none")]
    comments: Option<&'a [IssueComment]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timeline: Option<&'a [IssueTimelineEvent]>,
}

fn print_issue_detail(
    detail: &IssueDetail,
    comments: Option<&[IssueComment]>,
    timeline: Option<&[IssueTimelineEvent]>,
    out: OutputConfig,
) -> Result<(), CliError> {
    if out.is_json() {
        if comments.is_none() && timeline.is_none() {
            return out.print_json(detail);
        }
        return out.print_json(&IssueShowJson {
            issue: detail,
            comments,
            timeline,
        });
    }

    if out.is_quiet() {
        return out.print_ids([detail.code.as_str()]);
    }

    let labels = if detail.labels.is_empty() {
        "(none)".to_owned()
    } else {
        detail
            .labels
            .iter()
            .map(|l| l.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let prs = if detail.pull_requests.is_empty() {
        "(none)".to_owned()
    } else {
        detail
            .pull_requests
            .iter()
            .map(|p| {
                format!(
                    "{}#{} ({})",
                    p.repo_full_name,
                    p.number,
                    enum_label(&p.state)
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let threads = if detail.threads.is_empty() {
        "(none)".to_owned()
    } else {
        detail
            .threads
            .iter()
            .map(|t| t.code.as_deref().unwrap_or(&t.id))
            .collect::<Vec<_>>()
            .join(", ")
    };

    let mut pairs = vec![
        ("code", detail.code.clone()),
        ("id", detail.id.clone()),
        ("title", detail.title.clone()),
        (
            "state",
            format!("{} ({})", detail.state.name, enum_label(&detail.state.kind)),
        ),
        ("priority", enum_label(&detail.priority)),
        ("project_id", detail.project_id.clone()),
        ("assignees", format_actors(&detail.assignees)),
        ("labels", labels),
        ("pull_requests", prs),
        ("threads", threads),
        (
            "sub_issues",
            format!(
                "{}/{} closed",
                detail.closed_sub_issue_count, detail.sub_issue_count
            ),
        ),
        ("updated_at", detail.updated_at.clone()),
    ];
    if let Some(parent) = &detail.parent {
        pairs.push(("parent", format!("{} ({})", parent.code, parent.title)));
    }
    if !detail.description.trim().is_empty() {
        pairs.push(("description", detail.description.clone()));
    }
    out.print_kv(&pairs)?;

    if let Some(items) = comments {
        print_issue_comments(items, out)?;
    }
    if let Some(events) = timeline {
        print_issue_timeline(events, out)?;
    }

    Ok(())
}

fn print_issue_comments(items: &[IssueComment], out: OutputConfig) -> Result<(), CliError> {
    if out.is_tty() {
        println!();
        println!("{}", out.bold(&format!("Comments ({})", items.len())));
    }
    let rows: Vec<Vec<String>> = items
        .iter()
        .map(|c| {
            vec![
                c.id.clone(),
                format_actor(&c.author),
                c.created_at.clone(),
                c.body.clone(),
            ]
        })
        .collect();
    out.print_table(&["ID", "AUTHOR", "CREATED_AT", "BODY"], &rows)
}

fn print_issue_timeline(events: &[IssueTimelineEvent], out: OutputConfig) -> Result<(), CliError> {
    if out.is_tty() {
        println!();
        println!("{}", out.bold(&format!("Timeline ({})", events.len())));
    }
    let rows: Vec<Vec<String>> = events
        .iter()
        .map(|e| {
            vec![
                e.created_at.clone(),
                enum_label(&e.kind),
                e.actor
                    .as_ref()
                    .map_or_else(|| "-".to_owned(), format_actor),
                format_timeline_detail(e),
            ]
        })
        .collect();
    out.print_table(&["AT", "EVENT", "ACTOR", "DETAIL"], &rows)
}

fn format_actor(actor: &IssueActor) -> String {
    match &actor.code {
        Some(code) if !code.is_empty() => sanitize_single_line(code),
        _ => format!(
            "{}:{}",
            enum_label(&actor.kind),
            sanitize_single_line(&actor.id)
        ),
    }
}

fn format_actors(actors: &[IssueActor]) -> String {
    if actors.is_empty() {
        return "-".to_owned();
    }
    actors
        .iter()
        .map(format_actor)
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_timeline_detail(ev: &IssueTimelineEvent) -> String {
    if let (Some(from), Some(to)) = (&ev.from, &ev.to) {
        return format!("{from} -> {to}");
    }
    if let Some(pr) = &ev.pull_request {
        return pr.clone();
    }
    if let Some(th) = &ev.thread {
        return th.code.clone().unwrap_or_else(|| th.id.clone());
    }
    if let Some(issue) = &ev.issue {
        return issue.clone();
    }
    if let Some(to) = &ev.to {
        return to.clone();
    }
    "-".to_owned()
}
