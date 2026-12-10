//! Atomic, idempotent installer, uninstaller, and status inspector for Rex Lua integration.

use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, IsTerminal as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;

use crate::cmd::doctor::find_executable_in_path;
use crate::exit::CliError;
use crate::rex::RexPaths;
use crate::rex::lua::{BUNDLED_VERSION, CapyLuaStatus, generate_capy_lua, inspect_capy_lua};

/// Start marker for the managed block in Rex's `init.lua`.
pub const INIT_BLOCK_START: &str = "-- >>> capy-ai (managed by `capy rex install`) >>>";
/// Managed setup call placed inside `init.lua`.
pub const INIT_BLOCK_BODY: &str = r#"require("capy").setup()"#;
/// End marker for the managed block in Rex's `init.lua`.
pub const INIT_BLOCK_END: &str = "-- <<< capy-ai <<<";

/// Returns the bare 3-line managed block (no pinned `capy_bin`).
pub fn managed_init_block() -> String {
    managed_init_block_for(None)
}

/// Returns the 3-line managed block, pinning the resolved `capy` binary path when known so
/// Rex Servers hosted under minimal-`PATH` supervisors (e.g. macOS `launchd`) still find it.
pub fn managed_init_block_for(capy_bin: Option<&Path>) -> String {
    let body = match capy_bin {
        None => INIT_BLOCK_BODY.to_owned(),
        Some(bin) => format!(
            "require(\"capy\").setup({{ capy_bin = \"{}\" }})",
            lua_escape(&bin.display().to_string())
        ),
    };
    format!("{INIT_BLOCK_START}\n{body}\n{INIT_BLOCK_END}")
}

/// Resolves the `capy` binary to pin into `init.lua`: prefers the one on `PATH` (stable
/// symlink paths like `/opt/homebrew/bin/capy` survive upgrades), falling back to the
/// running executable only when its file stem is `capy` (never a test-harness binary).
pub fn resolve_capy_bin() -> Option<PathBuf> {
    if let Some(found) = find_executable_in_path("capy") {
        return Some(found);
    }
    let exe = std::env::current_exe().ok()?;
    let stem = exe.file_stem()?.to_str()?;
    if stem.eq_ignore_ascii_case("capy") {
        Some(exe)
    } else {
        None
    }
}

/// Escapes a path for a Lua double-quoted string.
fn lua_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(ch),
        }
    }
    out
}

/// Options controlling `capy rex install`.
#[derive(Debug, Clone, Copy, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct InstallOptions {
    pub yes: bool,
    pub force: bool,
    pub dry_run: bool,
}

/// Options controlling `capy rex uninstall`.
#[derive(Debug, Clone, Copy, Default)]
pub struct UninstallOptions {
    pub yes: bool,
    pub force: bool,
    pub dry_run: bool,
}

/// Planned or applied action for a single file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileAction {
    Created,
    Updated,
    Removed,
    Unchanged,
    Missing,
}

impl FileAction {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Updated => "updated",
            Self::Removed => "removed",
            Self::Unchanged => "unchanged",
            Self::Missing => "missing",
        }
    }
}

/// Outcome of attempting `rex config reload`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReloadOutcome {
    pub attempted: bool,
    pub succeeded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Result returned by `install`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallReport {
    pub config_dir: String,
    pub capy_lua_path: String,
    pub init_lua_path: String,
    pub capy_lua_action: FileAction,
    pub init_lua_action: FileAction,
    pub dry_run: bool,
    pub aborted: bool,
    pub reload: ReloadOutcome,
}

/// Result returned by `uninstall`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallReport {
    pub config_dir: String,
    pub capy_lua_path: String,
    pub init_lua_path: String,
    pub capy_lua_action: FileAction,
    pub init_lua_action: FileAction,
    pub dry_run: bool,
    pub aborted: bool,
    pub reload: ReloadOutcome,
}

/// Diagnostic snapshot returned by `status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)]
pub struct RexStatusReport {
    pub config_dir: String,
    pub path_source: String,
    pub capy_lua_path: String,
    pub capy_lua_state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capy_lua_version: Option<String>,
    pub bundled_version: String,
    pub init_lua_path: String,
    pub init_lua_exists: bool,
    pub init_lua_has_managed_block: bool,
    pub init_lua_symlink: bool,
    pub rex_on_path: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rex_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminfo_summary: Option<String>,
}

/// Installs or updates `capy.lua` and the idempotent managed block in `init.lua`.
pub fn install(paths: &RexPaths, opts: InstallOptions) -> Result<InstallReport, CliError> {
    let stdin = io::stdin();
    let is_tty = stdin.is_terminal();
    let mut lock = stdin.lock();
    install_with_io(
        paths,
        opts,
        resolve_capy_bin().as_deref(),
        is_tty,
        &mut lock,
    )
}

/// Pure-I/O entry point for testing TTY/non-TTY confirmation flows.
pub fn install_with_io<R: BufRead>(
    paths: &RexPaths,
    opts: InstallOptions,
    capy_bin: Option<&Path>,
    is_tty: bool,
    reader: &mut R,
) -> Result<InstallReport, CliError> {
    let capy_exists = ensure_regular_or_missing(&paths.capy_lua)?;
    let init_exists = ensure_regular_or_missing(&paths.init_lua)?;

    let desired_capy = generate_capy_lua();
    let capy_action = if capy_exists {
        let existing = fs::read_to_string(&paths.capy_lua)?;
        match inspect_capy_lua(&existing) {
            CapyLuaStatus::Installed { .. } => FileAction::Unchanged,
            CapyLuaStatus::Outdated { .. } => FileAction::Updated,
            CapyLuaStatus::Modified => {
                if opts.force {
                    FileAction::Updated
                } else {
                    return Err(CliError::Runtime(format!(
                        "{} has local modifications; pass --force to overwrite",
                        paths.capy_lua.display()
                    )));
                }
            }
            CapyLuaStatus::NotInstalled | CapyLuaStatus::Symlink => FileAction::Created,
        }
    } else {
        FileAction::Created
    };

    let init_existing = if init_exists {
        Some(fs::read_to_string(&paths.init_lua)?)
    } else {
        None
    };
    let managed_block = managed_init_block_for(capy_bin);
    let (new_init, init_action) = upsert_managed_block(init_existing.as_deref(), capy_bin)?;

    let mut report = InstallReport {
        config_dir: paths.config_dir.display().to_string(),
        capy_lua_path: paths.capy_lua.display().to_string(),
        init_lua_path: paths.init_lua.display().to_string(),
        capy_lua_action: capy_action,
        init_lua_action: init_action,
        dry_run: opts.dry_run,
        aborted: false,
        reload: ReloadOutcome {
            attempted: false,
            succeeded: false,
            note: None,
        },
    };

    let any_changes = capy_action != FileAction::Unchanged || init_action != FileAction::Unchanged;

    if opts.dry_run {
        return Ok(report);
    }

    if any_changes && !opts.yes {
        let confirmed = prompt_confirm_install(
            paths,
            capy_action,
            init_action,
            &managed_block,
            is_tty,
            reader,
        )?;
        if !confirmed {
            report.aborted = true;
            return Ok(report);
        }
    }

    if matches!(capy_action, FileAction::Created | FileAction::Updated) {
        write_atomic(&paths.capy_lua, desired_capy.as_bytes())?;
    }
    if matches!(init_action, FileAction::Created | FileAction::Updated) {
        write_atomic(&paths.init_lua, new_init.as_bytes())?;
    }

    if any_changes {
        report.reload = try_reload_rex();
    }

    Ok(report)
}

/// Removes managed `capy.lua` and strips only the managed block from `init.lua`.
pub fn uninstall(paths: &RexPaths, opts: UninstallOptions) -> Result<UninstallReport, CliError> {
    let stdin = io::stdin();
    let is_tty = stdin.is_terminal();
    let mut lock = stdin.lock();
    uninstall_with_io(paths, opts, is_tty, &mut lock)
}

/// Pure-I/O entry point for testing uninstall confirmation and edge cases.
pub fn uninstall_with_io<R: BufRead>(
    paths: &RexPaths,
    opts: UninstallOptions,
    is_tty: bool,
    reader: &mut R,
) -> Result<UninstallReport, CliError> {
    let capy_exists = ensure_regular_or_missing(&paths.capy_lua)?;
    let init_exists = ensure_regular_or_missing(&paths.init_lua)?;

    let capy_action = if capy_exists {
        let existing = fs::read_to_string(&paths.capy_lua)?;
        match inspect_capy_lua(&existing) {
            CapyLuaStatus::Modified if !opts.force => {
                return Err(CliError::Runtime(format!(
                    "{} has local modifications; pass --force to remove it anyway",
                    paths.capy_lua.display()
                )));
            }
            _ => FileAction::Removed,
        }
    } else {
        FileAction::Missing
    };

    let (init_updated, init_action) = if init_exists {
        let existing = fs::read_to_string(&paths.init_lua)?;
        match remove_managed_block(&existing)? {
            Some(stripped) => (Some(stripped), FileAction::Updated),
            None => (None, FileAction::Unchanged),
        }
    } else {
        (None, FileAction::Missing)
    };

    let mut report = UninstallReport {
        config_dir: paths.config_dir.display().to_string(),
        capy_lua_path: paths.capy_lua.display().to_string(),
        init_lua_path: paths.init_lua.display().to_string(),
        capy_lua_action: capy_action,
        init_lua_action: init_action,
        dry_run: opts.dry_run,
        aborted: false,
        reload: ReloadOutcome {
            attempted: false,
            succeeded: false,
            note: None,
        },
    };

    let any_changes = capy_action == FileAction::Removed || init_action == FileAction::Updated;

    if opts.dry_run {
        return Ok(report);
    }

    if any_changes && !opts.yes {
        let confirmed = prompt_confirm_uninstall(paths, capy_action, init_action, is_tty, reader)?;
        if !confirmed {
            report.aborted = true;
            return Ok(report);
        }
    }

    if capy_action == FileAction::Removed {
        fs::remove_file(&paths.capy_lua)?;
    }
    if let Some(stripped) = init_updated {
        write_atomic(&paths.init_lua, stripped.as_bytes())?;
    }

    if any_changes {
        report.reload = try_reload_rex();
    }

    Ok(report)
}

/// Inspects current Rex integration state without mutating disk.
pub fn status(paths: &RexPaths) -> Result<RexStatusReport, CliError> {
    let capy_status = match fs::symlink_metadata(&paths.capy_lua) {
        Ok(meta) if meta.file_type().is_symlink() => CapyLuaStatus::Symlink,
        Ok(meta) if meta.is_file() => {
            let content = fs::read_to_string(&paths.capy_lua)?;
            inspect_capy_lua(&content)
        }
        Ok(_) => CapyLuaStatus::Modified,
        Err(err) if err.kind() == io::ErrorKind::NotFound => CapyLuaStatus::NotInstalled,
        Err(err) => return Err(CliError::Io(err)),
    };

    let (init_lua_exists, init_lua_symlink, init_lua_has_managed_block) =
        match fs::symlink_metadata(&paths.init_lua) {
            Ok(meta) if meta.file_type().is_symlink() => (true, true, false),
            Ok(meta) if meta.is_file() => {
                let content = fs::read_to_string(&paths.init_lua)?;
                (true, false, has_managed_block(&content))
            }
            Ok(_) => (true, false, false),
            Err(err) if err.kind() == io::ErrorKind::NotFound => (false, false, false),
            Err(err) => return Err(CliError::Io(err)),
        };

    let rex_bin = find_executable_in_path("rex");
    let terminfo_summary = rex_bin.as_deref().and_then(query_terminfo_summary);

    Ok(RexStatusReport {
        config_dir: paths.config_dir.display().to_string(),
        path_source: paths.source.as_str().to_owned(),
        capy_lua_path: paths.capy_lua.display().to_string(),
        capy_lua_state: capy_status.label().to_owned(),
        capy_lua_version: capy_status.version().map(ToOwned::to_owned),
        bundled_version: BUNDLED_VERSION.to_owned(),
        init_lua_path: paths.init_lua.display().to_string(),
        init_lua_exists,
        init_lua_has_managed_block,
        init_lua_symlink,
        rex_on_path: rex_bin.is_some(),
        rex_path: rex_bin.map(|p| p.display().to_string()),
        terminfo_summary,
    })
}

/// Returns `true` if `init_content` contains a well-formed managed block.
pub fn has_managed_block(init_content: &str) -> bool {
    matches!(find_managed_block_span(init_content), Ok(Some(_)))
}

/// Inserts or updates the managed block inside `init.lua` without disturbing user lines.
pub fn upsert_managed_block(
    existing: Option<&str>,
    capy_bin: Option<&Path>,
) -> Result<(String, FileAction), CliError> {
    let block = managed_init_block_for(capy_bin);
    let Some(content) = existing else {
        return Ok((format!("{block}\n"), FileAction::Created));
    };

    if let Some((start, end_no_nl, _end_with_nl)) = find_managed_block_span(content)? {
        if content[start..end_no_nl] == block {
            return Ok((content.to_owned(), FileAction::Unchanged));
        }
        let mut updated = String::with_capacity(content.len() + block.len());
        updated.push_str(&content[..start]);
        updated.push_str(&block);
        updated.push_str(&content[end_no_nl..]);
        return Ok((updated, FileAction::Updated));
    }

    let mut out = String::with_capacity(content.len() + block.len() + 2);
    out.push_str(content);
    if !content.is_empty() && !content.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&block);
    out.push('\n');
    Ok((out, FileAction::Updated))
}

/// Strips ONLY the managed block from `init.lua`, returning `None` if no block exists.
pub fn remove_managed_block(existing: &str) -> Result<Option<String>, CliError> {
    let Some((start, _end_no_nl, end_with_nl)) = find_managed_block_span(existing)? else {
        return Ok(None);
    };
    let mut stripped = String::with_capacity(existing.len());
    stripped.push_str(&existing[..start]);
    stripped.push_str(&existing[end_with_nl..]);
    Ok(Some(stripped))
}

/// Finds byte offsets `(start_of_begin_line, end_of_end_line_no_nl, end_of_end_line_with_nl)`.
fn find_managed_block_span(content: &str) -> Result<Option<(usize, usize, usize)>, CliError> {
    let mut offset = 0usize;
    let mut begin_start: Option<usize> = None;
    let mut end_span: Option<(usize, usize)> = None;

    for raw_line in content.split_inclusive('\n') {
        let line = raw_line.trim_end_matches(['\r', '\n']);
        if line == INIT_BLOCK_START {
            if begin_start.is_some() {
                return Err(CliError::Runtime(
                    "duplicate capy-ai managed block start marker in init.lua".to_owned(),
                ));
            }
            begin_start = Some(offset);
        } else if line == INIT_BLOCK_END {
            if begin_start.is_none() || end_span.is_some() {
                return Err(CliError::Runtime(
                    "unmatched capy-ai managed block end marker in init.lua".to_owned(),
                ));
            }
            let no_nl = offset + line.len();
            let with_nl = offset + raw_line.len();
            end_span = Some((no_nl, with_nl));
        }
        offset += raw_line.len();
    }

    match (begin_start, end_span) {
        (None, None) => Ok(None),
        (Some(start), Some((no_nl, with_nl))) => Ok(Some((start, no_nl, with_nl))),
        (Some(_), None) => Err(CliError::Runtime(
            "unclosed capy-ai managed block start marker in init.lua".to_owned(),
        )),
        (None, Some(_)) => Err(CliError::Runtime(
            "unmatched capy-ai managed block end marker in init.lua".to_owned(),
        )),
    }
}

fn ensure_regular_or_missing(path: &Path) -> Result<bool, CliError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(CliError::Runtime(format!(
                    "refusing to modify symlink at {}",
                    path.display()
                )));
            }
            if !meta.is_file() {
                return Err(CliError::Runtime(format!(
                    "expected a regular file at {}",
                    path.display()
                )));
            }
            Ok(true)
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(CliError::Io(err)),
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), CliError> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    #[cfg(unix)]
    let existing_mode = {
        use std::os::unix::fs::PermissionsExt as _;
        fs::metadata(path)
            .ok()
            .map(|m| m.permissions().mode() & 0o777)
    };

    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("rex");
    let tmp_name = format!(
        ".{file_name}.tmp.{}.{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    );
    let tmp_path = parent.join(tmp_name);

    let write_res = (|| -> Result<(), CliError> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(existing_mode.unwrap_or(0o644));
        }
        let mut file = opts.open(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        #[cfg(unix)]
        if let Some(mode) = existing_mode {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&tmp_path, fs::Permissions::from_mode(mode))?;
        }
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    crate::config::replace_file_atomically(&tmp_path, path).map_err(CliError::Io)?;

    Ok(())
}

fn prompt_confirm_install<R: BufRead>(
    paths: &RexPaths,
    capy_action: FileAction,
    init_action: FileAction,
    managed_block: &str,
    is_tty: bool,
    reader: &mut R,
) -> Result<bool, CliError> {
    if !is_tty {
        return Err(CliError::Usage(
            "refusing interactive confirmation in non-TTY mode; pass --yes to apply or --print to inspect capy.lua"
                .to_owned(),
        ));
    }

    let stderr = io::stderr();
    let mut err_lock = stderr.lock();
    writeln!(
        err_lock,
        "Rex config directory: {}",
        paths.config_dir.display()
    )?;
    writeln!(
        err_lock,
        "  capy.lua ({}): {}",
        capy_action.as_str(),
        paths.capy_lua.display()
    )?;
    if init_action != FileAction::Unchanged {
        writeln!(
            err_lock,
            "  init.lua ({}): {} (adds the 3-line block below):",
            init_action.as_str(),
            paths.init_lua.display()
        )?;
        for line in managed_block.lines() {
            writeln!(err_lock, "    {line}")?;
        }
    }
    write!(err_lock, "Proceed? [Y/n] ")?;
    err_lock.flush()?;

    read_yes_no(reader)
}

fn prompt_confirm_uninstall<R: BufRead>(
    paths: &RexPaths,
    capy_action: FileAction,
    init_action: FileAction,
    is_tty: bool,
    reader: &mut R,
) -> Result<bool, CliError> {
    if !is_tty {
        return Err(CliError::Usage(
            "refusing interactive confirmation in non-TTY mode; pass --yes to uninstall".to_owned(),
        ));
    }

    let stderr = io::stderr();
    let mut err_lock = stderr.lock();
    writeln!(
        err_lock,
        "Rex config directory: {}",
        paths.config_dir.display()
    )?;
    if capy_action == FileAction::Removed {
        writeln!(err_lock, "  remove: {}", paths.capy_lua.display())?;
    }
    if init_action == FileAction::Updated {
        writeln!(
            err_lock,
            "  strip capy-ai managed block from: {}",
            paths.init_lua.display()
        )?;
    }
    write!(err_lock, "Proceed? [Y/n] ")?;
    err_lock.flush()?;

    read_yes_no(reader)
}

fn read_yes_no<R: BufRead>(reader: &mut R) -> Result<bool, CliError> {
    let mut line = String::new();
    let read = reader.read_line(&mut line)?;
    if read == 0 {
        return Ok(false);
    }
    let trimmed = line.trim();
    Ok(trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("y")
        || trimmed.eq_ignore_ascii_case("yes"))
}

fn try_reload_rex() -> ReloadOutcome {
    let Some(rex_bin) = find_executable_in_path("rex") else {
        return ReloadOutcome {
            attempted: false,
            succeeded: false,
            note: Some(
                "rex not found on PATH; init.lua lives on the Rex Server — copy capy.lua there (or run 'capy rex install --print') and run 'rex config reload' on that machine"
                    .to_owned(),
            ),
        };
    };

    match Command::new(&rex_bin).args(["config", "reload"]).output() {
        Ok(out) if out.status.success() => ReloadOutcome {
            attempted: true,
            succeeded: true,
            note: Some("reloaded Rex server config via 'rex config reload'".to_owned()),
        },
        Ok(out) => {
            let detail = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            let reason = if detail.is_empty() {
                format!("exit status {}", out.status)
            } else {
                detail
            };
            ReloadOutcome {
                attempted: true,
                succeeded: false,
                note: Some(format!(
                    "rex config reload did not succeed ({reason}); run 'rex config reload' on the Rex Server host when running"
                )),
            }
        }
        Err(err) => ReloadOutcome {
            attempted: true,
            succeeded: false,
            note: Some(format!(
                "failed to run rex config reload ({err}); run 'rex config reload' manually on the Rex Server host"
            )),
        },
    }
}

fn query_terminfo_summary(rex_bin: &Path) -> Option<String> {
    let out = Command::new(rex_bin)
        .args(["terminfo", "status", "--json"])
        .output()
        .ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let trimmed = stdout.trim();
    if !trimmed.is_empty()
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed)
    {
        if let Some(term) = val.get("term").and_then(serde_json::Value::as_str) {
            return Some(format!("term={term}"));
        }
        if let Some(status) = val.get("status").and_then(serde_json::Value::as_str) {
            return Some(status.to_owned());
        }
        return Some(trimmed.lines().next().unwrap_or(trimmed).to_owned());
    }

    let plain = Command::new(rex_bin)
        .args(["terminfo", "status"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&plain.stdout);
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(ToOwned::to_owned)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn managed_block_round_trip_preserves_surrounding_lines() {
        let initial = "-- top comment\nrex.bind(\"cmd+d\", \"pane.split\")\n";
        let (installed, action1) = upsert_managed_block(Some(initial), None).unwrap();
        assert_eq!(action1, FileAction::Updated);
        assert!(has_managed_block(&installed));

        let (reinstalled, action2) = upsert_managed_block(Some(&installed), None).unwrap();
        assert_eq!(action2, FileAction::Unchanged);
        assert_eq!(reinstalled, installed);

        let with_bottom = format!(
            "{installed}-- bottom comment
"
        );
        let (reinstalled2, action3) = upsert_managed_block(Some(&with_bottom), None).unwrap();
        assert_eq!(action3, FileAction::Unchanged);
        assert_eq!(reinstalled2, with_bottom);

        let stripped = remove_managed_block(&with_bottom).unwrap().unwrap();
        assert_eq!(
            stripped,
            "-- top comment\nrex.bind(\"cmd+d\", \"pane.split\")\n-- bottom comment\n"
        );
    }

    #[test]
    fn managed_block_pins_capy_bin_with_lua_escaping() {
        assert_eq!(
            managed_init_block_for(Some(Path::new("/opt/homebrew/bin/capy"))),
            "-- >>> capy-ai (managed by `capy rex install`) >>>\nrequire(\"capy\").setup({ capy_bin = \"/opt/homebrew/bin/capy\" })\n-- <<< capy-ai <<<"
        );
        assert_eq!(
            managed_init_block_for(Some(Path::new(r"C:\Users\alice\.cargo\bin\capy.exe"))),
            "-- >>> capy-ai (managed by `capy rex install`) >>>\nrequire(\"capy\").setup({ capy_bin = \"C:\\\\Users\\\\alice\\\\.cargo\\\\bin\\\\capy.exe\" })\n-- <<< capy-ai <<<"
        );
        assert_eq!(
            managed_init_block_for(Some(Path::new("/home/my user/.cargo/bin/ca\"py\n"))),
            "-- >>> capy-ai (managed by `capy rex install`) >>>\nrequire(\"capy\").setup({ capy_bin = \"/home/my user/.cargo/bin/ca\\\"py\\n\" })\n-- <<< capy-ai <<<"
        );
    }

    #[test]
    fn upsert_upgrades_bare_block_to_capy_bin_block_idempotently() {
        let before = "-- user header\n-- >>> capy-ai (managed by `capy rex install`) >>>\nrequire(\"capy\").setup()\n-- <<< capy-ai <<<\n-- user footer\n";
        let bin = Path::new("/Users/alice/.cargo/bin/capy");

        let (upgraded, action1) = upsert_managed_block(Some(before), Some(bin)).unwrap();
        assert_eq!(action1, FileAction::Updated);
        assert_eq!(
            upgraded,
            "-- user header\n-- >>> capy-ai (managed by `capy rex install`) >>>\nrequire(\"capy\").setup({ capy_bin = \"/Users/alice/.cargo/bin/capy\" })\n-- <<< capy-ai <<<\n-- user footer\n"
        );

        let (again, action2) = upsert_managed_block(Some(&upgraded), Some(bin)).unwrap();
        assert_eq!(action2, FileAction::Unchanged);
        assert_eq!(again, upgraded);
    }

    #[test]
    fn non_tty_without_yes_returns_usage_exit_code() {
        let dir = std::env::temp_dir().join(format!("capy-rex-unit-{}", uuid::Uuid::new_v4()));
        let paths = RexPaths::resolve_with_env(Some(&dir), |_| None).unwrap();
        let mut empty = Cursor::new(b"");
        let err = install_with_io(&paths, InstallOptions::default(), None, false, &mut empty)
            .expect_err("non-TTY without --yes must fail");
        assert_eq!(err.exit_code(), crate::exit::ExitCode::Usage);
        assert!(!dir.exists());
    }
}
