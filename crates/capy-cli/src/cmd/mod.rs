//! Command dispatch and shared authenticated client construction.

pub mod attachments;
pub mod auth;
pub mod captains;
pub mod config;
pub mod doctor;
pub mod issues;
pub mod messages;
pub mod models;
pub mod projects;
pub mod reviews;
pub mod rex;
pub mod subagents;
pub mod threads;
pub mod tui;
pub mod usage;

use std::io::{self, IsTerminal as _};
use std::time::Duration;

use capy_api::{ApiKey, CapyClient};
use clap::CommandFactory as _;

#[derive(Debug, Clone, Default)]
struct ClientOverrides {
    api_url: Option<String>,
    timeout: Option<Duration>,
}

tokio::task_local! {
    static ACTIVE_CLIENT_OVERRIDES: ClientOverrides;
}

use crate::cli::{Args, Command, DeliveryArg};
use crate::config::{Config, config_path, resolve_api_key, resolve_base_url};
use crate::exit::{CliError, ExitCode};
use crate::output::{OutputConfig, OutputFlags, OutputFormat};

/// Returns `true` when bare `capy` (with no subcommand) should launch `capy tui`
/// instead of printing CLI help: requires an interactive TTY on stdin and
/// `OutputFormat::Tty` (stdout TTY with neither `--json` nor `--quiet`).
#[must_use]
pub const fn should_launch_default_tui(stdin_is_tty: bool, format: OutputFormat) -> bool {
    stdin_is_tty && matches!(format, OutputFormat::Tty)
}

/// Executes the parsed CLI invocation and returns the mapped process exit code.
pub async fn dispatch(args: Args) -> Result<ExitCode, CliError> {
    let out = OutputConfig::from_flags(OutputFlags {
        json: args.json,
        quiet: args.quiet,
        no_color: args.no_color,
        no_osc: args.no_osc,
    })?;
    let command = match args.command {
        Some(cmd) => cmd,
        None => {
            if should_launch_default_tui(io::stdin().is_terminal(), out.format) {
                Command::default_tui()
            } else {
                Args::command().print_help().map_err(CliError::Io)?;
                println!();
                return Ok(ExitCode::Ok);
            }
        }
    };

    if args.timeout == Some(0) {
        return Err(CliError::Usage(
            "--timeout must be at least 1 second".to_owned(),
        ));
    }
    let api_url = match args.api_url {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(CliError::Usage("--api-url cannot be empty".to_owned()));
            }
            Some(trimmed.to_owned())
        }
        None => None,
    };
    let overrides = ClientOverrides {
        api_url,
        timeout: args.timeout.map(Duration::from_secs),
    };

    validate_command(&command)?;

    ACTIVE_CLIENT_OVERRIDES
        .scope(overrides, dispatch_command(command, out))
        .await
}

#[allow(clippy::too_many_lines)]
async fn dispatch_command(command: Command, out: OutputConfig) -> Result<ExitCode, CliError> {
    match command {
        Command::Tui {
            project,
            captain,
            thread,
            view,
            reduced_motion,
            no_mouse,
            images,
            compact,
            theme,
            no_splash,
        } => {
            tui::run(
                tui::TuiCmdParams {
                    project,
                    captain,
                    thread,
                    view,
                    reduced_motion,
                    no_mouse,
                    images,
                    compact,
                    theme,
                    no_splash,
                },
                out,
            )
            .await
        }
        Command::Attach {
            thread_id,
            subagents,
            reduced_motion,
            no_mouse,
            images,
            compact,
            theme,
        } => {
            crate::tui::run_attach(
                crate::tui::AttachParams {
                    thread_id,
                    subagents,
                    reduced_motion,
                    no_mouse,
                    images: crate::tui::images::ImageMode::resolve(
                        images.map(crate::cli::ImageModeArg::to_tui),
                    ),
                    compact,
                    theme: theme.map(crate::cli::ThemePresetArg::to_config),
                },
                out,
            )
            .await
        }
        Command::Auth { command } => auth::run(command, out).await,
        Command::Config { command } => config::run(command, out),
        Command::Doctor => doctor::run(out).await,
        Command::Rex { command } => rex::run(command, out),
        Command::Projects { command } => projects::run(command, out).await,
        Command::Captains { command } => captains::run(command, out).await,
        Command::Threads { command } => threads::run(command, out).await,
        Command::Send {
            thread_id,
            message,
            delivery,
            files,
            model,
            reasoning,
            wait,
        } => {
            messages::run_send(
                messages::SendParams {
                    thread_id,
                    message,
                    delivery,
                    files,
                    model,
                    reasoning,
                    wait,
                },
                out,
            )
            .await
        }
        Command::Interrupt { thread_id } => messages::run_interrupt(&thread_id, out).await,
        Command::Messages {
            thread_id,
            limit,
            before,
            after,
        } => messages::run_messages(&thread_id, limit, before, after, out).await,
        Command::Tail {
            thread_id,
            until_run,
            subagents,
            since,
        } => messages::run_tail(&thread_id, until_run, subagents, since, out).await,
        Command::Subagents { command } => subagents::run(command, out).await,
        Command::Attachments { command } => attachments::run(command, out).await,
        Command::Issues { command } => issues::run(command, out).await,
        Command::Reviews { command } => reviews::run(command, out).await,
        Command::Models { command } => models::run(command, out).await,
        Command::Usage {
            command,
            from,
            to,
            by,
            project,
        } => {
            usage::run(
                usage::UsageCmdParams {
                    command,
                    from,
                    to,
                    by,
                    project,
                },
                out,
            )
            .await
        }
    }
}

fn validate_command(command: &Command) -> Result<(), CliError> {
    match command {
        Command::Send {
            delivery,
            wait,
            model,
            reasoning,
            ..
        } => {
            if *wait && *delivery == DeliveryArg::Queue {
                return Err(CliError::Usage(
                    "--wait cannot be used with --delivery queue (queued messages do not correlate to an active run stream)".to_owned(),
                ));
            }
            if reasoning.is_some() && model.is_none() {
                return Err(CliError::Usage(
                    "--reasoning requires --model <MODEL_ID>".to_owned(),
                ));
            }
        }
        Command::Messages { limit: Some(0), .. }
        | Command::Threads {
            command: crate::cli::ThreadsCommand::Ls { limit: Some(0), .. },
        }
        | Command::Issues {
            command: crate::cli::IssuesCommand::Ls { limit: Some(0), .. },
        } => {
            return Err(CliError::Usage("--limit must be at least 1".to_owned()));
        }
        Command::Issues {
            command:
                crate::cli::IssuesCommand::Update {
                    state: None,
                    priority: None,
                    title: None,
                    add_label,
                    rm_label,
                    ..
                },
        } if add_label.is_empty() && rm_label.is_empty() => {
            return Err(CliError::Usage(
                "specify at least one update flag (--state, --priority, --title, --add-label, --rm-label)"
                    .to_owned(),
            ));
        }
        Command::Reviews { command } => match command {
            crate::cli::ReviewsCommand::Start { pr } | crate::cli::ReviewsCommand::Show { pr } => {
                reviews::parse_pr_ref(pr)?;
            }
            crate::cli::ReviewsCommand::Triage {
                pr, finding_ids, ..
            } => {
                reviews::parse_pr_ref(pr)?;
                reviews::validate_triage_inputs(finding_ids)?;
            }
        },
        Command::Usage {
            command: Some(crate::cli::UsageCommand::Balance),
            from,
            to,
            by,
            project,
        } if from.is_some() || to.is_some() || by.is_some() || project.is_some() => {
            return Err(CliError::Usage(
                "--from, --to, --by, and --project cannot be used with 'usage balance'".to_owned(),
            ));
        }
        Command::Threads {
            command:
                crate::cli::ThreadsCommand::New {
                    model: None,
                    reasoning: Some(_),
                    ..
                },
        } => {
            return Err(CliError::Usage(
                "--reasoning requires --model <MODEL_ID>".to_owned(),
            ));
        }
        _ => {}
    }
    Ok(())
}

/// Loads config, resolves credentials, and constructs an authenticated `CapyClient`.
pub(crate) fn load_authenticated_client() -> Result<(CapyClient, Config), CliError> {
    let path = config_path()?;
    let cfg = Config::load(&path)?;
    let (key, _) = resolve_api_key(&cfg)?;
    let client = build_client(key, &cfg)?;
    Ok((client, cfg))
}

/// Builds a `CapyClient` from an explicit `ApiKey` and loaded `Config`.
pub(crate) fn build_client(api_key: ApiKey, cfg: &Config) -> Result<CapyClient, CliError> {
    let overrides = ACTIVE_CLIENT_OVERRIDES
        .try_with(Clone::clone)
        .unwrap_or_default();
    let base_url = overrides.api_url.unwrap_or_else(|| resolve_base_url(cfg));
    let mut builder = CapyClient::builder(api_key).base_url(base_url);
    if let Some(timeout) = overrides.timeout {
        builder = builder.read_timeout(timeout);
    }
    builder.build().map_err(CliError::from)
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;

    use super::should_launch_default_tui;
    use crate::cli::Args;
    use crate::output::OutputFormat;

    #[test]
    fn bare_capy_defaults_to_none_subcommand_and_routes_by_tty_and_format() {
        let parsed = Args::try_parse_from(["capy"]).expect("bare capy must parse");
        assert!(parsed.command.is_none());

        assert!(should_launch_default_tui(true, OutputFormat::Tty));
        assert!(!should_launch_default_tui(false, OutputFormat::Tty));
        assert!(!should_launch_default_tui(true, OutputFormat::Tsv));
        assert!(!should_launch_default_tui(true, OutputFormat::Json));
        assert!(!should_launch_default_tui(true, OutputFormat::Quiet));
    }
}
