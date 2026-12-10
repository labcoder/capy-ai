//! Typed failures surfaced by the Capy API client.

use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::HeaderMap;
use serde_json::Value;
use thiserror::Error;

/// Every failure the client reports to its caller.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ApiError {
    /// Missing, expired, or revoked credentials (`401`).
    #[error("unauthorized")]
    Unauthorized,

    /// Authenticated principal lacks permission or MFA/SSO/device access (`403`).
    #[error("forbidden ({tag}): {message}")]
    Forbidden {
        /// Server `_tag`, e.g. `capy/Forbidden` or `capy/DeviceAccessDenied`.
        tag: String,
        /// Human-readable reason or policy requirement.
        message: String,
    },

    /// Addressed resource does not exist or is outside key scope (`404`).
    #[error("not found ({tag}): {resource}")]
    NotFound {
        /// Server `_tag`, e.g. `capy/ThreadNotFound`.
        tag: String,
        /// Identifier or path of the missing resource.
        resource: String,
    },

    /// Request conflicts with current state or requires confirmation (`409`).
    #[error("conflict ({tag}): {message}")]
    Conflict {
        /// Server `_tag`, e.g. `capy/CrewRefused`, `capy/Conflict`, or `capy/EditNotAllowed`.
        tag: String,
        /// Explanation from the server.
        message: String,
        /// True when retrying with `confirmAccess: true` resolves the refusal.
        confirmable: bool,
    },

    /// Requested feature requires a higher plan or billing setup (`402`).
    #[error("payment required ({tag}): {message}")]
    PaymentRequired {
        /// Server `_tag`, e.g. `capy/PaidFeatureUnavailable`.
        tag: String,
        /// Feature or billing explanation.
        message: String,
    },

    /// Request failed validation or model selection was rejected (`400` / `422`).
    #[error("invalid request ({tag}): {message}")]
    InvalidRequest {
        /// Server `_tag`, e.g. `capy/InvalidRequest` or `ModelSelection.Rejected`.
        tag: String,
        /// Validation or rejection message.
        message: String,
    },

    /// Rate limit reached (`429`).
    #[error("rate limited, retry after {retry_after:?}")]
    RateLimited {
        /// Delay advertised by `Retry-After` or `retryAfterSeconds`.
        retry_after: Option<Duration>,
    },

    /// Upstream server error (`5xx`).
    #[error("server error ({status}): {message}")]
    ServerError {
        /// Raw HTTP status code.
        status: u16,
        /// Server `_tag`, when present.
        tag: Option<String>,
        /// Error detail or fallback status text.
        message: String,
    },

    /// Unexpected non-success HTTP status not covered by a dedicated variant.
    #[error("unexpected HTTP status {status}")]
    Status {
        /// Raw HTTP status code.
        status: u16,
        /// Server `_tag`, when present.
        tag: Option<String>,
        /// Error detail, when present.
        message: Option<String>,
    },

    /// Network, TLS, or HTTP transport failure.
    #[error("transport error: {0}")]
    Transport(#[from] reqwest::Error),

    /// Response payload did not match expected JSON schema.
    #[error("failed to decode response (HTTP {status}): {source}")]
    Decode {
        /// HTTP status code of the response.
        status: u16,
        /// Underlying `serde_json` failure.
        source: serde_json::Error,
        /// Truncated preview of the response body for diagnostics.
        body_preview: String,
    },

    /// Local file upload guard rejected an empty or oversized file/batch.
    #[error("file upload rejected: {message}")]
    FileTooLarge {
        /// Description of the violated size constraint.
        message: String,
    },

    /// SSE protocol violation, malformed frame, buffer limit exceeded, or in-stream error.
    #[error("stream error: {message}")]
    Stream {
        /// Human-readable description of the stream failure.
        message: String,
    },

    /// Client configuration or local input validation error.
    #[error("invalid client configuration: {0}")]
    InvalidConfig(String),
}

impl ApiError {
    /// Builds a typed `ApiError` from an HTTP status, headers, body text, and request path.
    pub(crate) fn from_http_response(
        status: StatusCode,
        headers: &HeaderMap,
        body: &str,
        resource_hint: &str,
    ) -> Self {
        let code = status.as_u16();
        let json: Option<Value> = serde_json::from_str(body).ok();
        let tag = json
            .as_ref()
            .and_then(|v| v.get("_tag"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);

        match status {
            StatusCode::UNAUTHORIZED => Self::Unauthorized,
            StatusCode::FORBIDDEN => Self::parse_forbidden(json.as_ref(), tag, body),
            StatusCode::NOT_FOUND => Self::parse_not_found(json.as_ref(), tag, resource_hint),
            StatusCode::CONFLICT => Self::parse_conflict(json.as_ref(), tag, body),
            StatusCode::PAYMENT_REQUIRED => Self::parse_payment_required(json.as_ref(), tag, body),
            StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY => {
                Self::parse_invalid_request(json.as_ref(), tag, body)
            }
            StatusCode::TOO_MANY_REQUESTS => Self::RateLimited {
                retry_after: parse_retry_after(headers, json.as_ref()),
            },
            s if s.is_server_error() => {
                let message = extract_message(json.as_ref())
                    .or_else(|| tag.clone())
                    .unwrap_or_else(|| fallback_body_message(status, body));
                Self::ServerError {
                    status: code,
                    tag,
                    message,
                }
            }
            _ => Self::Status {
                status: code,
                tag,
                message: extract_message(json.as_ref()).or_else(|| non_empty_preview(body)),
            },
        }
    }

    fn parse_forbidden(json: Option<&Value>, tag: Option<String>, body: &str) -> Self {
        let tag = tag.unwrap_or_else(|| "capy/Forbidden".to_owned());
        let message = if tag == "capy/DeviceAccessDenied" {
            let device = json
                .and_then(|v| v.get("deviceName"))
                .and_then(Value::as_str)
                .unwrap_or("device");
            let status = json
                .and_then(|v| v.get("status"))
                .and_then(Value::as_str)
                .unwrap_or("denied");
            format!("device access {status} for {device}")
        } else if let Some(msg) = extract_message(json) {
            msg
        } else {
            let mut hints = Vec::new();
            if json.and_then(|v| v.get("mfaRequiredOrgId")).is_some() {
                hints.push("MFA required");
            }
            if json
                .and_then(|v| v.get("ssoRequired"))
                .and_then(Value::as_bool)
                == Some(true)
            {
                hints.push("SSO required");
            }
            if json
                .and_then(|v| v.get("passkeyRequired"))
                .and_then(Value::as_bool)
                == Some(true)
            {
                hints.push("passkey required");
            }
            if hints.is_empty() {
                fallback_body_message(StatusCode::FORBIDDEN, body)
            } else {
                hints.join(", ")
            }
        };

        Self::Forbidden { tag, message }
    }

    fn parse_not_found(json: Option<&Value>, tag: Option<String>, resource_hint: &str) -> Self {
        let tag = tag.unwrap_or_else(|| "capy/NotFound".to_owned());
        let resource = json
            .and_then(|v| {
                [
                    "threadId",
                    "projectId",
                    "subagentId",
                    "fileId",
                    "taskId",
                    "automationId",
                    "requestId",
                ]
                .into_iter()
                .find_map(|field| v.get(field).and_then(Value::as_str))
            })
            .unwrap_or(resource_hint)
            .to_owned();
        Self::NotFound { tag, resource }
    }

    fn parse_conflict(json: Option<&Value>, tag: Option<String>, body: &str) -> Self {
        let tag = tag.unwrap_or_else(|| "capy/Conflict".to_owned());
        let confirmable = json
            .and_then(|v| v.get("confirmable"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let message = extract_message(json)
            .or_else(|| {
                json.and_then(|v| v.get("reason"))
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            })
            .unwrap_or_else(|| fallback_body_message(StatusCode::CONFLICT, body));
        Self::Conflict {
            tag,
            message,
            confirmable,
        }
    }

    fn parse_payment_required(json: Option<&Value>, tag: Option<String>, body: &str) -> Self {
        let tag = tag.unwrap_or_else(|| "capy/PaidFeatureUnavailable".to_owned());
        let message = extract_message(json)
            .or_else(|| {
                json.and_then(|v| v.get("feature"))
                    .and_then(Value::as_str)
                    .map(|f| format!("paid feature unavailable: {f}"))
            })
            .unwrap_or_else(|| fallback_body_message(StatusCode::PAYMENT_REQUIRED, body));
        Self::PaymentRequired { tag, message }
    }

    fn parse_invalid_request(json: Option<&Value>, tag: Option<String>, body: &str) -> Self {
        let tag = tag.unwrap_or_else(|| "capy/InvalidRequest".to_owned());
        let message = extract_message(json)
            .unwrap_or_else(|| fallback_body_message(StatusCode::BAD_REQUEST, body));
        Self::InvalidRequest { tag, message }
    }
}

/// Parses `Retry-After` header (seconds) or JSON `retryAfterSeconds` field.
pub(crate) fn parse_retry_after(headers: &HeaderMap, json: Option<&Value>) -> Option<Duration> {
    if let Some(raw) = headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        && let Some(dur) = parse_seconds_str(raw.trim())
    {
        return Some(dur);
    }

    json.and_then(|v| v.get("retryAfterSeconds"))
        .and_then(|val| {
            val.as_u64().map(Duration::from_secs).or_else(|| {
                val.as_f64()
                    .filter(|f| f.is_finite() && *f >= 0.0)
                    .map(Duration::from_secs_f64)
            })
        })
}

fn parse_seconds_str(raw: &str) -> Option<Duration> {
    if let Ok(secs) = raw.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    raw.parse::<f64>()
        .ok()
        .filter(|f| f.is_finite() && *f >= 0.0)
        .map(Duration::from_secs_f64)
}

fn extract_message(json: Option<&Value>) -> Option<String> {
    json.and_then(|v| v.get("message"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}

fn fallback_body_message(status: StatusCode, body: &str) -> String {
    non_empty_preview(body).unwrap_or_else(|| {
        status
            .canonical_reason()
            .unwrap_or("request failed")
            .to_owned()
    })
}

pub(crate) fn preview_body(body: &str) -> String {
    const MAX_PREVIEW: usize = 256;
    let trimmed = body.trim();
    if trimmed.chars().count() <= MAX_PREVIEW {
        trimmed.to_owned()
    } else {
        let mut out: String = trimmed.chars().take(MAX_PREVIEW).collect();
        out.push_str("...");
        out
    }
}

fn non_empty_preview(body: &str) -> Option<String> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(preview_body(trimmed))
    }
}
