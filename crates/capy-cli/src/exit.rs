//! Exit code mapping and CLI error types.

use capy_api::ApiError;
use thiserror::Error;

/// Process exit codes defined by the capy CLI contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ExitCode {
    /// Success.
    Ok = 0,
    /// General runtime, I/O, or API/server error.
    Runtime = 1,
    /// Invalid CLI arguments, incompatible flags, or invalid configuration.
    Usage = 2,
    /// Unauthorized or forbidden (401 / 403) or missing credentials.
    Auth = 3,
    /// Resource not found (404).
    NotFound = 4,
    /// Rate limited (429) after exhausting retry backoff.
    RateLimited = 5,
    /// --wait / --until-run finished with needsYou == true.
    NeedsYou = 10,
    /// --wait / --until-run finished with status == "failed".
    Failed = 11,
}

impl ExitCode {
    /// Converts to `std::process::ExitCode`.
    pub fn as_process_code(self) -> std::process::ExitCode {
        std::process::ExitCode::from(self as u8)
    }
}

/// Top-level error returned by CLI commands.
#[derive(Debug, Error)]
pub enum CliError {
    #[error("{0}")]
    Usage(String),

    #[error("{0}")]
    Auth(String),

    #[error("{0}")]
    NotFound(String),

    #[error("{0}")]
    RateLimited(String),

    #[error("{0}")]
    Runtime(String),

    #[error(transparent)]
    Api(#[from] ApiError),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

impl CliError {
    /// Maps this error to its documented CLI exit code.
    pub fn exit_code(&self) -> ExitCode {
        match self {
            Self::Usage(_) => ExitCode::Usage,
            Self::Auth(_) => ExitCode::Auth,
            Self::NotFound(_) => ExitCode::NotFound,
            Self::RateLimited(_) => ExitCode::RateLimited,
            Self::Runtime(_) | Self::Io(_) => ExitCode::Runtime,
            Self::Api(err) => api_error_exit_code(err),
        }
    }
}

/// Maps a `capy_api::ApiError` to its documented CLI exit code.
pub fn api_error_exit_code(err: &ApiError) -> ExitCode {
    match err {
        ApiError::Unauthorized | ApiError::Forbidden { .. } => ExitCode::Auth,
        ApiError::NotFound { .. } => ExitCode::NotFound,
        ApiError::RateLimited { .. } => ExitCode::RateLimited,
        ApiError::InvalidConfig(_) => ExitCode::Usage,
        _ => ExitCode::Runtime,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn maps_api_errors_to_documented_exit_codes() {
        assert_eq!(api_error_exit_code(&ApiError::Unauthorized), ExitCode::Auth);
        assert_eq!(
            api_error_exit_code(&ApiError::Forbidden {
                tag: "capy/Forbidden".to_owned(),
                message: "denied".to_owned(),
            }),
            ExitCode::Auth
        );
        assert_eq!(
            api_error_exit_code(&ApiError::NotFound {
                tag: "capy/ThreadNotFound".to_owned(),
                resource: "jam_1".to_owned(),
            }),
            ExitCode::NotFound
        );
        assert_eq!(
            api_error_exit_code(&ApiError::RateLimited {
                retry_after: Some(Duration::from_secs(5)),
            }),
            ExitCode::RateLimited
        );
        assert_eq!(
            api_error_exit_code(&ApiError::InvalidConfig("bad url".to_owned())),
            ExitCode::Usage
        );
        assert_eq!(
            api_error_exit_code(&ApiError::ServerError {
                status: 500,
                tag: None,
                message: "boom".to_owned(),
            }),
            ExitCode::Runtime
        );
    }
}
