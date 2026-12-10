//! Config subcommands: path, show, set.

use serde::Serialize;

use crate::cli::ConfigCommand;
use crate::config::{
    Config, ENV_API_KEY, ThemePreset, UiDensity, config_path, non_empty_env, resolve_base_url,
    validate_base_url,
};
use crate::exit::{CliError, ExitCode};
use crate::output::OutputConfig;

const REDACTED_KEY: &str = "capy_***";

pub fn run(command: ConfigCommand, out: OutputConfig) -> Result<ExitCode, CliError> {
    match command {
        ConfigCommand::Path => show_path(out),
        ConfigCommand::Show => show(out),
        ConfigCommand::Set { key, value } => set(&key, &value, out),
    }
}

fn show_path(out: OutputConfig) -> Result<ExitCode, CliError> {
    let path = config_path()?;
    let path_str = path.display().to_string();

    if out.is_json() {
        #[derive(Serialize)]
        struct PathOut {
            path: String,
        }
        out.print_json(&PathOut { path: path_str })?;
    } else if out.is_quiet() {
        out.print_ids([path_str])?;
    } else {
        out.println_clean(&path_str)?;
    }

    Ok(ExitCode::Ok)
}

fn show(out: OutputConfig) -> Result<ExitCode, CliError> {
    let path = config_path()?;
    let cfg = Config::load(&path)?;
    let has_env_key = non_empty_env(ENV_API_KEY).is_some();
    let has_cfg_key = cfg
        .api_key
        .as_deref()
        .map(str::trim)
        .is_some_and(|s| !s.is_empty());
    let redacted_key = (has_env_key || has_cfg_key).then(|| REDACTED_KEY.to_owned());
    let effective_base_url = resolve_base_url(&cfg);

    if out.is_json() {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct EffectiveConfig {
            config_path: String,
            api_key: Option<String>,
            default_project: Option<String>,
            base_url: String,
            ui_density: String,
            ui_theme: String,
            ui_splash: bool,
        }
        out.print_json(&EffectiveConfig {
            config_path: path.display().to_string(),
            api_key: redacted_key,
            default_project: cfg.default_project,
            base_url: effective_base_url,
            ui_density: cfg.ui.density.as_str().to_owned(),
            ui_theme: cfg.ui.theme.as_str().to_owned(),
            ui_splash: cfg.ui.splash,
        })?;
    } else if out.is_quiet() {
        out.print_ids([path.display().to_string()])?;
    } else {
        out.print_kv(&[
            ("config_path", path.display().to_string()),
            (
                "api_key",
                redacted_key.unwrap_or_else(|| "(unset)".to_owned()),
            ),
            (
                "default_project",
                cfg.default_project.unwrap_or_else(|| "(unset)".to_owned()),
            ),
            ("base_url", effective_base_url),
            ("ui.density", cfg.ui.density.as_str().to_owned()),
            ("ui.theme", cfg.ui.theme.as_str().to_owned()),
            ("ui.splash", cfg.ui.splash.to_string()),
        ])?;
    }

    Ok(ExitCode::Ok)
}

fn set(key: &str, value: &str, out: OutputConfig) -> Result<ExitCode, CliError> {
    let normalized = key.trim();
    if matches!(normalized, "api_key" | "api-key") {
        return Err(CliError::Usage(
            "cannot set api_key via command-line arguments; run 'capy auth login' instead"
                .to_owned(),
        ));
    }

    let path = config_path()?;
    let mut cfg = Config::load(&path)?;
    let trimmed = value.trim();

    match normalized {
        "default_project" | "default-project" => {
            cfg.default_project = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        }
        "base_url" | "base-url" => {
            cfg.base_url = if trimmed.is_empty() {
                None
            } else {
                Some(validate_base_url(trimmed)?)
            };
        }
        "ui.density" | "ui_density" | "density" => {
            cfg.ui.density = if trimmed.is_empty() {
                UiDensity::Comfortable
            } else {
                UiDensity::parse_strict(trimmed).ok_or_else(|| {
                    CliError::Usage(format!(
                        "invalid ui.density '{trimmed}'; expected 'comfortable' or 'compact'"
                    ))
                })?
            };
        }
        "ui.theme" | "ui_theme" | "theme" => {
            cfg.ui.theme = if trimmed.is_empty() {
                ThemePreset::Auto
            } else {
                ThemePreset::parse_strict(trimmed).ok_or_else(|| {
                    CliError::Usage(format!(
                        "invalid ui.theme '{trimmed}'; expected auto, capy-warm, catppuccin, tokyo-night, charm-rose, or mono"
                    ))
                })?
            };
        }
        "ui.splash" | "ui_splash" | "splash" => {
            cfg.ui.splash = if trimmed.is_empty()
                || matches!(
                    trimmed.to_ascii_lowercase().as_str(),
                    "true" | "on" | "yes" | "1"
                ) {
                true
            } else if matches!(
                trimmed.to_ascii_lowercase().as_str(),
                "false" | "off" | "no" | "0"
            ) {
                false
            } else {
                return Err(CliError::Usage(format!(
                    "invalid ui.splash '{trimmed}'; expected 'true' or 'false'"
                )));
            };
        }
        other => {
            return Err(CliError::Usage(format!(
                "unknown config key '{other}'; supported keys: default_project, base_url, ui.density, ui.theme, ui.splash"
            )));
        }
    }

    cfg.save_atomic(&path)?;

    if out.is_json() {
        return show(out);
    }
    if out.is_quiet() {
        out.print_ids([path.display().to_string()])?;
    } else {
        out.println_clean(&format!("Updated {normalized} in {}", path.display()))?;
    }

    Ok(ExitCode::Ok)
}
