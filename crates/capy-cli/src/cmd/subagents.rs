//! Subagent inspection and live streaming commands.

use capy_api::ForwardPageParams;
use capy_api::stream::{StreamOptions, TranscriptReducer};

use crate::cli::SubagentsCommand;
use crate::exit::{CliError, ExitCode};
use crate::output::{OutputConfig, enum_label, format_credits};

pub async fn run(command: SubagentsCommand, out: OutputConfig) -> Result<ExitCode, CliError> {
    let (client, _) = super::load_authenticated_client()?;
    match command {
        SubagentsCommand::Ls { thread_id } => {
            let mut subagents = Vec::new();
            let mut after: Option<String> = None;
            loop {
                let page = client
                    .list_subagents(
                        &thread_id,
                        &ForwardPageParams {
                            after: after.clone(),
                            limit: Some(200),
                        },
                    )
                    .await?;
                subagents.extend(page.items);
                match page.cursor {
                    Some(next) if after.as_deref() != Some(next.as_str()) => after = Some(next),
                    _ => break,
                }
            }

            if out.is_json() {
                out.print_json(&subagents)?;
            } else if out.is_quiet() {
                out.print_ids(subagents.iter().map(|s| s.id.as_str()))?;
            } else {
                let rows: Vec<Vec<String>> = subagents
                    .iter()
                    .map(|s| {
                        vec![
                            s.id.clone(),
                            s.subagent_path.clone(),
                            enum_label(&s.status),
                            s.archived.to_string(),
                            format_credits(s.usage.total_credits),
                            s.title.clone().unwrap_or_default(),
                        ]
                    })
                    .collect();
                out.print_table(
                    &["ID", "PATH", "STATUS", "ARCHIVED", "CREDITS", "TITLE"],
                    &rows,
                )?;
            }
        }
        SubagentsCommand::Show { subagent_id } => {
            let subagent = client.get_subagent(&subagent_id).await?;
            if out.is_json() {
                out.print_json(&subagent)?;
            } else if out.is_quiet() {
                out.print_ids([subagent.id.as_str()])?;
            } else {
                out.print_kv(&[
                    ("id", subagent.id),
                    ("thread_id", subagent.thread_id),
                    ("parent_id", subagent.parent_id),
                    ("path", subagent.subagent_path),
                    ("status", enum_label(&subagent.status)),
                    ("archived", subagent.archived.to_string()),
                    (
                        "title",
                        subagent.title.unwrap_or_else(|| "(untitled)".to_owned()),
                    ),
                    (
                        "credits",
                        format!("{} credits", format_credits(subagent.usage.total_credits)),
                    ),
                    ("created_at", subagent.created_at),
                    ("updated_at", subagent.updated_at),
                ])?;
            }
        }
        SubagentsCommand::Tail { subagent_id } => {
            let stream = client
                .stream_subagent(&subagent_id, StreamOptions::default())
                .await?;
            super::messages::drive_stream(stream, TranscriptReducer::new(), false, out).await?;
        }
    }

    Ok(ExitCode::Ok)
}
