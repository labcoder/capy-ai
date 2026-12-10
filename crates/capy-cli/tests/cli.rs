//! Smoke tests for the shipped `capy` binary: version and help exit cleanly.

use std::process::{Command, Output};

fn capy(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_capy"))
        .args(args)
        .output()
        .expect("failed to spawn capy")
}

#[test]
fn version_reports_package_version_and_exits_zero() {
    let out = capy(&["--version"]);
    assert!(out.status.success(), "exit status: {}", out.status);
    let stdout = String::from_utf8(out.stdout).expect("stdout is UTF-8");
    assert_eq!(
        stdout.trim(),
        format!("capy {}", env!("CARGO_PKG_VERSION")),
        "unexpected --version output"
    );
}

#[test]
fn help_prints_usage_and_exits_zero() {
    let out = capy(&["--help"]);
    assert!(out.status.success(), "exit status: {}", out.status);
    let stdout = String::from_utf8(out.stdout).expect("stdout is UTF-8");
    assert!(
        stdout.contains("Usage: capy"),
        "unexpected --help output:\n{stdout}"
    );
}
