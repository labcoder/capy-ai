//! Typed failures surfaced by the Capy API client.

use std::time::Duration;

use thiserror::Error;

/// Every failure the client reports to its caller.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ApiError {
    /// The server rejected the credentials (`401` or `403`).
    #[error("unauthorized")]
    Unauthorized,

    /// The addressed resource does not exist (`404`).
    #[error("not found: {resource}")]
    NotFound {
        /// Human-readable name of the missing resource.
        resource: String,
    },

    /// The server asked the client to back off (`429`).
    #[error("rate limited, retry after {retry_after:?}")]
    RateLimited {
        /// Delay advertised by `Retry-After`, when the server sent one.
        retry_after: Option<Duration>,
    },

    /// The server answered with a status the client does not handle.
    #[error("unexpected HTTP status {status}")]
    Status {
        /// Raw status code.
        status: u16,
    },
}
