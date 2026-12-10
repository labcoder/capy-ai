//! Authentication credentials for the Capy public API.

use std::fmt;

use crate::error::ApiError;

/// Redacted placeholder emitted by `Debug` and `Display` for an `ApiKey`.
const REDACTED: &str = "capy_***";

/// Required prefix for Capy API keys.
const KEY_PREFIX: &str = "capy_";

/// Bearer API key for authenticating requests to `api.capy.ai`.
///
/// Both `Debug` and `Display` redact the underlying secret as `capy_***`.
#[derive(Clone, Eq, PartialEq)]
pub struct ApiKey(String);

impl ApiKey {
    /// Validates and wraps a raw Capy API key.
    ///
    /// Rejects empty strings, whitespace/control characters, and keys missing
    /// the `capy_` prefix.
    pub fn new(raw: impl Into<String>) -> Result<Self, ApiError> {
        let key = raw.into();
        if key.is_empty() {
            return Err(ApiError::InvalidConfig(
                "API key must not be empty".to_owned(),
            ));
        }
        if key.chars().any(char::is_whitespace) || key.chars().any(char::is_control) {
            return Err(ApiError::InvalidConfig(
                "API key must not contain whitespace or control characters".to_owned(),
            ));
        }
        if !key.starts_with(KEY_PREFIX) || key.len() <= KEY_PREFIX.len() {
            return Err(ApiError::InvalidConfig(
                "API key must start with `capy_` followed by token characters".to_owned(),
            ));
        }
        Ok(Self(key))
    }

    /// Returns the raw bearer secret for attaching to an `Authorization` header.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED)
    }
}

impl fmt::Display for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED)
    }
}
