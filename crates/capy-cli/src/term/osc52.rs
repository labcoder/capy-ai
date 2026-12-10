//! Write-only OSC 52 clipboard encoder.
//!
//! Never emits clipboard read queries (`?`).

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use super::{OscPolicy, TermError};

/// Default upper bound on clipboard write payload size (64 KiB raw UTF-8).
pub const DEFAULT_MAX_BYTES: usize = 65_536;

/// Encodes a write-only OSC 52 clipboard sequence using [`DEFAULT_MAX_BYTES`].
pub fn encode(text: &str, policy: OscPolicy) -> Result<Option<String>, TermError> {
    encode_with_limit(text, DEFAULT_MAX_BYTES, policy)
}

/// Encodes a write-only OSC 52 clipboard sequence (`ESC ] 52 ; c ; <base64> ESC \`),
/// rejecting payloads larger than `max_bytes` and honoring `policy`.
pub fn encode_with_limit(
    text: &str,
    max_bytes: usize,
    policy: OscPolicy,
) -> Result<Option<String>, TermError> {
    if text.len() > max_bytes {
        return Err(TermError::PayloadTooLarge {
            bytes: text.len(),
            max_bytes,
        });
    }
    if !policy.is_enabled() {
        return Ok(None);
    }

    let encoded = STANDARD.encode(text.as_bytes());
    Ok(Some(format!("\x1b]52;c;{encoded}\x1b\\")))
}
