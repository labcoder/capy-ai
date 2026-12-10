//! Command-line surface for `capy`: flags, help text, and argument parsing.

use clap::Parser;

/// An unofficial CLI and TUI for Capy.
#[derive(Debug, Parser)]
#[command(name = "capy", version, about)]
pub struct Args;
