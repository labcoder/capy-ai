//! Diagnostic checks: config path, API authentication, terminal capabilities, and Rex CLI.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::config::{Config, config_path, resolve_api_key, resolve_base_url};
use crate::exit::{CliError, ExitCode};
use crate::output::OutputConfig;
use crate::term::caps::ColorSupport;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)]
struct DoctorReport {
    config_path: String,
    config_exists: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    config_mode_octal: Option<String>,
    base_url: String,
    auth_status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    auth_source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    projects_count: Option<usize>,
    is_tty: bool,
    color_support: String,
    osc7501: bool,
    osc7577: bool,
    osc8: bool,
    osc52: bool,
    focus_events: bool,
    bracketed_paste: bool,
    rex_path: Option<String>,
}

pub async fn run(out: OutputConfig) -> Result<ExitCode, CliError> {
    let path = config_path()?;
    let config_exists = path.exists();
    let config_mode_octal = file_mode_octal(&path);
    let cfg = Config::load(&path).unwrap_or_default();
    let base_url = resolve_base_url(&cfg);

    let (auth_status, auth_source, projects_count) = match resolve_api_key(&cfg) {
        Ok((key, source)) => match super::build_client(key, &cfg) {
            Ok(client) => match client.list_projects().await {
                Ok(projects) => (
                    "ok".to_owned(),
                    Some(source.as_str().to_owned()),
                    Some(projects.len()),
                ),
                Err(err) => (
                    format!("error: {err}"),
                    Some(source.as_str().to_owned()),
                    None,
                ),
            },
            Err(err) => (
                format!("invalid config: {err}"),
                Some(source.as_str().to_owned()),
                None,
            ),
        },
        Err(_) => ("missing".to_owned(), None, None),
    };

    let caps = out.caps;
    let rex_path = find_executable_in_path("rex").map(|p| p.display().to_string());

    let report = DoctorReport {
        config_path: path.display().to_string(),
        config_exists,
        config_mode_octal,
        base_url,
        auth_status,
        auth_source,
        projects_count,
        is_tty: caps.is_tty,
        color_support: color_label(caps.color).to_owned(),
        osc7501: caps.osc7501,
        osc7577: caps.osc7577,
        osc8: caps.osc8,
        osc52: caps.osc52,
        focus_events: caps.focus_events,
        bracketed_paste: caps.bracketed_paste,
        rex_path,
    };

    if out.is_json() {
        out.print_json(&report)?;
    } else if out.is_quiet() {
        out.print_ids([report.auth_status])?;
    } else {
        let mut pairs = vec![
            ("config_path", report.config_path),
            ("config_exists", report.config_exists.to_string()),
        ];
        if let Some(mode) = report.config_mode_octal {
            pairs.push(("config_mode", mode));
        }
        pairs.push(("base_url", report.base_url));
        pairs.push(("auth", report.auth_status));
        if let Some(src) = report.auth_source {
            pairs.push(("auth_source", src));
        }
        if let Some(count) = report.projects_count {
            pairs.push(("projects", count.to_string()));
        }
        pairs.push(("tty", report.is_tty.to_string()));
        pairs.push(("color", report.color_support));
        pairs.push(("osc7501", report.osc7501.to_string()));
        pairs.push(("osc7577", report.osc7577.to_string()));
        pairs.push(("osc8", report.osc8.to_string()));
        pairs.push(("osc52", report.osc52.to_string()));
        pairs.push(("focus_events", report.focus_events.to_string()));
        pairs.push(("bracketed_paste", report.bracketed_paste.to_string()));
        pairs.push((
            "rex",
            report
                .rex_path
                .unwrap_or_else(|| "not found on PATH".to_owned()),
        ));
        out.print_kv(&pairs)?;
    }

    Ok(ExitCode::Ok)
}

const fn color_label(color: ColorSupport) -> &'static str {
    match color {
        ColorSupport::None => "none",
        ColorSupport::Ansi16 => "ansi16",
        ColorSupport::Ansi256 => "ansi256",
        ColorSupport::TrueColor => "truecolor",
    }
}

fn file_mode_octal(path: &Path) -> Option<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(path)
            .ok()
            .map(|m| format!("{:04o}", m.permissions().mode() & 0o777))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

pub(crate) fn find_executable_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    #[cfg(windows)]
    let pathext = std::env::var("PATHEXT").ok();

    for dir in std::env::split_paths(&path_var) {
        #[cfg(windows)]
        {
            for candidate_name in windows_candidate_names(name, pathext.as_deref()) {
                let candidate = dir.join(candidate_name);
                if is_executable_file(&candidate) {
                    return Some(candidate);
                }
            }
        }
        #[cfg(not(windows))]
        {
            let candidate = dir.join(name);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(any(windows, test))]
fn windows_candidate_names(name: &str, pathext: Option<&str>) -> Vec<String> {
    if Path::new(name).extension().is_some() {
        return vec![name.to_owned()];
    }

    let raw_exts: Vec<&str> = pathext
        .map(|s| {
            s.split(';')
                .map(str::trim)
                .filter(|ext| !ext.is_empty())
                .collect::<Vec<_>>()
        })
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| vec![".exe", ".cmd", ".bat", ".com"]);

    let mut out = Vec::new();
    for raw in raw_exts {
        let lower = raw.to_ascii_lowercase();
        let with_dot = if lower.starts_with('.') {
            lower
        } else {
            format!(".{lower}")
        };
        let candidate = format!("{name}{with_dot}");
        if !out
            .iter()
            .any(|existing: &String| existing.eq_ignore_ascii_case(&candidate))
        {
            out.push(candidate);
        }
    }
    out
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_pathext_candidates_handle_default_custom_and_explicit_extension() {
        assert_eq!(
            windows_candidate_names("rex", None),
            vec!["rex.exe", "rex.cmd", "rex.bat", "rex.com"]
        );
        assert_eq!(
            windows_candidate_names("capy", Some(".COM;.EXE;.BAT;.CMD")),
            vec!["capy.com", "capy.exe", "capy.bat", "capy.cmd"]
        );
        assert_eq!(
            windows_candidate_names("rundll32.exe", Some(".EXE;.CMD")),
            vec!["rundll32.exe"]
        );
    }
}
