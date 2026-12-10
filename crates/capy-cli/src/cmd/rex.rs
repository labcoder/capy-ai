//! `capy rex` subcommands: install, uninstall, status.

use std::io::{self, Write as _};
use std::path::Path;

use crate::cli::RexCommand;
use crate::exit::{CliError, ExitCode};
use crate::output::OutputConfig;
use crate::rex::RexPaths;
use crate::rex::installer::{InstallOptions, UninstallOptions, install, status, uninstall};
use crate::rex::lua::generate_capy_lua;

pub fn run(command: RexCommand, out: OutputConfig) -> Result<ExitCode, CliError> {
    match command {
        RexCommand::Install {
            path,
            yes,
            force,
            dry_run,
            print,
        } => run_install(
            path.as_deref(),
            InstallOptions {
                yes,
                force,
                dry_run,
            },
            print,
            out,
        ),
        RexCommand::Uninstall {
            path,
            yes,
            force,
            dry_run,
        } => run_uninstall(
            path.as_deref(),
            UninstallOptions {
                yes,
                force,
                dry_run,
            },
            out,
        ),
        RexCommand::Status { path } => run_status(path.as_deref(), out),
    }
}

fn run_install(
    path: Option<&Path>,
    opts: InstallOptions,
    print: bool,
    out: OutputConfig,
) -> Result<ExitCode, CliError> {
    if print {
        if out.is_json() || out.is_quiet() {
            return Err(CliError::Usage(
                "--print cannot be used with --json or --quiet".to_owned(),
            ));
        }
        let lua = generate_capy_lua();
        let stdout = io::stdout();
        let mut handle = stdout.lock();
        handle.write_all(lua.as_bytes())?;
        handle.flush()?;
        return Ok(ExitCode::Ok);
    }

    let paths = RexPaths::resolve(path)?;
    let report = install(&paths, opts)?;

    if out.is_json() {
        out.print_json(&report)?;
        return Ok(ExitCode::Ok);
    }
    if out.is_quiet() {
        out.print_ids([report.capy_lua_path.as_str()])?;
        return Ok(ExitCode::Ok);
    }
    if report.aborted {
        out.println_clean("Aborted; no files were modified.")?;
        return Ok(ExitCode::Ok);
    }

    let prefix = if report.dry_run { "dry-run " } else { "" };
    let pairs = vec![
        ("config_dir", report.config_dir),
        (
            "capy.lua",
            format!(
                "{prefix}{} ({})",
                report.capy_lua_action.as_str(),
                report.capy_lua_path
            ),
        ),
        (
            "init.lua",
            format!(
                "{prefix}{} ({})",
                report.init_lua_action.as_str(),
                report.init_lua_path
            ),
        ),
    ];
    out.print_kv(&pairs)?;

    if let Some(ref note) = report.reload.note {
        out.println_clean(&format!("note: {note}"))?;
    }

    if !report.dry_run {
        if out.is_tty() {
            println!();
            println!("{}", out.bold("Try it now in Rex:"));
            println!("  {}  Toggle floating Capy HUD", out.green("Cmd+Shift+C"));
            println!(
                "  {}  Open Command Palette -> type \"Capy:\"",
                out.green("Cmd+Shift+P")
            );
        } else {
            out.println_clean(
                "Try it now in Rex: Cmd+Shift+C (Floating HUD), Cmd+Shift+P -> Capy:",
            )?;
        }
    }

    Ok(ExitCode::Ok)
}

fn run_uninstall(
    path: Option<&Path>,
    opts: UninstallOptions,
    out: OutputConfig,
) -> Result<ExitCode, CliError> {
    let paths = RexPaths::resolve(path)?;
    let report = uninstall(&paths, opts)?;

    if out.is_json() {
        out.print_json(&report)?;
        return Ok(ExitCode::Ok);
    }
    if out.is_quiet() {
        out.print_ids([report.config_dir.as_str()])?;
        return Ok(ExitCode::Ok);
    }
    if report.aborted {
        out.println_clean("Aborted; no files were modified.")?;
        return Ok(ExitCode::Ok);
    }

    let prefix = if report.dry_run { "dry-run " } else { "" };
    let pairs = vec![
        ("config_dir", report.config_dir),
        (
            "capy.lua",
            format!(
                "{prefix}{} ({})",
                report.capy_lua_action.as_str(),
                report.capy_lua_path
            ),
        ),
        (
            "init.lua",
            format!(
                "{prefix}{} ({})",
                report.init_lua_action.as_str(),
                report.init_lua_path
            ),
        ),
    ];
    out.print_kv(&pairs)?;

    if let Some(ref note) = report.reload.note {
        out.println_clean(&format!("note: {note}"))?;
    }

    Ok(ExitCode::Ok)
}

fn run_status(path: Option<&Path>, out: OutputConfig) -> Result<ExitCode, CliError> {
    let paths = RexPaths::resolve(path)?;
    let report = status(&paths)?;

    if out.is_json() {
        out.print_json(&report)?;
        return Ok(ExitCode::Ok);
    }
    if out.is_quiet() {
        out.print_ids([report.capy_lua_state.as_str()])?;
        return Ok(ExitCode::Ok);
    }

    let mut pairs = vec![
        (
            "config_dir",
            format!("{} ({})", report.config_dir, report.path_source),
        ),
        ("capy_lua_path", report.capy_lua_path),
        (
            "capy_lua_state",
            match report.capy_lua_version {
                Some(ref v) => format!(
                    "{} (v{v}, bundled v{})",
                    report.capy_lua_state, report.bundled_version
                ),
                None => format!(
                    "{} (bundled v{})",
                    report.capy_lua_state, report.bundled_version
                ),
            },
        ),
        ("init_lua_path", report.init_lua_path),
        ("init_lua_exists", report.init_lua_exists.to_string()),
        (
            "init_lua_managed_block",
            report.init_lua_has_managed_block.to_string(),
        ),
        (
            "rex",
            report
                .rex_path
                .unwrap_or_else(|| "not found on PATH".to_owned()),
        ),
    ];
    if report.init_lua_symlink {
        pairs.push(("init_lua_symlink", "true (unsafe symlink)".to_owned()));
    }
    if let Some(ref terminfo) = report.terminfo_summary {
        pairs.push(("rex_terminfo", terminfo.clone()));
    }
    out.print_kv(&pairs)?;

    Ok(ExitCode::Ok)
}
