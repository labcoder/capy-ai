//! Runtime terminal capability detection without hardcoded `$TERM` allowlists.

use std::io::IsTerminal as _;

use super::OscPolicy;
use super::osc7577::TOKEN_ENV_VAR;

/// Color depth detected for terminal output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ColorSupport {
    None,
    Ansi16,
    Ansi256,
    TrueColor,
}

impl ColorSupport {
    /// Returns `true` if any color output is supported.
    pub const fn is_supported(self) -> bool {
        !matches!(self, Self::None)
    }
}

/// Runtime capabilities probed conservatively from TTY state and environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct TerminalCaps {
    pub is_tty: bool,
    pub color: ColorSupport,
    pub osc7501: bool,
    pub osc7577: bool,
    pub osc8: bool,
    pub osc52: bool,
    pub focus_events: bool,
    pub bracketed_paste: bool,
}

impl TerminalCaps {
    /// Conservative non-TTY capability set (all features disabled).
    pub const fn non_tty() -> Self {
        Self {
            is_tty: false,
            color: ColorSupport::None,
            osc7501: false,
            osc7577: false,
            osc8: false,
            osc52: false,
            focus_events: false,
            bracketed_paste: false,
        }
    }

    /// Detects capabilities from `stdout.is_terminal()` and the process environment.
    ///
    /// Never enters raw mode or writes escape queries to the terminal.
    pub fn detect(policy: OscPolicy) -> Self {
        Self::detect_from_env(std::io::stdout().is_terminal(), policy, |key| {
            std::env::var(key).ok()
        })
    }

    /// Pure capability detection helper parameterized on `is_tty` and `env_lookup`.
    pub fn detect_from_env<F>(is_tty: bool, policy: OscPolicy, mut env_lookup: F) -> Self
    where
        F: FnMut(&str) -> Option<String>,
    {
        if !is_tty {
            return Self::non_tty();
        }

        let color = detect_color(&mut env_lookup);
        let osc_on = policy.is_enabled();
        let has_7577_token = env_lookup(TOKEN_ENV_VAR).is_some_and(|v| !v.is_empty());

        Self {
            is_tty: true,
            color,
            osc7501: osc_on,
            osc7577: osc_on && has_7577_token,
            osc8: osc_on,
            osc52: osc_on,
            focus_events: true,
            bracketed_paste: true,
        }
    }
}

fn detect_color<F>(env_lookup: &mut F) -> ColorSupport
where
    F: FnMut(&str) -> Option<String>,
{
    if env_lookup("NO_COLOR").is_some_and(|v| !v.is_empty()) {
        return ColorSupport::None;
    }
    if env_lookup("CLICOLOR").is_some_and(|v| v.trim() == "0") {
        return ColorSupport::None;
    }

    let term = env_lookup("TERM");
    if term
        .as_deref()
        .is_some_and(|t| t.eq_ignore_ascii_case("dumb"))
    {
        return ColorSupport::None;
    }

    if let Some(colorterm) = env_lookup("COLORTERM")
        && (colorterm.eq_ignore_ascii_case("truecolor") || colorterm.eq_ignore_ascii_case("24bit"))
    {
        return ColorSupport::TrueColor;
    }

    if term.as_deref().is_some_and(|t| t.contains("256color")) {
        return ColorSupport::Ansi256;
    }

    ColorSupport::Ansi16
}
