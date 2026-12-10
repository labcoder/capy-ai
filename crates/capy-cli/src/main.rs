//! `capy` binary entry point: parse arguments and hand them to the CLI layer.

mod cli;

use clap::Parser;

fn main() {
    let _args = cli::Args::parse();
}
