//! Rex terminal integration: path resolution, bundled `capy.lua`, and safe installer.

pub mod installer;
pub mod lua;

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::exit::CliError;

/// Environment variable pointing to Rex's configuration file (e.g. `~/.config/rex/init.lua`).
pub const ENV_REX_CONFIG: &str = "REX_CONFIG";

/// How the Rex configuration directory was resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RexPathSource {
    CliFlag,
    RexConfigEnv,
    XdgConfigHome,
    DefaultHome,
}

impl RexPathSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CliFlag => "--path",
            Self::RexConfigEnv => "REX_CONFIG",
            Self::XdgConfigHome => "XDG_CONFIG_HOME",
            Self::DefaultHome => "default",
        }
    }
}

/// Resolved filesystem targets for Rex Lua configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RexPaths {
    pub config_dir: PathBuf,
    pub capy_lua: PathBuf,
    pub init_lua: PathBuf,
    pub source: RexPathSource,
}

impl RexPaths {
    /// Resolves Rex config paths using precedence:
    /// `--path <DIR>` -> parent dir of `$REX_CONFIG` -> `$XDG_CONFIG_HOME/rex` -> `~/.config/rex` (Unix) / `%APPDATA%\rex` (Windows).
    pub fn resolve(path_override: Option<&Path>) -> Result<Self, CliError> {
        Self::resolve_with_env(path_override, |key| std::env::var(key).ok())
    }

    /// Pure path resolver parameterized over environment lookup for unit testing.
    pub fn resolve_with_env<F>(path_override: Option<&Path>, mut env: F) -> Result<Self, CliError>
    where
        F: FnMut(&str) -> Option<String>,
    {
        if let Some(dir) = path_override {
            if dir.as_os_str().is_empty() {
                return Err(CliError::Usage("--path cannot be empty".to_owned()));
            }
            return Ok(Self {
                config_dir: dir.to_path_buf(),
                capy_lua: dir.join("capy.lua"),
                init_lua: dir.join("init.lua"),
                source: RexPathSource::CliFlag,
            });
        }

        if let Some(rex_cfg) = non_empty(&mut env, ENV_REX_CONFIG) {
            let cfg_path = PathBuf::from(&rex_cfg);
            let (config_dir, init_lua) = if rex_cfg.ends_with('/') || rex_cfg.ends_with('\\') {
                let dir = cfg_path.clone();
                let init = dir.join("init.lua");
                (dir, init)
            } else {
                let dir = cfg_path
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
                (dir, cfg_path)
            };
            return Ok(Self {
                capy_lua: config_dir.join("capy.lua"),
                config_dir,
                init_lua,
                source: RexPathSource::RexConfigEnv,
            });
        }

        if let Some(xdg) = non_empty(&mut env, "XDG_CONFIG_HOME") {
            let config_dir = PathBuf::from(xdg).join("rex");
            return Ok(Self {
                capy_lua: config_dir.join("capy.lua"),
                init_lua: config_dir.join("init.lua"),
                config_dir,
                source: RexPathSource::XdgConfigHome,
            });
        }

        #[cfg(windows)]
        {
            if let Some(appdata) = non_empty(&mut env, "APPDATA") {
                let config_dir = PathBuf::from(appdata).join("rex");
                return Ok(Self {
                    capy_lua: config_dir.join("capy.lua"),
                    init_lua: config_dir.join("init.lua"),
                    config_dir,
                    source: RexPathSource::DefaultHome,
                });
            }
            if let Some(profile) = non_empty(&mut env, "USERPROFILE") {
                let config_dir = PathBuf::from(profile).join(".config").join("rex");
                return Ok(Self {
                    capy_lua: config_dir.join("capy.lua"),
                    init_lua: config_dir.join("init.lua"),
                    config_dir,
                    source: RexPathSource::DefaultHome,
                });
            }
        }

        #[cfg(not(windows))]
        {
            if let Some(home) = non_empty(&mut env, "HOME") {
                let config_dir = PathBuf::from(home).join(".config").join("rex");
                return Ok(Self {
                    capy_lua: config_dir.join("capy.lua"),
                    init_lua: config_dir.join("init.lua"),
                    config_dir,
                    source: RexPathSource::DefaultHome,
                });
            }
        }

        Err(CliError::Usage(
            "unable to determine Rex config directory; pass --path <DIR> or set REX_CONFIG / XDG_CONFIG_HOME"
                .to_owned(),
        ))
    }
}

fn non_empty<F>(env: &mut F, key: &str) -> Option<String>
where
    F: FnMut(&str) -> Option<String>,
{
    env(key).filter(|val| !val.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[test]
    fn resolves_path_precedence() {
        let env_map = HashMap::from([
            ("REX_CONFIG", "/custom/rex/my-init.lua"),
            ("XDG_CONFIG_HOME", "/xdg/config"),
            ("HOME", "/home/alice"),
        ]);
        let lookup = |k: &str| env_map.get(k).map(|v| (*v).to_owned());

        let cli = RexPaths::resolve_with_env(Some(Path::new("/override/rex")), lookup).unwrap();
        assert_eq!(cli.config_dir, PathBuf::from("/override/rex"));
        assert_eq!(cli.init_lua, PathBuf::from("/override/rex/init.lua"));
        assert_eq!(cli.source, RexPathSource::CliFlag);

        let rex_env = RexPaths::resolve_with_env(None, lookup).unwrap();
        assert_eq!(rex_env.config_dir, PathBuf::from("/custom/rex"));
        assert_eq!(rex_env.capy_lua, PathBuf::from("/custom/rex/capy.lua"));
        assert_eq!(rex_env.init_lua, PathBuf::from("/custom/rex/my-init.lua"));
        assert_eq!(rex_env.source, RexPathSource::RexConfigEnv);

        let xdg_only = |k: &str| match k {
            "XDG_CONFIG_HOME" => Some("/xdg/config".to_owned()),
            "HOME" => Some("/home/alice".to_owned()),
            _ => None,
        };
        let xdg = RexPaths::resolve_with_env(None, xdg_only).unwrap();
        assert_eq!(xdg.config_dir, PathBuf::from("/xdg/config/rex"));
        assert_eq!(xdg.source, RexPathSource::XdgConfigHome);

        #[cfg(not(windows))]
        {
            let home_only = |k: &str| (k == "HOME").then(|| "/home/alice".to_owned());
            let def = RexPaths::resolve_with_env(None, home_only).unwrap();
            assert_eq!(def.config_dir, PathBuf::from("/home/alice/.config/rex"));
            assert_eq!(def.source, RexPathSource::DefaultHome);
        }
    }
}
