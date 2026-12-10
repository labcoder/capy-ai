//! Thread attachment listing and presigned download commands.

use std::path::{Path, PathBuf};

use capy_api::{CapyClient, TranscriptPageParams};
use serde::Serialize;

use crate::cli::AttachmentsCommand;
use crate::exit::{CliError, ExitCode};
use crate::output::{OutputConfig, enum_label, format_bytes};

pub async fn run(command: AttachmentsCommand, out: OutputConfig) -> Result<ExitCode, CliError> {
    let (client, _) = super::load_authenticated_client()?;
    match command {
        AttachmentsCommand::Ls { thread_id } => {
            let items = list_all_attachments(&client, &thread_id).await?;
            if out.is_json() {
                out.print_json(&items)?;
            } else if out.is_quiet() {
                out.print_ids(items.iter().map(|a| a.id.as_str()))?;
            } else {
                let rows: Vec<Vec<String>> = items
                    .iter()
                    .map(|a| {
                        vec![
                            a.id.clone(),
                            a.name.clone(),
                            a.media_type.clone(),
                            format_bytes(a.size_bytes),
                            enum_label(&a.source),
                            a.created_at.clone(),
                        ]
                    })
                    .collect();
                out.print_table(
                    &["ID", "NAME", "MEDIA_TYPE", "SIZE", "SOURCE", "CREATED_AT"],
                    &rows,
                )?;
            }
        }
        AttachmentsCommand::Get {
            thread_id,
            file_id,
            output,
        } => {
            let dest_path = match output {
                Some(path) => path,
                None => derive_safe_filename(&client, &thread_id, &file_id).await?,
            };
            let download = client.get_attachment_download(&thread_id, &file_id).await?;
            let bytes = client.download_presigned_bytes(&download.url).await?;
            if let Some(parent) = dest_path.parent().filter(|p| !p.as_os_str().is_empty()) {
                tokio::fs::create_dir_all(parent).await?;
            }
            tokio::fs::write(&dest_path, &bytes).await?;

            if out.is_json() {
                #[derive(Serialize)]
                #[serde(rename_all = "camelCase")]
                struct DownloadResult {
                    file_id: String,
                    path: String,
                    bytes: usize,
                }
                out.print_json(&DownloadResult {
                    file_id,
                    path: dest_path.display().to_string(),
                    bytes: bytes.len(),
                })?;
            } else if out.is_quiet() {
                out.print_ids([dest_path.display().to_string()])?;
            } else {
                out.print_kv(&[
                    ("file_id", file_id),
                    ("path", dest_path.display().to_string()),
                    ("bytes", bytes.len().to_string()),
                ])?;
            }
        }
    }
    Ok(ExitCode::Ok)
}

async fn list_all_attachments(
    client: &CapyClient,
    thread_id: &str,
) -> Result<Vec<capy_api::models::ThreadAttachment>, CliError> {
    let mut items = Vec::new();
    let mut after: Option<String> = None;
    loop {
        let page = client
            .list_attachments(
                thread_id,
                &TranscriptPageParams {
                    after: after.clone(),
                    before: None,
                    limit: Some(200),
                },
            )
            .await?;
        items.extend(page.items);
        match page.cursor {
            Some(next) if after.as_deref() != Some(next.as_str()) => after = Some(next),
            _ => break,
        }
    }
    Ok(items)
}

async fn derive_safe_filename(
    client: &CapyClient,
    thread_id: &str,
    file_id: &str,
) -> Result<PathBuf, CliError> {
    let items = list_all_attachments(client, thread_id).await?;
    let safe_name = items
        .into_iter()
        .find(|a| a.id == file_id)
        .and_then(|a| {
            Path::new(&a.name)
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| !n.is_empty() && *n != "." && *n != "..")
                .map(ToOwned::to_owned)
        })
        .unwrap_or_else(|| {
            Path::new(file_id)
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| !n.is_empty() && *n != "." && *n != "..")
                .unwrap_or("attachment")
                .to_owned()
        });
    Ok(PathBuf::from(safe_name))
}
