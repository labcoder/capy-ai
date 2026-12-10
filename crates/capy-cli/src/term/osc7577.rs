//! Program Resume Protocol (OSC 7577) encoder.
//!
//! Wire syntax: `ESC ] 7577 ; body:mac=<64-hex> ESC \`
//! where `mac` is lowercase hex `SHA-256(body + ":" + token)` (plain SHA-256,
//! not HMAC).

use std::fmt::Write as _;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use sha2::{Digest, Sha256};

use super::{OscPolicy, TermError};

/// Environment variable providing the terminal-issued OSC 7577 authentication token.
pub const TOKEN_ENV_VAR: &str = "OSC7577_TOKEN";

/// Reads `OSC7577_TOKEN` from the process environment, ignoring empty values.
pub fn token_from_env() -> Option<String> {
    std::env::var(TOKEN_ENV_VAR)
        .ok()
        .filter(|value| !value.is_empty())
}

/// Returns current Unix timestamp in seconds (at least 1).
pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(1, |d| d.as_secs().max(1))
}

/// Safe, read-only commands eligible for terminal resume via OSC 7577.
///
/// Write commands and secret flags are excluded by construction so terminal
/// restarts never replay billable mutations or persist credentials.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResumeCommand {
    /// `capy attach <thread_id>`
    Attach {
        program: String,
        thread_id: String,
        subagents: bool,
        reduced_motion: bool,
        no_mouse: bool,
        no_osc: bool,
    },
    /// `capy tui`
    Tui {
        program: String,
        project: Option<String>,
        reduced_motion: bool,
        no_mouse: bool,
        no_osc: bool,
    },
}

impl ResumeCommand {
    /// Builds a read-only `capy attach <thread_id>` resume command.
    pub fn attach(thread_id: impl Into<String>) -> Self {
        Self::Attach {
            program: "capy".to_owned(),
            thread_id: thread_id.into(),
            subagents: false,
            reduced_motion: false,
            no_mouse: false,
            no_osc: false,
        }
    }

    /// Builds a read-only `capy tui` resume command.
    pub fn tui() -> Self {
        Self::Tui {
            program: "capy".to_owned(),
            project: None,
            reduced_motion: false,
            no_mouse: false,
            no_osc: false,
        }
    }

    /// Overrides the executable name/path (`argv[0]`).
    #[must_use]
    pub fn with_program(mut self, program: impl Into<String>) -> Self {
        let program = program.into();
        match &mut self {
            Self::Attach { program: p, .. } | Self::Tui { program: p, .. } => *p = program,
        }
        self
    }

    /// Expands `--subagents` on `capy attach`.
    #[must_use]
    pub fn with_subagents(mut self, subagents: bool) -> Self {
        if let Self::Attach { subagents: s, .. } = &mut self {
            *s = subagents;
        }
        self
    }

    /// Sets `--project <CODE|ID>` on `capy tui`.
    #[must_use]
    pub fn with_project(mut self, project: impl Into<String>) -> Self {
        if let Self::Tui { project: p, .. } = &mut self {
            *p = Some(project.into());
        }
        self
    }

    /// Preserves `--reduced-motion`, `--no-mouse`, and `--no-osc` flags.
    #[must_use]
    pub fn with_ui_flags(mut self, reduced_motion: bool, no_mouse: bool, no_osc: bool) -> Self {
        match &mut self {
            Self::Attach {
                reduced_motion: rm,
                no_mouse: nm,
                no_osc: no,
                ..
            }
            | Self::Tui {
                reduced_motion: rm,
                no_mouse: nm,
                no_osc: no,
                ..
            } => {
                *rm = reduced_motion;
                *nm = no_mouse;
                *no = no_osc;
            }
        }
        self
    }

    /// Materializes and validates the `argv` list.
    pub fn to_argv(&self) -> Result<Vec<String>, TermError> {
        let mut argv = Vec::new();
        match self {
            Self::Attach {
                program,
                thread_id,
                subagents,
                reduced_motion,
                no_mouse,
                no_osc,
            } => {
                validate_program(program)?;
                validate_safe_arg("thread_id", thread_id)?;
                argv.push(program.clone());
                argv.push("attach".to_owned());
                argv.push(thread_id.clone());
                if *subagents {
                    argv.push("--subagents".to_owned());
                }
                append_common_flags(&mut argv, *reduced_motion, *no_mouse, *no_osc);
            }
            Self::Tui {
                program,
                project,
                reduced_motion,
                no_mouse,
                no_osc,
            } => {
                validate_program(program)?;
                argv.push(program.clone());
                argv.push("tui".to_owned());
                if let Some(proj) = project {
                    validate_safe_arg("project", proj)?;
                    argv.push("--project".to_owned());
                    argv.push(proj.clone());
                }
                append_common_flags(&mut argv, *reduced_motion, *no_mouse, *no_osc);
            }
        }
        Ok(argv)
    }
}

fn append_common_flags(argv: &mut Vec<String>, reduced_motion: bool, no_mouse: bool, no_osc: bool) {
    if reduced_motion {
        argv.push("--reduced-motion".to_owned());
    }
    if no_mouse {
        argv.push("--no-mouse".to_owned());
    }
    if no_osc {
        argv.push("--no-osc".to_owned());
    }
}

fn validate_program(program: &str) -> Result<(), TermError> {
    if program.is_empty() || program.chars().any(char::is_control) {
        return Err(TermError::InvalidResumeField {
            field: "program",
            reason: "must be non-empty without control characters",
        });
    }
    let has_separator = program.contains('/') || program.contains('\\');
    if has_separator {
        if !Path::new(program).is_absolute() {
            return Err(TermError::InvalidResumeField {
                field: "program",
                reason: "relative program paths are disallowed by OSC 7577",
            });
        }
    } else if program.starts_with('-') {
        return Err(TermError::InvalidResumeField {
            field: "program",
            reason: "bare command name must not start with '-'",
        });
    }
    Ok(())
}

fn validate_safe_arg(field: &'static str, value: &str) -> Result<(), TermError> {
    if value.is_empty() || value.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(TermError::InvalidResumeField {
            field,
            reason: "must be non-empty without whitespace or control characters",
        });
    }
    if value.starts_with('-') {
        return Err(TermError::InvalidResumeField {
            field,
            reason: "value must not start with '-'",
        });
    }
    if value.starts_with("capy_") {
        return Err(TermError::InvalidResumeField {
            field,
            reason: "API keys must never be embedded in OSC 7577 commands",
        });
    }
    Ok(())
}

/// Encodes an OSC 7577 resume sequence using an explicit `token`.
///
/// Returns `Ok(None)` silently when `policy` is disabled or `token` is empty.
pub fn encode_resume(
    pid: u32,
    timestamp_secs: u64,
    command: &ResumeCommand,
    cwd: Option<&str>,
    token: &str,
    policy: OscPolicy,
) -> Result<Option<String>, TermError> {
    if pid == 0 {
        return Err(TermError::InvalidResumeField {
            field: "pid",
            reason: "must be positive",
        });
    }
    if timestamp_secs == 0 {
        return Err(TermError::InvalidResumeField {
            field: "time",
            reason: "must be positive",
        });
    }

    let argv = command.to_argv()?;

    if let Some(dir) = cwd
        && (dir.is_empty() || dir.chars().any(char::is_control) || !Path::new(dir).is_absolute())
    {
        return Err(TermError::InvalidResumeField {
            field: "cwd",
            reason: "must be an absolute path without control characters",
        });
    }

    if !policy.is_enabled() || token.is_empty() {
        return Ok(None);
    }

    let encoded_argv: Vec<String> = argv
        .iter()
        .map(|arg| STANDARD.encode(arg.as_bytes()))
        .collect();

    let mut body = format!(
        "pid={pid}:time={timestamp_secs}:argv={}",
        encoded_argv.join(",")
    );
    if let Some(dir) = cwd {
        body.push_str(":cwd=");
        body.push_str(&STANDARD.encode(dir.as_bytes()));
    }

    let mac = compute_mac(&body, token);
    Ok(Some(format!("\x1b]7577;{body}:mac={mac}\x1b\\")))
}

/// Encodes an OSC 7577 resume sequence reading `OSC7577_TOKEN` from the environment.
pub fn encode_resume_from_env(
    command: &ResumeCommand,
    cwd: Option<&str>,
    policy: OscPolicy,
) -> Result<Option<String>, TermError> {
    let Some(token) = token_from_env() else {
        let _ = command.to_argv()?;
        return Ok(None);
    };
    encode_resume(
        std::process::id(),
        now_unix_secs(),
        command,
        cwd,
        &token,
        policy,
    )
}

/// Encodes an explicit OSC 7577 `clear=1` sequence for intentional exit.
///
/// Returns `Ok(None)` silently when `policy` is disabled or `token` is empty.
pub fn encode_clear(
    pid: u32,
    timestamp_secs: u64,
    token: &str,
    policy: OscPolicy,
) -> Result<Option<String>, TermError> {
    if pid == 0 {
        return Err(TermError::InvalidResumeField {
            field: "pid",
            reason: "must be positive",
        });
    }
    if timestamp_secs == 0 {
        return Err(TermError::InvalidResumeField {
            field: "time",
            reason: "must be positive",
        });
    }
    if !policy.is_enabled() || token.is_empty() {
        return Ok(None);
    }

    let body = format!("pid={pid}:time={timestamp_secs}:clear=1");
    let mac = compute_mac(&body, token);
    Ok(Some(format!("\x1b]7577;{body}:mac={mac}\x1b\\")))
}

/// Encodes an explicit OSC 7577 `clear=1` sequence using `OSC7577_TOKEN` from env.
pub fn encode_clear_from_env(policy: OscPolicy) -> Result<Option<String>, TermError> {
    let Some(token) = token_from_env() else {
        return Ok(None);
    };
    encode_clear(std::process::id(), now_unix_secs(), &token, policy)
}

/// Computes lowercase hex `SHA-256(body + ":" + token)` (plain SHA-256, not HMAC).
fn compute_mac(body: &str, token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(body.as_bytes());
    hasher.update(b":");
    hasher.update(token.as_bytes());
    let digest = hasher.finalize();

    let mut hex = String::with_capacity(64);
    for byte in digest {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}
