//! Unified CLI output formatting contract (TTY tables, TSV, JSON, NDJSON, quiet IDs).

use std::io::{self, IsTerminal as _, Write as _};

use serde::Serialize;

use crate::exit::CliError;
use crate::term::sanitize::sanitize_single_line;
use crate::term::{OscPolicy, TerminalCaps};

/// Active output format derived from CLI flags and stdout TTY state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Tty,
    Tsv,
    Json,
    Quiet,
}

/// Global output formatting flags parsed from the CLI.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct OutputFlags {
    pub json: bool,
    pub quiet: bool,
    pub no_color: bool,
    pub no_osc: bool,
}

/// Output configuration passed to all CLI commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputConfig {
    pub format: OutputFormat,
    pub caps: TerminalCaps,
    pub color: bool,
    pub osc_policy: OscPolicy,
}

impl OutputConfig {
    /// Builds an `OutputConfig` from global flags, rejecting incompatible combinations.
    pub fn from_flags(flags: OutputFlags) -> Result<Self, CliError> {
        Self::from_flags_with_tty(flags, io::stdout().is_terminal(), |key| {
            std::env::var(key).ok()
        })
    }

    /// Pure constructor parameterized over TTY detection and env lookup for testing.
    pub fn from_flags_with_tty<F>(
        flags: OutputFlags,
        is_tty: bool,
        env_lookup: F,
    ) -> Result<Self, CliError>
    where
        F: FnMut(&str) -> Option<String>,
    {
        if flags.json && flags.quiet {
            return Err(CliError::Usage(
                "--json and --quiet cannot be used together".to_owned(),
            ));
        }

        let osc_policy = if flags.no_osc {
            OscPolicy::disabled()
        } else {
            OscPolicy::enabled()
        };
        let caps = TerminalCaps::detect_from_env(is_tty, osc_policy, env_lookup);

        let format = if flags.json {
            OutputFormat::Json
        } else if flags.quiet {
            OutputFormat::Quiet
        } else if caps.is_tty {
            OutputFormat::Tty
        } else {
            OutputFormat::Tsv
        };

        let color =
            matches!(format, OutputFormat::Tty) && !flags.no_color && caps.color.is_supported();
        let effective_osc = if matches!(format, OutputFormat::Tty) && !flags.no_osc {
            OscPolicy::enabled()
        } else {
            OscPolicy::disabled()
        };

        Ok(Self {
            format,
            caps,
            color,
            osc_policy: effective_osc,
        })
    }

    pub const fn is_json(self) -> bool {
        matches!(self.format, OutputFormat::Json)
    }

    pub const fn is_quiet(self) -> bool {
        matches!(self.format, OutputFormat::Quiet)
    }

    pub const fn is_tty(self) -> bool {
        matches!(self.format, OutputFormat::Tty)
    }

    /// Prints a single pretty JSON document to stdout.
    pub fn print_json<T: Serialize + ?Sized>(self, value: &T) -> Result<(), CliError> {
        let stdout = io::stdout();
        let mut handle = stdout.lock();
        serde_json::to_writer_pretty(&mut handle, value)
            .map_err(|err| CliError::Runtime(format!("failed to encode JSON: {err}")))?;
        handle.write_all(b"\n")?;
        handle.flush()?;
        Ok(())
    }

    /// Prints a single compact NDJSON frame line to stdout and flushes immediately.
    pub fn print_ndjson<T: Serialize + ?Sized>(self, value: &T) -> Result<(), CliError> {
        let stdout = io::stdout();
        let mut handle = stdout.lock();
        serde_json::to_writer(&mut handle, value)
            .map_err(|err| CliError::Runtime(format!("failed to encode NDJSON: {err}")))?;
        handle.write_all(b"\n")?;
        handle.flush()?;
        Ok(())
    }

    /// Prints canonical IDs, one per line, for --quiet.
    pub fn print_ids<I, S>(self, ids: I) -> Result<(), CliError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let stdout = io::stdout();
        let mut handle = stdout.lock();
        for id in ids {
            let clean = sanitize_single_line(id.as_ref());
            writeln!(handle, "{clean}")?;
        }
        handle.flush()?;
        Ok(())
    }

    /// Prints a table (aligned TTY table or raw TSV when piped).
    pub fn print_table(self, headers: &[&str], rows: &[Vec<String>]) -> Result<(), CliError> {
        let sanitized_rows: Vec<Vec<String>> = rows
            .iter()
            .map(|row| row.iter().map(|cell| sanitize_single_line(cell)).collect())
            .collect();

        let stdout = io::stdout();
        let mut handle = stdout.lock();

        if !self.is_tty() {
            for row in &sanitized_rows {
                writeln!(handle, "{}", row.join("\t"))?;
            }
            handle.flush()?;
            return Ok(());
        }

        if sanitized_rows.is_empty() {
            writeln!(handle, "{}", self.dim("(none)"))?;
            handle.flush()?;
            return Ok(());
        }

        let cols = headers.len();
        let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
        for row in &sanitized_rows {
            for (i, cell) in row.iter().take(cols).enumerate() {
                widths[i] = widths[i].max(cell.chars().count());
            }
        }

        let mut header_line = String::new();
        for (i, header) in headers.iter().enumerate() {
            if i > 0 {
                header_line.push_str("  ");
            }
            if i + 1 == cols {
                header_line.push_str(header);
            } else {
                let pad = widths[i].saturating_sub(header.chars().count());
                header_line.push_str(header);
                for _ in 0..pad {
                    header_line.push(' ');
                }
            }
        }
        writeln!(handle, "{}", self.bold(&header_line))?;

        for row in &sanitized_rows {
            let mut line = String::new();
            for (i, width) in widths.iter().enumerate() {
                if i > 0 {
                    line.push_str("  ");
                }
                let cell = row.get(i).map_or("", String::as_str);
                if i + 1 == cols {
                    line.push_str(cell);
                } else {
                    let pad = width.saturating_sub(cell.chars().count());
                    line.push_str(cell);
                    for _ in 0..pad {
                        line.push(' ');
                    }
                }
            }
            writeln!(handle, "{line}")?;
        }
        handle.flush()?;
        Ok(())
    }

    /// Prints key-value pairs (aligned for TTY, key\tvalue for piped TSV).
    pub fn print_kv(self, pairs: &[(&str, String)]) -> Result<(), CliError> {
        let stdout = io::stdout();
        let mut handle = stdout.lock();

        if !self.is_tty() {
            for (k, v) in pairs {
                writeln!(
                    handle,
                    "{}\t{}",
                    sanitize_single_line(k),
                    sanitize_single_line(v)
                )?;
            }
            handle.flush()?;
            return Ok(());
        }

        let key_width = pairs
            .iter()
            .map(|(k, _)| k.chars().count())
            .max()
            .unwrap_or(0);

        for (k, v) in pairs {
            let clean_val = sanitize_single_line(v);
            let label = format!("{k}:");
            let pad = key_width + 1 - k.chars().count();
            write!(handle, "{}", self.dim(&label))?;
            for _ in 0..pad {
                handle.write_all(b" ")?;
            }
            writeln!(handle, "{clean_val}")?;
        }
        handle.flush()?;
        Ok(())
    }

    /// Prints one plain/sanitized line to stdout.
    pub fn println_clean(self, line: &str) -> Result<(), CliError> {
        let stdout = io::stdout();
        let mut handle = stdout.lock();
        writeln!(handle, "{}", sanitize_single_line(line))?;
        handle.flush()?;
        Ok(())
    }

    pub fn bold(self, text: &str) -> String {
        if self.color {
            format!("\x1b[1m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }

    pub fn dim(self, text: &str) -> String {
        if self.color {
            format!("\x1b[2m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }

    pub fn green(self, text: &str) -> String {
        if self.color {
            format!("\x1b[32m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }

    pub fn yellow(self, text: &str) -> String {
        if self.color {
            format!("\x1b[33m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }

    pub fn red(self, text: &str) -> String {
        if self.color {
            format!("\x1b[31m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }
}

/// Formats credit quantities cleanly as credits (never currency/dollars), handling non-finite floats.
pub fn format_credits(credits: f64) -> String {
    if credits.is_nan() {
        "-".to_owned()
    } else if credits.is_infinite() {
        if credits.is_sign_positive() {
            "inf".to_owned()
        } else {
            "-inf".to_owned()
        }
    } else {
        format!("{credits:.2}")
    }
}

/// Formats a byte count cleanly for human display or TSV.
pub fn format_bytes(bytes: f64) -> String {
    if !bytes.is_finite() || bytes < 0.0 {
        return "-".to_owned();
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let b = bytes as u64;
    format!("{b}")
}

/// Serializes any serde enum (including Unknown(String)) to its lowercase wire string.
pub fn enum_label<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(s)) => sanitize_single_line(&s),
        _ => "unknown".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_json_and_quiet_together() {
        let err = OutputConfig::from_flags_with_tty(
            OutputFlags {
                json: true,
                quiet: true,
                ..OutputFlags::default()
            },
            true,
            |_| None,
        )
        .expect_err("incompatible flags");
        assert_eq!(err.exit_code(), crate::exit::ExitCode::Usage);
    }

    #[test]
    fn piped_defaults_to_tsv_with_no_color_or_osc() {
        let out = OutputConfig::from_flags_with_tty(OutputFlags::default(), false, |_| {
            Some("truecolor".to_owned())
        })
        .expect("ok");
        assert_eq!(out.format, OutputFormat::Tsv);
        assert!(!out.color);
        assert!(!out.osc_policy.is_enabled());
    }

    #[test]
    fn no_color_and_env_disable_color_on_tty() {
        let flag = OutputConfig::from_flags_with_tty(
            OutputFlags {
                no_color: true,
                ..OutputFlags::default()
            },
            true,
            |k| (k == "COLORTERM").then(|| "truecolor".to_owned()),
        )
        .expect("ok");
        assert_eq!(flag.format, OutputFormat::Tty);
        assert!(!flag.color);

        let env = OutputConfig::from_flags_with_tty(OutputFlags::default(), true, |k| {
            (k == "NO_COLOR").then(|| "1".to_owned())
        })
        .expect("ok");
        assert!(!env.color);
    }

    #[test]
    fn format_credits_handles_non_finite() {
        assert_eq!(format_credits(1.5), "1.50");
        assert_eq!(format_credits(f64::NAN), "-");
        assert_eq!(format_credits(f64::INFINITY), "inf");
        assert_eq!(format_credits(f64::NEG_INFINITY), "-inf");
    }
}
