//! Sanitization and URL allowlisting for untrusted server text.

use url::Url;

use super::TermError;

/// Strips every C0 (`0x00..=0x1F`), DEL (`0x7F`), and C1 (`0x80..=0x9F`) control
/// character — including `ESC`, `BEL`, C1 `ST`, and newlines — so untrusted
/// text cannot inject terminal escape sequences.
pub fn strip_control_chars(input: &str) -> String {
    input.chars().filter(|c| !c.is_control()).collect()
}

/// Sanitizes untrusted server text into a single printable line.
///
/// Newlines, carriage returns, and tabs collapse into single spaces; all other
/// C0, DEL, and C1 control characters are stripped, and leading/trailing spaces
/// are trimmed.
pub fn sanitize_single_line(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut pending_space = false;

    for ch in input.chars() {
        if matches!(ch, '\n' | '\r' | '\t') {
            if !out.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if ch.is_control() {
            continue;
        }
        if ch == ' ' {
            if !out.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        out.push(ch);
    }

    out
}

/// Validates that a hyperlink URL uses `https://` or `http://` with a host,
/// and contains no control characters or whitespace.
///
/// Rejects `file://`, `javascript:`, `data:`, control characters (`ESC`, `BEL`,
/// newlines), and embedded whitespace before parsing so WHATWG whitespace
/// stripping cannot mask injection attempts.
pub fn validate_http_url(raw: &str) -> Result<&str, TermError> {
    if raw.is_empty() {
        return Err(TermError::InvalidUrl("URL must not be empty".to_owned()));
    }
    if raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(TermError::InvalidUrl(
            "URL contains control characters or whitespace".to_owned(),
        ));
    }

    let parsed = Url::parse(raw).map_err(|err| TermError::InvalidUrl(err.to_string()))?;
    match parsed.scheme() {
        "https" | "http" => {}
        other => {
            return Err(TermError::InvalidUrl(format!(
                "disallowed URL scheme: {other}"
            )));
        }
    }

    if !parsed.has_host() || parsed.host_str().is_none_or(str::is_empty) {
        return Err(TermError::InvalidUrl("URL is missing a host".to_owned()));
    }

    Ok(raw)
}
