//! OSC 7501 status syncing, OSC 7577 resume lifecycle, and external URL opening.

use std::io::{self, Write as _};
use std::process::{Command, Stdio};

use capy_api::models::{Subagent, SubagentStatus, Thread, ThreadAskKind, ThreadStatus};

use crate::term::OscPolicy;
use crate::term::osc7501::{BlockedKind, StatusId, StatusRecord, StatusState, StatusTracker};
use crate::term::osc7577::{self, ResumeCommand};
use crate::term::sanitize::{sanitize_single_line, validate_http_url};
use crate::tui::AttachParams;
use crate::tui::state::AttachState;

/// Registers the read-only `capy attach <canonical_id>` OSC 7577 resume command on entry.
pub(crate) fn emit_osc7577_resume(
    canonical_id: &str,
    params: &AttachParams,
    reduced_motion: bool,
    policy: OscPolicy,
) {
    let cmd = ResumeCommand::attach(canonical_id)
        .with_subagents(params.subagents)
        .with_ui_flags(reduced_motion, params.no_mouse, !policy.is_enabled());
    let cwd = std::env::current_dir()
        .ok()
        .and_then(|p| p.to_str().map(ToOwned::to_owned));
    if let Ok(Some(seq)) = osc7577::encode_resume_from_env(&cmd, cwd.as_deref(), policy) {
        write_raw_stdout(seq.as_bytes());
    }
}

/// Builds the safe read-only OSC 7577 resume command for `capy tui`.
pub fn build_tui_resume_command(
    project: Option<&str>,
    reduced_motion: bool,
    no_mouse: bool,
    policy: OscPolicy,
) -> ResumeCommand {
    let mut cmd =
        ResumeCommand::tui().with_ui_flags(reduced_motion, no_mouse, !policy.is_enabled());
    if let Some(proj) = project.map(str::trim).filter(|s| !s.is_empty()) {
        cmd = cmd.with_project(proj);
    }
    cmd
}

/// Registers the read-only `capy tui` OSC 7577 resume command on entry.
pub(crate) fn emit_osc7577_tui_resume(
    project: Option<&str>,
    reduced_motion: bool,
    no_mouse: bool,
    policy: OscPolicy,
) {
    let cmd = build_tui_resume_command(project, reduced_motion, no_mouse, policy);
    let cwd = std::env::current_dir()
        .ok()
        .and_then(|p| p.to_str().map(ToOwned::to_owned));
    if let Ok(Some(seq)) = osc7577::encode_resume_from_env(&cmd, cwd.as_deref(), policy) {
        write_raw_stdout(seq.as_bytes());
    }
}

/// Builds a root-only OSC 7501 status record summarizing visible Mission Control threads.
///
/// Never attaches child thread IDs so concurrent `capy attach` panes never collide.
pub fn build_mission_osc7501_record(
    working: usize,
    needs_you: usize,
    failed: usize,
    idle: usize,
    blocked_kind: Option<BlockedKind>,
) -> StatusRecord {
    let (state, kind) = if needs_you > 0 {
        (
            StatusState::Blocked,
            Some(blocked_kind.unwrap_or(BlockedKind::Question)),
        )
    } else if working > 0 {
        (StatusState::Working, None)
    } else if failed > 0 {
        (StatusState::Error, None)
    } else {
        (StatusState::Idle, None)
    };

    let mut parts = Vec::new();
    if needs_you > 0 {
        parts.push(format!("{needs_you} needs you"));
    }
    if working > 0 {
        parts.push(format!("{working} working"));
    }
    if failed > 0 {
        parts.push(format!("{failed} failed"));
    }
    if idle > 0 || parts.is_empty() {
        parts.push(format!("{idle} idle"));
    }

    let mut rec = StatusRecord::root(state)
        .with_app("capy")
        .with_title(format!("capy tui: {}", parts.join(" · ")));
    if let Some(k) = kind {
        rec = rec.with_kind(k);
    }
    rec
}

/// Emits root-only OSC 7501 status updates for `capy tui`.
pub(crate) fn sync_mission_osc7501(record: &StatusRecord, tracker: &mut StatusTracker) {
    if let Ok(sequences) = tracker.sync(record, &[]) {
        for seq in sequences {
            write_raw_stdout(seq.as_bytes());
        }
    }
}

/// Clears all OSC 7501 status records and OSC 7577 resume registration on intentional exit.
pub(crate) fn clear_osc_on_exit(status_tracker: &mut StatusTracker, policy: OscPolicy) {
    if let Some(clear_7501) = status_tracker.clear_all() {
        write_raw_stdout(clear_7501.as_bytes());
    }
    if let Ok(Some(clear_7577)) = osc7577::encode_clear_from_env(policy) {
        write_raw_stdout(clear_7577.as_bytes());
    }
}

/// Diffs and emits OSC 7501 root thread + bounded child subagent status records.
pub(crate) fn sync_osc7501(state: &AttachState, tracker: &mut StatusTracker) {
    let Some(thread) = state.thread.as_ref() else {
        return;
    };
    let root = build_root_status_record(thread);
    let children: Vec<StatusRecord> = state
        .subagents
        .iter()
        .filter_map(build_subagent_status_record)
        .collect();

    if let Ok(sequences) = tracker.sync(&root, &children) {
        for seq in sequences {
            write_raw_stdout(seq.as_bytes());
        }
    }
}

/// Validates and opens an `http://` / `https://` URL with stdio detached from the TUI.
pub(crate) fn open_external_url(url: &str) {
    let Ok(valid) = validate_http_url(url) else {
        return;
    };

    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        c.arg(valid);
        c
    };

    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = Command::new("cmd");
        c.args(["/C", "start", "", valid]);
        c
    };

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(valid);
        c
    };

    let _ = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

/// Writes raw terminal control bytes directly to stdout and flushes.
pub(crate) fn write_raw_stdout(bytes: &[u8]) {
    let mut stdout = io::stdout();
    let _ = stdout.write_all(bytes);
    let _ = stdout.flush();
}

fn build_root_status_record(thread: &Thread) -> StatusRecord {
    let (status_state, blocked_kind) = if thread.needs_you {
        let kind = match thread.ask.as_ref().map(|a| &a.kind) {
            Some(ThreadAskKind::Environment | ThreadAskKind::Mcp | ThreadAskKind::Credits) => {
                BlockedKind::Auth
            }
            Some(ThreadAskKind::Desktop | ThreadAskKind::Terminal) => BlockedKind::Permission,
            _ => BlockedKind::Question,
        };
        (StatusState::Blocked, Some(kind))
    } else {
        let st = match thread.status {
            ThreadStatus::Working | ThreadStatus::Waiting => StatusState::Working,
            ThreadStatus::Failed => StatusState::Error,
            ThreadStatus::Idle | ThreadStatus::Archived | ThreadStatus::Unknown(_) => {
                StatusState::Idle
            }
        };
        (st, None)
    };

    let mut rec = StatusRecord::root(status_state).with_app("capy");
    if let Some(kind) = blocked_kind {
        rec = rec.with_kind(kind);
    }
    if let Some(title) = thread.title.as_deref() {
        rec = rec.with_title(title);
    }
    if let Some(ask_text) = thread.ask.as_ref().and_then(|a| a.text.as_deref()) {
        // StatusTracker omits `msg` on Blocked records by default (privacy redaction).
        rec = rec.with_msg(ask_text);
    }
    rec
}

fn build_subagent_status_record(sa: &Subagent) -> Option<StatusRecord> {
    let sanitized_segments: Vec<String> = sa
        .subagent_path
        .split('.')
        .map(|seg| {
            seg.chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+'))
                .take(24)
                .collect::<String>()
        })
        .filter(|s| !s.is_empty())
        .collect();

    let raw_id = if sanitized_segments.is_empty() {
        format!("subagent/{}", sanitize_id_token(&sa.id))
    } else {
        format!("subagent/{}", sanitized_segments.join("/"))
    };
    let id = StatusId::parse(&raw_id).ok()?;
    let st = match sa.status {
        SubagentStatus::Working | SubagentStatus::Waiting => StatusState::Working,
        SubagentStatus::Done => StatusState::Done,
        SubagentStatus::Failed => StatusState::Error,
        SubagentStatus::Idle | SubagentStatus::Unknown(_) => StatusState::Idle,
    };

    let mut rec = StatusRecord::child(id, st).with_app("capy");
    if let Some(title) = sa.title.as_deref() {
        rec = rec.with_title(sanitize_single_line(title));
    }
    Some(rec)
}

fn sanitize_id_token(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        .take(32)
        .collect();
    if cleaned.is_empty() {
        "child".to_owned()
    } else {
        cleaned
    }
}
