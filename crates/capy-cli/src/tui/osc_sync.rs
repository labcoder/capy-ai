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

/// Resolves the Linux/WSL URL launcher program and arguments without shell parsing.
///
/// Under WSL (`WSL_DISTRO_NAME` or `WSL_INTEROP`), prefers `wslview`, then
/// `rundll32.exe url.dll,FileProtocolHandler <url>` over WSL interop, and falls
/// back to `xdg-open`.
pub fn select_linux_url_launcher<FEnv, FHasBin>(
    valid_url: &str,
    mut env_lookup: FEnv,
    mut has_executable: FHasBin,
) -> (&'static str, Vec<String>)
where
    FEnv: FnMut(&str) -> Option<String>,
    FHasBin: FnMut(&str) -> bool,
{
    let is_wsl = env_lookup("WSL_DISTRO_NAME").is_some_and(|v| !v.trim().is_empty())
        || env_lookup("WSL_INTEROP").is_some_and(|v| !v.trim().is_empty());

    if is_wsl {
        if has_executable("wslview") {
            return ("wslview", vec![valid_url.to_owned()]);
        }
        if has_executable("rundll32.exe") {
            return (
                "rundll32.exe",
                vec![
                    "url.dll,FileProtocolHandler".to_owned(),
                    valid_url.to_owned(),
                ],
            );
        }
    }

    ("xdg-open", vec![valid_url.to_owned()])
}

/// Resolves the OS-appropriate external URL launcher without invoking a shell.
pub fn select_url_launcher(valid_url: &str) -> (&'static str, Vec<String>) {
    #[cfg(target_os = "macos")]
    {
        ("open", vec![valid_url.to_owned()])
    }

    #[cfg(target_os = "windows")]
    {
        (
            "rundll32.exe",
            vec![
                "url.dll,FileProtocolHandler".to_owned(),
                valid_url.to_owned(),
            ],
        )
    }

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        select_linux_url_launcher(
            valid_url,
            |key| std::env::var(key).ok(),
            |bin| crate::cmd::doctor::find_executable_in_path(bin).is_some(),
        )
    }
}

/// Validates and opens an `http://` / `https://` URL with stdio detached from the TUI.
pub(crate) fn open_external_url(url: &str) {
    let Ok(valid) = validate_http_url(url) else {
        return;
    };

    let (program, args) = select_url_launcher(valid);
    let _ = Command::new(program)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

/// Copies `text` to the clipboard via write-only OSC 52 (honoring `policy`)
/// plus a best-effort detached OS clipboard helper (`pbcopy` / `clip.exe` / `wl-copy` / `xclip`).
pub(crate) fn copy_to_clipboard(text: &str, policy: OscPolicy) {
    if text.is_empty() {
        return;
    }
    if let Ok(Some(seq)) = crate::term::osc52::encode(text, policy) {
        write_raw_stdout(seq.as_bytes());
    }
    let payload = text.to_owned();
    let _ = std::thread::Builder::new()
        .name("capy-clipboard".to_owned())
        .spawn(move || {
            write_os_clipboard(&payload);
        });
}

fn write_os_clipboard(text: &str) {
    #[cfg(target_os = "macos")]
    let candidates: &[(&str, &[&str])] = &[("pbcopy", &[])];

    #[cfg(target_os = "windows")]
    let candidates: &[(&str, &[&str])] = &[("clip.exe", &[])];

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let candidates: &[(&str, &[&str])] = &[
        ("wl-copy", &[]),
        ("xclip", &["-selection", "clipboard"]),
        ("xsel", &["--clipboard", "--input"]),
    ];

    for &(program, args) in candidates {
        if let Ok(mut child) = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            if let Ok(status) = child.wait()
                && status.success()
            {
                return;
            }
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wsl_url_launcher_prefers_wslview_then_rundll32_then_xdg_open() {
        let url = "https://capy.ai/threads/jam_1?tab=runs&view=full";

        // WSL with wslview available
        let (prog, args) = select_linux_url_launcher(
            url,
            |k| (k == "WSL_DISTRO_NAME").then(|| "Ubuntu".to_owned()),
            |bin| bin == "wslview" || bin == "rundll32.exe",
        );
        assert_eq!(prog, "wslview");
        assert_eq!(args, vec![url]);

        // WSL without wslview falls back to rundll32.exe (no cmd.exe shell parsing of `&`)
        let (prog, args) = select_linux_url_launcher(
            url,
            |k| (k == "WSL_INTEROP").then(|| "/run/WSL/123_interop".to_owned()),
            |bin| bin == "rundll32.exe",
        );
        assert_eq!(prog, "rundll32.exe");
        assert_eq!(args, vec!["url.dll,FileProtocolHandler", url]);

        // WSL with neither wslview nor rundll32.exe falls back to xdg-open
        let (prog, args) = select_linux_url_launcher(
            url,
            |k| (k == "WSL_DISTRO_NAME").then(|| "Ubuntu".to_owned()),
            |_| false,
        );
        assert_eq!(prog, "xdg-open");
        assert_eq!(args, vec![url]);

        // Non-WSL Linux always picks xdg-open even if interop binaries exist
        let (prog, args) = select_linux_url_launcher(url, |_| None, |_| true);
        assert_eq!(prog, "xdg-open");
        assert_eq!(args, vec![url]);
    }
}
