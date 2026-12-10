//! OSC 8 hyperlink encoder and post-render span helper for Ratatui backends.
//!
//! Hyperlinks are kept out of terminal buffer cells and emitted around cell
//! spans during post-render flushing.

use super::sanitize::{strip_control_chars, validate_http_url};
use super::{OscPolicy, TermError};

/// Post-render hyperlink span ready for a Ratatui `Backend` wrapper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkSpan {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub url: String,
    pub id: Option<String>,
}

impl LinkSpan {
    /// Creates a validated hyperlink span.
    pub fn new(x: u16, y: u16, width: u16, url: &str) -> Result<Self, TermError> {
        let valid = validate_http_url(url)?;
        Ok(Self {
            x,
            y,
            width,
            url: valid.to_owned(),
            id: None,
        })
    }

    /// Attaches an optional OSC 8 `id` parameter to link wrapped spans together.
    #[must_use]
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Encodes the opening OSC 8 sequence for this span.
    pub fn open_sequence(&self, policy: OscPolicy) -> Result<Option<String>, TermError> {
        open(&self.url, self.id.as_deref(), policy)
    }

    /// Encodes the closing OSC 8 sequence.
    pub fn close_sequence(policy: OscPolicy) -> Option<String> {
        close(policy)
    }
}

/// Encodes an opening OSC 8 hyperlink sequence: `ESC ] 8 ; [id=<id>] ; <url> ESC \`.
///
/// Validates `url` against the `http://` / `https://` allowlist even when
/// `policy` is disabled so invalid URLs never pass silently.
pub fn open(url: &str, id: Option<&str>, policy: OscPolicy) -> Result<Option<String>, TermError> {
    let valid_url = validate_http_url(url)?;
    if !policy.is_enabled() {
        return Ok(None);
    }

    let params = match id.map(sanitize_link_id).filter(|s| !s.is_empty()) {
        Some(clean_id) => format!("id={clean_id}"),
        None => String::new(),
    };

    Ok(Some(format!("\x1b]8;{params};{valid_url}\x1b\\")))
}

/// Encodes the closing OSC 8 sequence: `ESC ] 8 ; ; ESC \`.
pub fn close(policy: OscPolicy) -> Option<String> {
    if !policy.is_enabled() {
        return None;
    }
    Some("\x1b]8;;\x1b\\".to_owned())
}

fn sanitize_link_id(raw: &str) -> String {
    strip_control_chars(raw)
        .chars()
        .filter(|&c| !matches!(c, ':' | ';' | '=' | ' '))
        .collect()
}
