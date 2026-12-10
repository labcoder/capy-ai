//! Configuration persistence, credential resolution, and default-project lookup.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use capy_api::models::Project;
use capy_api::{API_BASE_URL, ApiKey, CapyClient};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::exit::CliError;

/// Environment variable overriding the API key (takes precedence over config.toml).
pub const ENV_API_KEY: &str = "CAPY_API_KEY";
/// Environment variable overriding the config file path.
pub const ENV_CONFIG_PATH: &str = "CAPY_CONFIG";
/// Environment variable overriding the API base URL.
pub const ENV_API_BASE_URL: &str = "CAPY_API_BASE_URL";
/// Environment variable overriding the default project selector.
pub const ENV_PROJECT: &str = "CAPY_PROJECT";
/// Environment variable disabling the startup welcome splash in `capy tui`.
pub const ENV_NO_SPLASH: &str = "CAPY_NO_SPLASH";

/// Resolves whether the startup welcome splash should display in `capy tui`.
pub fn resolve_splash_enabled(no_splash_flag: bool, config_splash: bool, is_tty: bool) -> bool {
    resolve_splash_with_env(no_splash_flag, config_splash, is_tty, |key| {
        std::env::var(key).ok()
    })
}

/// Pure splash-enablement check parameterized over env lookup for testing.
pub fn resolve_splash_with_env<F>(
    no_splash_flag: bool,
    config_splash: bool,
    is_tty: bool,
    mut env_lookup: F,
) -> bool
where
    F: FnMut(&str) -> Option<String>,
{
    if !is_tty || no_splash_flag {
        return false;
    }
    if let Some(val) = env_lookup(ENV_NO_SPLASH) {
        let trimmed = val.trim();
        if trimmed.eq_ignore_ascii_case("1")
            || trimmed.eq_ignore_ascii_case("true")
            || trimmed.eq_ignore_ascii_case("yes")
            || trimmed.eq_ignore_ascii_case("on")
        {
            return false;
        }
    }
    config_splash
}

/// Layout density for `capy attach` and `capy tui`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UiDensity {
    #[default]
    Comfortable,
    Compact,
}

impl UiDensity {
    /// Canonical lowercase label for config, CLI output, and toasts.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Comfortable => "comfortable",
            Self::Compact => "compact",
        }
    }

    /// Flips between `Comfortable` and `Compact`.
    #[must_use]
    pub const fn toggle(self) -> Self {
        match self {
            Self::Comfortable => Self::Compact,
            Self::Compact => Self::Comfortable,
        }
    }

    /// Strict parser used by `capy config set`.
    pub fn parse_strict(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "comfortable" => Some(Self::Comfortable),
            "compact" => Some(Self::Compact),
            _ => None,
        }
    }
}

impl<'de> Deserialize<'de> for UiDensity {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = Option::<String>::deserialize(deserializer).unwrap_or(None);
        Ok(match raw.as_deref().map(str::trim) {
            Some(s) if s.eq_ignore_ascii_case("compact") => Self::Compact,
            _ => Self::Comfortable,
        })
    }
}

/// Color theme presets for `capy attach` and `capy tui`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePreset {
    #[default]
    Auto,
    CapyWarm,
    Catppuccin,
    TokyoNight,
    CharmRose,
    Mono,
}

impl ThemePreset {
    /// All presets in cycling order.
    pub const ALL: &'static [Self] = &[
        Self::Auto,
        Self::CapyWarm,
        Self::Catppuccin,
        Self::TokyoNight,
        Self::CharmRose,
        Self::Mono,
    ];

    /// Canonical lowercase kebab-case label for config, CLI output, and toasts.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::CapyWarm => "capy-warm",
            Self::Catppuccin => "catppuccin",
            Self::TokyoNight => "tokyo-night",
            Self::CharmRose => "charm-rose",
            Self::Mono => "mono",
        }
    }

    /// Cycles to the next theme preset.
    #[must_use]
    pub const fn cycle(self) -> Self {
        match self {
            Self::Auto => Self::CapyWarm,
            Self::CapyWarm => Self::Catppuccin,
            Self::Catppuccin => Self::TokyoNight,
            Self::TokyoNight => Self::CharmRose,
            Self::CharmRose => Self::Mono,
            Self::Mono => Self::Auto,
        }
    }

    /// Strict parser used by `capy config set` and `/theme <name>`.
    pub fn parse_strict(raw: &str) -> Option<Self> {
        let normalized = raw.trim().to_ascii_lowercase();
        match normalized.as_str() {
            "auto" | "default" => Some(Self::Auto),
            "capy-warm" | "capywarm" | "capy_warm" | "warm" | "capy" => Some(Self::CapyWarm),
            "catppuccin" => Some(Self::Catppuccin),
            "tokyo-night" | "tokyonight" | "tokyo_night" | "tokyo" => Some(Self::TokyoNight),
            "charm-rose" | "charmrose" | "charm_rose" | "charm" | "rose" => Some(Self::CharmRose),
            "mono" | "monochrome" => Some(Self::Mono),
            _ => None,
        }
    }
}

impl<'de> Deserialize<'de> for ThemePreset {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = Option::<String>::deserialize(deserializer).unwrap_or(None);
        Ok(raw
            .as_deref()
            .and_then(Self::parse_strict)
            .unwrap_or(Self::Auto))
    }
}

const fn default_true() -> bool {
    true
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_true(v: &bool) -> bool {
    *v
}

/// Persistent `[ui]` preferences stored in config.toml.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiConfig {
    #[serde(default)]
    pub density: UiDensity,
    #[serde(default)]
    pub theme: ThemePreset,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub splash: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            density: UiDensity::Comfortable,
            theme: ThemePreset::Auto,
            splash: true,
        }
    }
}

impl UiConfig {
    const fn is_default(&self) -> bool {
        matches!(self.density, UiDensity::Comfortable)
            && matches!(self.theme, ThemePreset::Auto)
            && self.splash
    }
}

/// Persistent user configuration stored in config.toml.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default, skip_serializing_if = "UiConfig::is_default")]
    pub ui: UiConfig,
}

/// Source that supplied the active API key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySource {
    Env,
    Config,
}

impl KeySource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Env => "env (CAPY_API_KEY)",
            Self::Config => "config.toml",
        }
    }
}

/// Resolves the config file path: `CAPY_CONFIG` -> `XDG_CONFIG_HOME/capy/config.toml` -> `~/.config/capy/config.toml`.
pub fn config_path() -> Result<PathBuf, CliError> {
    if let Some(override_path) = non_empty_env(ENV_CONFIG_PATH) {
        return Ok(PathBuf::from(override_path));
    }
    if let Some(xdg) = non_empty_env("XDG_CONFIG_HOME") {
        return Ok(PathBuf::from(xdg).join("capy").join("config.toml"));
    }
    #[cfg(windows)]
    {
        if let Some(appdata) = non_empty_env("APPDATA") {
            return Ok(PathBuf::from(appdata).join("capy").join("config.toml"));
        }
        if let Some(profile) = non_empty_env("USERPROFILE") {
            return Ok(PathBuf::from(profile)
                .join(".config")
                .join("capy")
                .join("config.toml"));
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(home) = non_empty_env("HOME") {
            return Ok(PathBuf::from(home)
                .join(".config")
                .join("capy")
                .join("config.toml"));
        }
    }
    Err(CliError::Usage(
        "unable to determine config path; set CAPY_CONFIG or XDG_CONFIG_HOME".to_owned(),
    ))
}

impl Config {
    /// Loads config from path, returning `Config::default()` when the file does not exist.
    pub fn load(path: &Path) -> Result<Self, CliError> {
        match fs::read_to_string(path) {
            Ok(raw) => toml::from_str(&raw).map_err(|err| {
                CliError::Usage(format!("invalid config file at {}: {err}", path.display()))
            }),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(CliError::Io(err)),
        }
    }

    /// Atomically writes this config to path with owner-only permissions (0600 on Unix).
    pub fn save_atomic(&self, path: &Path) -> Result<(), CliError> {
        let encoded = toml::to_string_pretty(self)
            .map_err(|err| CliError::Runtime(format!("failed to serialize config: {err}")))?;

        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;

        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config.toml");
        let tmp_name = format!(
            ".{file_name}.tmp.{}.{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        );
        let tmp_path = parent.join(tmp_name);

        let write_result = write_private_file(&tmp_path, encoded.as_bytes());
        if let Err(err) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }

        replace_file_atomically(&tmp_path, path).map_err(CliError::Io)?;

        Ok(())
    }
}

/// Replaces `dst` with `tmp` atomically on Unix, and safely via backup-and-restore
/// on Windows when `dst` already exists. Always removes `tmp` on failure.
pub fn replace_file_atomically(tmp: &Path, dst: &Path) -> std::io::Result<()> {
    #[cfg(not(windows))]
    {
        if let Err(err) = fs::rename(tmp, dst) {
            let _ = fs::remove_file(tmp);
            return Err(err);
        }
        Ok(())
    }

    #[cfg(windows)]
    {
        match fs::rename(tmp, dst) {
            Ok(()) => Ok(()),
            Err(_) if fs::symlink_metadata(dst).is_ok() => {
                if let Err(err) = replace_via_backup(tmp, dst) {
                    let _ = fs::remove_file(tmp);
                    return Err(err);
                }
                Ok(())
            }
            Err(err) => {
                let _ = fs::remove_file(tmp);
                Err(err)
            }
        }
    }
}

#[cfg(any(windows, test))]
fn replace_via_backup(tmp: &Path, dst: &Path) -> std::io::Result<()> {
    let parent = dst
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = dst.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let backup_path = parent.join(format!(
        ".{file_name}.bak.{}.{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));

    fs::rename(dst, &backup_path)?;
    match fs::rename(tmp, dst) {
        Ok(()) => {
            let _ = fs::remove_file(&backup_path);
            Ok(())
        }
        Err(err) => {
            let _ = fs::rename(&backup_path, dst);
            let _ = fs::remove_file(tmp);
            Err(err)
        }
    }
}

fn write_private_file(path: &Path, bytes: &[u8]) -> Result<(), CliError> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }

    let mut file = opts.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }

    Ok(())
}

/// Resolves the API key with precedence: `CAPY_API_KEY` -> `config.api_key`.
pub fn resolve_api_key(config: &Config) -> Result<(ApiKey, KeySource), CliError> {
    if let Some(raw) = non_empty_env(ENV_API_KEY) {
        let key = ApiKey::new(raw)?;
        return Ok((key, KeySource::Env));
    }
    if let Some(raw) = config
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let key = ApiKey::new(raw)?;
        return Ok((key, KeySource::Config));
    }
    Err(CliError::Auth(
        "not authenticated; run 'capy auth login' or set CAPY_API_KEY".to_owned(),
    ))
}

/// Resolves the API base URL with precedence: `CAPY_API_BASE_URL` -> `config.base_url` -> default.
pub fn resolve_base_url(config: &Config) -> String {
    non_empty_env(ENV_API_BASE_URL)
        .or_else(|| {
            config
                .base_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
        })
        .unwrap_or_else(|| API_BASE_URL.to_owned())
}

/// Validates that a user-supplied base URL uses http or https and includes a host.
pub fn validate_base_url(raw: &str) -> Result<String, CliError> {
    let trimmed = raw.trim();
    let parsed = Url::parse(trimmed)
        .map_err(|err| CliError::Usage(format!("invalid base_url '{trimmed}': {err}")))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(CliError::Usage(format!(
            "unsupported base_url scheme '{}' (expected http or https)",
            parsed.scheme()
        )));
    }
    if !parsed.has_host() || parsed.host_str().is_none_or(str::is_empty) {
        return Err(CliError::Usage(format!(
            "invalid base_url '{trimmed}': missing host"
        )));
    }
    Ok(trimmed.to_owned())
}

/// Extracts an owner/repo slug from a Git remote URL.
pub fn parse_github_slug(remote_url: &str) -> Option<String> {
    let trimmed = remote_url.trim().trim_end_matches('/');
    let trimmed = trimmed.strip_suffix(".git").unwrap_or(trimmed);
    if trimmed.is_empty() {
        return None;
    }

    if trimmed.contains("://") {
        let parsed = Url::parse(trimmed).ok()?;
        if !matches!(parsed.scheme(), "http" | "https" | "ssh" | "git") {
            return None;
        }
        let path = parsed.path().trim_matches('/');
        return two_segment_slug(path);
    }

    let (left, right) = trimmed.split_once(':')?;
    if left.is_empty() || left.contains('/') {
        return None;
    }
    two_segment_slug(right.trim_matches('/'))
}

fn two_segment_slug(path: &str) -> Option<String> {
    let mut parts = path.split('/').filter(|s| !s.is_empty());
    let owner = parts.next()?;
    let repo = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    Some(format!("{owner}/{repo}"))
}

fn git_origin_slug() -> Option<String> {
    let output = Command::new("git")
        .args(["remote", "get-url", "origin"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let url = String::from_utf8(output.stdout).ok()?;
    parse_github_slug(&url)
}

/// Resolves an explicit project selector (code or id).
pub async fn resolve_project_explicit(
    client: &CapyClient,
    selector: &str,
) -> Result<Project, CliError> {
    let selector = selector.trim();
    if selector.is_empty() {
        return Err(CliError::Usage(
            "project selector cannot be empty".to_owned(),
        ));
    }
    let projects = client.list_projects().await?;
    if let Some(found) = match_unique_project(&projects, selector)? {
        return Ok(found);
    }
    if selector.starts_with("project_") {
        return client.get_project(selector).await.map_err(CliError::from);
    }
    Err(CliError::NotFound(format!(
        "project '{selector}' not found"
    )))
}

/// Resolves an optional project filter for read commands (`--project` -> `CAPY_PROJECT`).
pub async fn resolve_project_for_read(
    client: &CapyClient,
    cli_project: Option<&str>,
) -> Result<Option<Project>, CliError> {
    if let Some(selector) = cli_project {
        return resolve_project_explicit(client, selector).await.map(Some);
    }
    if let Some(selector) = non_empty_env(ENV_PROJECT) {
        return resolve_project_explicit(client, &selector).await.map(Some);
    }
    Ok(None)
}

/// Resolves a required project for write commands:
/// `--project` -> `CAPY_PROJECT` -> unambiguous git remote get-url origin -> `config.default_project`.
pub async fn resolve_project_for_write(
    client: &CapyClient,
    cli_project: Option<&str>,
    config: &Config,
) -> Result<Project, CliError> {
    if let Some(selector) = cli_project {
        return resolve_project_explicit(client, selector).await;
    }
    if let Some(selector) = non_empty_env(ENV_PROJECT) {
        return resolve_project_explicit(client, &selector).await;
    }

    if let Some(slug) = git_origin_slug() {
        let projects = client.list_projects().await?;
        let matches: Vec<&Project> = projects
            .iter()
            .filter(|p| {
                p.repos
                    .iter()
                    .any(|r| r.repo_full_name.eq_ignore_ascii_case(&slug))
            })
            .collect();
        match matches.as_slice() {
            [only] => return Ok((*only).clone()),
            [] => {}
            many => {
                let codes: Vec<&str> = many.iter().map(|p| p.code.as_str()).collect();
                return Err(CliError::Usage(format!(
                    "git remote '{slug}' matches multiple Capy projects ({}); pass --project <CODE|ID>",
                    codes.join(", ")
                )));
            }
        }
    }

    if let Some(default_sel) = config
        .default_project
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return resolve_project_explicit(client, default_sel).await;
    }

    Err(CliError::Usage(
        "no project specified; pass --project <CODE|ID>, set CAPY_PROJECT, or run 'capy config set default_project <CODE>'".to_owned(),
    ))
}

fn match_unique_project(projects: &[Project], selector: &str) -> Result<Option<Project>, CliError> {
    if let Some(exact_id) = projects.iter().find(|p| p.id == selector) {
        return Ok(Some(exact_id.clone()));
    }
    let exact_code: Vec<&Project> = projects.iter().filter(|p| p.code == selector).collect();
    if exact_code.len() == 1 {
        return Ok(Some(exact_code[0].clone()));
    }
    if exact_code.len() > 1 {
        return Err(CliError::Usage(format!(
            "ambiguous project code '{selector}' matches multiple projects"
        )));
    }
    let ci_code: Vec<&Project> = projects
        .iter()
        .filter(|p| p.code.eq_ignore_ascii_case(selector))
        .collect();
    match ci_code.as_slice() {
        [only] => Ok(Some((*only).clone())),
        [] => Ok(None),
        many => {
            let codes: Vec<&str> = many.iter().map(|p| p.code.as_str()).collect();
            Err(CliError::Usage(format!(
                "ambiguous project selector '{selector}' matches multiple projects ({})",
                codes.join(", ")
            )))
        }
    }
}

pub(crate) fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_remote_urls() {
        assert_eq!(
            parse_github_slug("https://github.com/labcoder/capy-ai.git").as_deref(),
            Some("labcoder/capy-ai")
        );
        assert_eq!(
            parse_github_slug("https://github.com/labcoder/capy-ai").as_deref(),
            Some("labcoder/capy-ai")
        );
        assert_eq!(
            parse_github_slug("https://user@github.com/labcoder/capy-ai.git/").as_deref(),
            Some("labcoder/capy-ai")
        );
        assert_eq!(
            parse_github_slug("ssh://git@github.com/labcoder/capy-ai.git").as_deref(),
            Some("labcoder/capy-ai")
        );
        assert_eq!(
            parse_github_slug("git@github.com:labcoder/capy-ai.git").as_deref(),
            Some("labcoder/capy-ai")
        );
        assert_eq!(
            parse_github_slug("git@github.com:labcoder/capy-ai").as_deref(),
            Some("labcoder/capy-ai")
        );
        assert_eq!(parse_github_slug("file:///tmp/local-repo"), None);
        assert_eq!(parse_github_slug(""), None);
    }

    #[test]
    fn atomic_save_and_load_round_trip() {
        let dir = std::env::temp_dir().join(format!("capy-cfg-test-{}", uuid::Uuid::new_v4()));
        let path = dir.join("nested").join("config.toml");

        let cfg = Config {
            api_key: Some("capy_secret_value".to_owned()),
            default_project: Some("REXC".to_owned()),
            base_url: None,
            ui: UiConfig::default(),
        };
        cfg.save_atomic(&path).expect("atomic save");
        let loaded = Config::load(&path).expect("load saved");
        assert_eq!(loaded, cfg);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Overwriting an existing config must succeed across Unix and Windows.
        let updated = Config {
            api_key: Some("capy_secret_rotated".to_owned()),
            default_project: Some("SBX".to_owned()),
            base_url: Some("https://staging.capy.ai/api/v1".to_owned()),
            ui: UiConfig {
                density: UiDensity::Compact,
                ..UiConfig::default()
            },
        };
        updated.save_atomic(&path).expect("atomic overwrite");
        let reloaded = Config::load(&path).expect("load overwritten");
        assert_eq!(reloaded, updated);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_file_atomically_overwrites_and_restores_backup_on_failure() {
        let dir = std::env::temp_dir().join(format!("capy-replace-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        let dst = dir.join("target.toml");
        fs::write(&dst, b"original-content").expect("write dst");

        let tmp1 = dir.join(".target.toml.tmp.1");
        fs::write(&tmp1, b"replaced-via-atomic").expect("write tmp1");
        replace_file_atomically(&tmp1, &dst).expect("replace_file_atomically");
        assert_eq!(fs::read(&dst).expect("read dst"), b"replaced-via-atomic");
        assert!(!tmp1.exists());

        let tmp2 = dir.join(".target.toml.tmp.2");
        fs::write(&tmp2, b"replaced-via-backup").expect("write tmp2");
        replace_via_backup(&tmp2, &dst).expect("replace_via_backup");
        assert_eq!(fs::read(&dst).expect("read dst"), b"replaced-via-backup");
        assert!(!tmp2.exists());

        // Missing tmp must restore original dst from backup cleanly.
        let missing_tmp = dir.join(".target.toml.tmp.missing");
        assert!(replace_via_backup(&missing_tmp, &dst).is_err());
        assert_eq!(
            fs::read(&dst).expect("dst restored after failure"),
            b"replaced-via-backup"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ui_density_persists_and_falls_back_leniently() {
        let compact: Config = toml::from_str(
            r#"[ui]
density = "compact"
"#,
        )
        .expect("parse");
        assert_eq!(compact.ui.density, UiDensity::Compact);

        let comfortable: Config = toml::from_str(
            r#"[ui]
density = "COMFORTABLE"
"#,
        )
        .expect("parse");
        assert_eq!(comfortable.ui.density, UiDensity::Comfortable);

        let unknown: Config = toml::from_str(
            r#"[ui]
density = "ultra-wide"
"#,
        )
        .expect("parse");
        assert_eq!(unknown.ui.density, UiDensity::Comfortable);

        let omitted: Config = toml::from_str(
            r#"default_project = "REXC"
"#,
        )
        .expect("parse");
        assert_eq!(omitted.ui.density, UiDensity::Comfortable);
        assert_eq!(omitted.ui.theme, ThemePreset::Auto);
        assert!(omitted.ui.splash);

        let unknown_theme: Config = toml::from_str(
            r#"[ui]
theme = "neon-future"
"#,
        )
        .expect("lenient theme parse");
        assert_eq!(unknown_theme.ui.theme, ThemePreset::Auto);
    }

    #[test]
    fn theme_preset_cycles_and_splash_env_precedence_works() {
        let mut preset = ThemePreset::Auto;
        let mut visited = vec![preset];
        for _ in 0..ThemePreset::ALL.len() {
            preset = preset.cycle();
            visited.push(preset);
        }
        assert_eq!(visited.first(), visited.last());
        assert_eq!(
            ThemePreset::parse_strict("capy-warm"),
            Some(ThemePreset::CapyWarm)
        );
        assert_eq!(
            ThemePreset::parse_strict("tokyo-night"),
            Some(ThemePreset::TokyoNight)
        );
        assert_eq!(
            ThemePreset::parse_strict("charm-rose"),
            Some(ThemePreset::CharmRose)
        );
        assert_eq!(ThemePreset::parse_strict("invalid"), None);

        assert!(resolve_splash_with_env(false, true, true, |_| None));
        assert!(!resolve_splash_with_env(true, true, true, |_| None));
        assert!(!resolve_splash_with_env(false, false, true, |_| None));
        assert!(!resolve_splash_with_env(false, true, false, |_| None));
        assert!(!resolve_splash_with_env(false, true, true, |k| {
            (k == ENV_NO_SPLASH).then(|| "1".to_owned())
        }));
    }
}
