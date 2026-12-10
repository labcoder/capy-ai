//! Captain and crew management commands.

use std::io::{self, Write as _};

use capy_api::models::{AddCrewRequest, Captain, CaptainDigestPath, CreateCaptainRequest, Thread};
use capy_api::{ApiError, CapyClient, PageParams, collect_all};

use crate::cli::{CaptainsCommand, CrewCommand};
use crate::config::{resolve_project_for_read, resolve_project_for_write};
use crate::exit::{CliError, ExitCode};
use crate::output::{OutputConfig, enum_label, format_credits};

pub async fn run(command: CaptainsCommand, out: OutputConfig) -> Result<ExitCode, CliError> {
    let (client, cfg) = super::load_authenticated_client()?;
    match command {
        CaptainsCommand::Ls { project } => list_captains(&client, project.as_deref(), out).await?,
        CaptainsCommand::Show { captain } => show_captain(&client, &captain, out).await?,
        CaptainsCommand::Create {
            name,
            project,
            brief,
            author,
        } => create_captain(&client, &cfg, name, project.as_deref(), brief, author, out).await?,
        CaptainsCommand::Digest { captain, raw } => {
            digest_captain(&client, &captain, raw, out).await?;
        }
        CaptainsCommand::Crew { command } => run_crew(&client, command, out).await?,
    }

    Ok(ExitCode::Ok)
}

async fn list_captains(
    client: &CapyClient,
    project: Option<&str>,
    out: OutputConfig,
) -> Result<(), CliError> {
    let filter_project = resolve_project_for_read(client, project).await?;
    let mut captains = collect_all(|cursor| async move {
        client
            .list_captains(&PageParams {
                cursor,
                limit: Some(200),
            })
            .await
    })
    .await?;

    if let Some(proj) = filter_project {
        captains.retain(|c| c.project_id.as_deref() == Some(proj.id.as_str()));
    }

    if out.is_json() {
        out.print_json(&captains)?;
    } else if out.is_quiet() {
        out.print_ids(captains.iter().map(|c| c.id.as_str()))?;
    } else {
        let rows: Vec<Vec<String>> = captains
            .iter()
            .map(|c| {
                vec![
                    c.id.clone(),
                    c.name.clone(),
                    enum_label(&c.status),
                    c.crew_count
                        .map_or_else(|| "-".to_owned(), |n| n.to_string()),
                    c.project_id.clone().unwrap_or_default(),
                    format_credits(c.usage.total_credits),
                ]
            })
            .collect();
        out.print_table(
            &["ID", "NAME", "STATUS", "CREW", "PROJECT", "CREDITS"],
            &rows,
        )?;
    }
    Ok(())
}

async fn show_captain(
    client: &CapyClient,
    captain: &str,
    out: OutputConfig,
) -> Result<(), CliError> {
    let cap = resolve_captain(client, captain).await?;
    if out.is_json() {
        return out.print_json(&cap);
    }
    if out.is_quiet() {
        return out.print_ids([cap.id.as_str()]);
    }
    let mut pairs = vec![
        ("id", cap.id),
        ("name", cap.name),
        ("status", enum_label(&cap.status)),
        ("archived", cap.archived.to_string()),
        (
            "project_id",
            cap.project_id.unwrap_or_else(|| "(none)".to_owned()),
        ),
        (
            "crew_count",
            cap.crew_count
                .map_or_else(|| "-".to_owned(), |n| n.to_string()),
        ),
        ("crew_needs_you", cap.crew_needs_you.to_string()),
        ("credits", format_credits(cap.usage.total_credits)),
    ];
    if let Some(desc) = cap.description {
        pairs.push(("description", desc));
    }
    pairs.push(("created_at", cap.created_at));
    pairs.push(("updated_at", cap.updated_at));
    out.print_kv(&pairs)
}

async fn create_captain(
    client: &CapyClient,
    cfg: &crate::config::Config,
    name: String,
    project: Option<&str>,
    brief: String,
    author: Option<String>,
    out: OutputConfig,
) -> Result<(), CliError> {
    let proj = resolve_project_for_write(client, project, cfg).await?;
    let mut req = CreateCaptainRequest::new(name);
    req.project_id = Some(proj.id);
    req.brief = Some(brief);
    req.author_id = author;

    let cap = client.create_captain(&req).await?;
    if out.is_json() {
        out.print_json(&cap)
    } else if out.is_quiet() {
        out.print_ids([cap.id.as_str()])
    } else {
        out.print_kv(&[
            ("id", cap.id),
            ("name", cap.name),
            ("status", enum_label(&cap.status)),
            ("project_id", cap.project_id.unwrap_or_default()),
        ])
    }
}

async fn digest_captain(
    client: &CapyClient,
    captain: &str,
    raw: bool,
    out: OutputConfig,
) -> Result<(), CliError> {
    let cap = resolve_captain(client, captain).await?;
    let digest = client.get_captain_digest(&cap.id).await?;

    if raw {
        if let Some(md) = digest.markdown.as_deref() {
            let stdout = io::stdout();
            let mut handle = stdout.lock();
            handle.write_all(md.as_bytes())?;
            handle.flush()?;
        }
        return Ok(());
    }
    if out.is_json() {
        return out.print_json(&digest);
    }
    if out.is_quiet() {
        let path_label = digest.path.as_ref().map_or("", CaptainDigestPath::as_str);
        return out.print_ids([path_label]);
    }
    if !out.is_tty() {
        let path_label = digest
            .path
            .as_ref()
            .map_or("", CaptainDigestPath::as_str)
            .to_owned();
        let updated = digest.updated_at.unwrap_or_default();
        let md = digest.markdown.unwrap_or_default();
        return out.print_table(
            &["PATH", "UPDATED_AT", "MARKDOWN"],
            &[vec![path_label, updated, md]],
        );
    }

    let path_label = digest
        .path
        .as_ref()
        .map_or("(none)", CaptainDigestPath::as_str)
        .to_owned();
    let updated = digest.updated_at.unwrap_or_else(|| "(none)".to_owned());
    out.print_kv(&[("path", path_label), ("updated_at", updated)])?;
    println!();
    match digest.markdown {
        Some(md) if !md.is_empty() => {
            let safe_md = sanitize_multiline(&md);
            let stdout = io::stdout();
            let mut handle = stdout.lock();
            handle.write_all(safe_md.as_bytes())?;
            if !safe_md.ends_with('\n') {
                handle.write_all(b"\n")?;
            }
            handle.flush()?;
        }
        _ => println!("{}", out.dim("(empty digest)")),
    }
    Ok(())
}

async fn run_crew(
    client: &CapyClient,
    command: CrewCommand,
    out: OutputConfig,
) -> Result<(), CliError> {
    match command {
        CrewCommand::Ls { captain, status } => {
            let cap = resolve_captain(client, &captain).await?;
            let mut threads = client.list_captain_crew(&cap.id).await?;
            if let Some(st) = status {
                let target = st.to_api();
                threads.retain(|t| t.status == target);
            }
            print_crew_threads(&threads, out)?;
        }
        CrewCommand::Add {
            captain,
            thread_id,
            confirm_access,
        } => {
            let cap = resolve_captain(client, &captain).await?;
            let mut req = AddCrewRequest::new(thread_id);
            if confirm_access {
                req.confirm_access = Some(true);
            }
            let thread = match client.add_crew(&cap.id, &req).await {
                Ok(t) => t,
                Err(ApiError::Conflict {
                    tag,
                    message,
                    confirmable: true,
                }) => {
                    return Err(CliError::Runtime(format!(
                        "conflict ({tag}): {message} — re-run with --confirm-access to proceed"
                    )));
                }
                Err(err) => return Err(CliError::Api(err)),
            };
            if out.is_json() {
                out.print_json(&thread)?;
            } else if out.is_quiet() {
                out.print_ids([thread.id.as_str()])?;
            } else {
                out.println_clean(&format!("Added {} to {} crew", thread.id, cap.name))?;
            }
        }
        CrewCommand::Rm { captain, thread_id } => {
            let cap = resolve_captain(client, &captain).await?;
            let thread = client.remove_crew(&cap.id, &thread_id).await?;
            if out.is_json() {
                out.print_json(&thread)?;
            } else if out.is_quiet() {
                out.print_ids([thread.id.as_str()])?;
            } else {
                out.println_clean(&format!("Removed {} from {} crew", thread.id, cap.name))?;
            }
        }
    }
    Ok(())
}

/// Resolves a Captain by canonical jam_... ID or unambiguous name from paged GET /captains.
pub(crate) async fn resolve_captain(
    client: &CapyClient,
    selector: &str,
) -> Result<Captain, CliError> {
    let selector = selector.trim();
    if selector.is_empty() {
        return Err(CliError::Usage(
            "captain selector cannot be empty".to_owned(),
        ));
    }
    if selector.starts_with("jam_") {
        return client.get_captain(selector).await.map_err(CliError::from);
    }

    let captains = collect_all(|cursor| async move {
        client
            .list_captains(&PageParams {
                cursor,
                limit: Some(200),
            })
            .await
    })
    .await?;

    if let Some(exact_id) = captains.iter().find(|c| c.id == selector) {
        return Ok(exact_id.clone());
    }

    let exact_name: Vec<&Captain> = captains.iter().filter(|c| c.name == selector).collect();
    match exact_name.as_slice() {
        [only] => return Ok((*only).clone()),
        [] => {}
        many => {
            let ids: Vec<&str> = many.iter().map(|c| c.id.as_str()).collect();
            return Err(CliError::Usage(format!(
                "ambiguous captain name '{selector}' matches multiple captains ({}); pass an explicit ID",
                ids.join(", ")
            )));
        }
    }

    let ci_name: Vec<&Captain> = captains
        .iter()
        .filter(|c| c.name.eq_ignore_ascii_case(selector))
        .collect();
    match ci_name.as_slice() {
        [only] => Ok((*only).clone()),
        [] => Err(CliError::NotFound(format!(
            "captain '{selector}' not found"
        ))),
        many => {
            let ids: Vec<&str> = many.iter().map(|c| c.id.as_str()).collect();
            Err(CliError::Usage(format!(
                "ambiguous captain name '{selector}' matches multiple captains ({}); pass an explicit ID",
                ids.join(", ")
            )))
        }
    }
}

fn print_crew_threads(threads: &[Thread], out: OutputConfig) -> Result<(), CliError> {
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
                format_credits(t.usage.total_credits),
                t.title.clone().unwrap_or_default(),
            ]
        })
        .collect();
    out.print_table(&["ID", "STATUS", "NEEDS_YOU", "CREDITS", "TITLE"], &rows)
}

fn sanitize_multiline(input: &str) -> String {
    input
        .chars()
        .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
        .collect()
}
