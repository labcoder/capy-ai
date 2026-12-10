//! CLI command execution, output formatting, configuration, and terminal protocol helpers.

#![forbid(unsafe_code)]

mod cli;
mod cmd;
pub mod config;
pub mod exit;
pub mod output;
pub mod rex;
pub mod term;
pub mod tui;

use clap::Parser as _;

use crate::cli::Args;
use crate::exit::ExitCode;

/// Entry point invoked by the `capy` binary.
pub fn run() -> std::process::ExitCode {
    let args = Args::parse();
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("error: failed to initialize async runtime: {err}");
            return ExitCode::Runtime.as_process_code();
        }
    };

    let code = match runtime.block_on(cmd::dispatch(args)) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err}");
            err.exit_code()
        }
    };
    code.as_process_code()
}
