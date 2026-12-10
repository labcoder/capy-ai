//! Project commands: ls, show.

use crate::cli::ProjectsCommand;
use crate::config::resolve_project_explicit;
use crate::exit::{CliError, ExitCode};
use crate::output::{OutputConfig, enum_label};

pub async fn run(command: ProjectsCommand, out: OutputConfig) -> Result<ExitCode, CliError> {
    let (client, _) = super::load_authenticated_client()?;
    match command {
        ProjectsCommand::Ls => {
            let projects = client.list_projects().await?;
            if out.is_json() {
                out.print_json(&projects)?;
            } else if out.is_quiet() {
                out.print_ids(projects.iter().map(|p| p.id.as_str()))?;
            } else {
                let rows: Vec<Vec<String>> = projects
                    .iter()
                    .map(|p| {
                        vec![
                            p.code.clone(),
                            p.id.clone(),
                            p.name.clone(),
                            enum_label(&p.visibility),
                            p.repos.len().to_string(),
                        ]
                    })
                    .collect();
                out.print_table(&["CODE", "ID", "NAME", "VISIBILITY", "REPOS"], &rows)?;
            }
        }
        ProjectsCommand::Show { project } => {
            let proj = resolve_project_explicit(&client, &project).await?;
            if out.is_json() {
                out.print_json(&proj)?;
            } else if out.is_quiet() {
                out.print_ids([proj.id.as_str()])?;
            } else {
                let repos = if proj.repos.is_empty() {
                    "(none)".to_owned()
                } else {
                    proj.repos
                        .iter()
                        .map(|r| {
                            format!(
                                "{} ({}, {})",
                                r.repo_full_name,
                                r.base_branch,
                                enum_label(&r.mode)
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                let mut pairs = vec![
                    ("id", proj.id),
                    ("code", proj.code),
                    ("name", proj.name),
                    ("visibility", enum_label(&proj.visibility)),
                ];
                if let Some(desc) = proj.description {
                    pairs.push(("description", desc));
                }
                pairs.push(("repos", repos));
                pairs.push(("created_at", proj.created_at));
                pairs.push(("updated_at", proj.updated_at));
                out.print_kv(&pairs)?;
            }
        }
    }
    Ok(ExitCode::Ok)
}
