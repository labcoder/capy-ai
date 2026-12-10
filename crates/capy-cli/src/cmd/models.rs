//! Model catalog listing command (`capy models ls`).

use crate::cli::ModelsCommand;
use crate::exit::{CliError, ExitCode};
use crate::output::{OutputConfig, enum_label};

pub async fn run(command: ModelsCommand, out: OutputConfig) -> Result<ExitCode, CliError> {
    let (client, _) = super::load_authenticated_client()?;
    match command {
        ModelsCommand::Ls { search } => {
            let mut resp = client.list_models().await?;
            if let Some(needle) = search
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_ascii_lowercase)
            {
                resp.items.retain(|m| {
                    m.id.to_ascii_lowercase().contains(&needle)
                        || m.name.to_ascii_lowercase().contains(&needle)
                        || m.billing.to_ascii_lowercase().contains(&needle)
                });
            }

            if out.is_json() {
                out.print_json(&resp)?;
            } else if out.is_quiet() {
                out.print_ids(resp.items.iter().map(|m| m.id.as_str()))?;
            } else {
                let default_id = resp.default_model_id().map(str::to_owned);
                let rows: Vec<Vec<String>> = resp
                    .items
                    .iter()
                    .map(|m| {
                        let is_default = default_id.as_deref() == Some(m.id.as_str());
                        let base_name = if m.name.is_empty() {
                            "-".to_owned()
                        } else {
                            m.name.clone()
                        };
                        let name = if is_default && out.is_tty() {
                            format!("{base_name} (default)")
                        } else {
                            base_name
                        };
                        let billing = if m.billing.is_empty() {
                            "-".to_owned()
                        } else {
                            m.billing.clone()
                        };
                        let route = enum_label(&m.route);
                        let reasoning = if m.reasoning_modes.is_empty() {
                            "-".to_owned()
                        } else {
                            m.reasoning_modes
                                .iter()
                                .map(enum_label)
                                .collect::<Vec<_>>()
                                .join(", ")
                        };
                        vec![m.id.clone(), name, billing, route, reasoning]
                    })
                    .collect();
                out.print_table(&["ID", "NAME", "BILLING", "ROUTE", "REASONING"], &rows)?;
            }
        }
    }
    Ok(ExitCode::Ok)
}
