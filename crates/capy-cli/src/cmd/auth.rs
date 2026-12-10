//! Authentication commands: login, status, logout.

use std::io::{self, IsTerminal as _, Read as _, Write as _};

use capy_api::models::UsageBalance;
use capy_api::{ApiError, ApiKey};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use serde::Serialize;

use crate::cli::AuthCommand;
use crate::config::{Config, ENV_API_KEY, config_path, non_empty_env, resolve_api_key};
use crate::exit::{CliError, ExitCode};
use crate::output::OutputConfig;

struct RawModeGuard;

impl RawModeGuard {
    fn enter() -> Result<Self, CliError> {
        enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for RawModeGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
    }
}

pub async fn run(command: AuthCommand, out: OutputConfig) -> Result<ExitCode, CliError> {
    match command {
        AuthCommand::Login { key_stdin } => login(key_stdin, out).await,
        AuthCommand::Status => status(out).await,
        AuthCommand::Logout => logout(out),
    }
}

async fn login(key_stdin: bool, out: OutputConfig) -> Result<ExitCode, CliError> {
    let raw = if key_stdin {
        let mut buf = String::new();
        io::stdin().read_to_string(&mut buf)?;
        buf.trim().to_owned()
    } else if io::stdin().is_terminal() {
        read_secret_tty("Enter Capy API key (capy_...): ")?
    } else {
        return Err(CliError::Usage(
            "cannot prompt for API key without a TTY; pass --key-stdin or set CAPY_API_KEY"
                .to_owned(),
        ));
    };

    let key = ApiKey::new(raw)?;
    let path = config_path()?;
    let mut cfg = Config::load(&path)?;
    let client = super::build_client(key.clone(), &cfg)?;
    let projects = client.list_projects().await?;

    cfg.api_key = Some(key.as_str().to_owned());
    cfg.save_atomic(&path)?;

    if out.is_json() {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct LoginResult {
            authenticated: bool,
            projects: usize,
            config_path: String,
        }
        out.print_json(&LoginResult {
            authenticated: true,
            projects: projects.len(),
            config_path: path.display().to_string(),
        })?;
    } else if out.is_quiet() {
        out.print_ids([path.display().to_string()])?;
    } else {
        out.print_kv(&[
            ("status", "authenticated".to_owned()),
            ("projects", projects.len().to_string()),
            ("config_path", path.display().to_string()),
        ])?;
    }

    Ok(ExitCode::Ok)
}

async fn status(out: OutputConfig) -> Result<ExitCode, CliError> {
    let path = config_path()?;
    let cfg = Config::load(&path)?;
    let (key, source) = resolve_api_key(&cfg)?;
    let client = super::build_client(key.clone(), &cfg)?;
    let projects = client.list_projects().await?;

    let (balance, balance_note) = match client.get_usage_balance().await {
        Ok(b) => (Some(b), None),
        Err(ApiError::Forbidden { message, .. }) => (None, Some(format!("forbidden: {message}"))),
        Err(err) => return Err(CliError::Api(err)),
    };

    if out.is_json() {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct AuthStatusJson<'a> {
            authenticated: bool,
            api_key: String,
            source: &'a str,
            projects: usize,
            #[serde(skip_serializing_if = "Option::is_none")]
            balance: Option<UsageBalance>,
            #[serde(skip_serializing_if = "Option::is_none")]
            balance_error: Option<String>,
        }
        out.print_json(&AuthStatusJson {
            authenticated: true,
            api_key: key.to_string(),
            source: source.as_str(),
            projects: projects.len(),
            balance,
            balance_error: balance_note,
        })?;
    } else if out.is_quiet() {
        out.print_ids([key.to_string()])?;
    } else {
        let balance_display = match (&balance, &balance_note) {
            (Some(b), _) => format_balance(b),
            (None, Some(note)) => note.clone(),
            (None, None) => "unavailable".to_owned(),
        };
        out.print_kv(&[
            ("authenticated", "true".to_owned()),
            ("api_key", key.to_string()),
            ("source", source.as_str().to_owned()),
            ("projects", projects.len().to_string()),
            ("balance", balance_display),
        ])?;
    }

    Ok(ExitCode::Ok)
}

fn logout(out: OutputConfig) -> Result<ExitCode, CliError> {
    let path = config_path()?;
    let mut cfg = Config::load(&path)?;
    let had_stored_key = cfg.api_key.take().is_some();
    if had_stored_key {
        cfg.save_atomic(&path)?;
    }

    if non_empty_env(ENV_API_KEY).is_some() {
        eprintln!("note: {ENV_API_KEY} is still set in the environment");
    }

    if out.is_json() {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct LogoutResult {
            removed: bool,
            config_path: String,
        }
        out.print_json(&LogoutResult {
            removed: had_stored_key,
            config_path: path.display().to_string(),
        })?;
    } else if out.is_quiet() {
        out.print_ids([path.display().to_string()])?;
    } else if had_stored_key {
        out.println_clean(&format!("Removed stored API key from {}", path.display()))?;
    } else {
        out.println_clean("No stored API key found")?;
    }

    Ok(ExitCode::Ok)
}

fn format_balance(balance: &UsageBalance) -> String {
    if balance.unlimited {
        return "unlimited".to_owned();
    }
    match balance.remaining_dollars {
        Some(dollars) if dollars.is_finite() => format!("{dollars:.2} {}", balance.currency),
        _ => "unavailable".to_owned(),
    }
}

fn read_secret_tty(prompt: &str) -> Result<String, CliError> {
    let mut stderr = io::stderr().lock();
    stderr.write_all(prompt.as_bytes())?;
    stderr.flush()?;
    drop(stderr);

    let _guard = RawModeGuard::enter()?;
    let mut buf = String::new();

    loop {
        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => match key.code {
                KeyCode::Enter => {
                    let mut err = io::stderr().lock();
                    err.write_all(b"\r\n")?;
                    err.flush()?;
                    break;
                }
                KeyCode::Backspace => {
                    buf.pop();
                }
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    let mut err = io::stderr().lock();
                    err.write_all(b"\r\n")?;
                    err.flush()?;
                    return Err(CliError::Runtime("login cancelled".to_owned()));
                }
                KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    let mut err = io::stderr().lock();
                    err.write_all(b"\r\n")?;
                    err.flush()?;
                    if buf.is_empty() {
                        return Err(CliError::Usage("no API key provided".to_owned()));
                    }
                    break;
                }
                KeyCode::Esc => {
                    let mut err = io::stderr().lock();
                    err.write_all(b"\r\n")?;
                    err.flush()?;
                    return Err(CliError::Runtime("login cancelled".to_owned()));
                }
                KeyCode::Char(c)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    buf.push(c);
                }
                _ => {}
            },
            Event::Paste(text) => {
                buf.push_str(text.trim_end_matches(['\r', '\n']));
            }
            _ => {}
        }
    }

    Ok(buf.trim().to_owned())
}
