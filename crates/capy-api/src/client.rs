//! Async HTTP client, builder, URL construction, and bounded retry logic.

use std::time::Duration;

use reqwest::header::{ACCEPT, CONTENT_LENGTH, CONTENT_TYPE};
use reqwest::{Method, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use url::Url;

use crate::API_BASE_URL;
use crate::auth::ApiKey;
use crate::error::{ApiError, parse_retry_after, preview_body};
use crate::models::file::MAX_FILE_BYTES;

const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_READ_TIMEOUT: Duration = Duration::from_secs(45);
const DEFAULT_MAX_RETRIES: u32 = 3;
const DEFAULT_MAX_RETRY_DELAY: Duration = Duration::from_secs(30);

/// Retry policy per request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RetryPolicy {
    /// Safe to retry on `429` and transient `503` (used for `GET`s and writes carrying `requestId`/`clientKey`).
    Idempotent,
    /// Never retry automatically (used for non-idempotent mutations).
    Never,
}

/// Builder for configuring a [`CapyClient`].
#[derive(Debug, Clone)]
pub struct CapyClientBuilder {
    api_key: ApiKey,
    base_url: String,
    connect_timeout: Duration,
    read_timeout: Duration,
    max_retries: u32,
    max_retry_delay: Duration,
}

impl CapyClientBuilder {
    /// Overrides the API base URL (defaults to [`API_BASE_URL`]).
    #[must_use]
    pub fn base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into();
        self
    }

    /// Sets the TCP/TLS connect timeout (defaults to 10s).
    #[must_use]
    pub fn connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = timeout;
        self
    }

    /// Sets the per-read socket timeout (defaults to 45s).
    ///
    /// No total request timeout is configured so SSE streams can stay open across heartbeats.
    #[must_use]
    pub fn read_timeout(mut self, timeout: Duration) -> Self {
        self.read_timeout = timeout;
        self
    }

    /// Sets the maximum retry attempts for idempotent requests on `429`/`503` (defaults to 3).
    #[must_use]
    pub fn max_retries(mut self, max_retries: u32) -> Self {
        self.max_retries = max_retries;
        self
    }

    /// Sets the upper bound on a single automatic retry delay (defaults to 30s).
    #[must_use]
    pub fn max_retry_delay(mut self, delay: Duration) -> Self {
        self.max_retry_delay = delay;
        self
    }

    /// Validates configuration and builds the [`CapyClient`].
    pub fn build(self) -> Result<CapyClient, ApiError> {
        let mut parsed = Url::parse(self.base_url.trim())
            .map_err(|err| ApiError::InvalidConfig(format!("invalid base_url: {err}")))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(ApiError::InvalidConfig(format!(
                "unsupported base_url scheme `{}` (expected http or https)",
                parsed.scheme()
            )));
        }
        if parsed.cannot_be_a_base() {
            return Err(ApiError::InvalidConfig(
                "base_url cannot be a base URL".to_owned(),
            ));
        }
        {
            let mut segments = parsed
                .path_segments_mut()
                .map_err(|()| ApiError::InvalidConfig("base_url cannot be a base".to_owned()))?;
            segments.pop_if_empty();
        }

        let http = reqwest::Client::builder()
            .connect_timeout(self.connect_timeout)
            .read_timeout(self.read_timeout)
            .user_agent(concat!("capy-api/", env!("CARGO_PKG_VERSION")))
            .build()?;

        Ok(CapyClient {
            http,
            base_url: parsed,
            api_key: self.api_key,
            max_retries: self.max_retries,
            max_retry_delay: self.max_retry_delay,
        })
    }
}

/// Pure async client for the Capy public REST API.
#[derive(Debug, Clone)]
pub struct CapyClient {
    http: reqwest::Client,
    base_url: Url,
    api_key: ApiKey,
    max_retries: u32,
    max_retry_delay: Duration,
}

impl CapyClient {
    /// Creates a client targeting [`API_BASE_URL`] with default timeouts and retry policy.
    pub fn new(api_key: ApiKey) -> Result<Self, ApiError> {
        Self::builder(api_key).build()
    }

    /// Returns a [`CapyClientBuilder`] for customizing base URL, timeouts, and retries.
    pub fn builder(api_key: ApiKey) -> CapyClientBuilder {
        CapyClientBuilder {
            api_key,
            base_url: API_BASE_URL.to_owned(),
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            read_timeout: DEFAULT_READ_TIMEOUT,
            max_retries: DEFAULT_MAX_RETRIES,
            max_retry_delay: DEFAULT_MAX_RETRY_DELAY,
        }
    }

    /// Returns the configured API base URL.
    pub fn base_url(&self) -> &Url {
        &self.base_url
    }

    /// Returns the underlying `reqwest::Client` (for sharing across REST and SSE).
    pub fn http_client(&self) -> &reqwest::Client {
        &self.http
    }

    /// Returns the configured redacted [`ApiKey`].
    pub fn api_key(&self) -> &ApiKey {
        &self.api_key
    }

    pub(crate) fn max_retry_delay(&self) -> Duration {
        self.max_retry_delay
    }

    pub(crate) fn endpoint_url(
        &self,
        segments: &[&str],
        query: &[(&str, &str)],
    ) -> Result<Url, ApiError> {
        let mut url = self.base_url.clone();
        {
            let mut path = url
                .path_segments_mut()
                .map_err(|()| ApiError::InvalidConfig("base_url cannot be a base".to_owned()))?;
            path.pop_if_empty();
            for segment in segments {
                if segment.is_empty() {
                    return Err(ApiError::InvalidConfig(
                        "endpoint path segment must not be empty".to_owned(),
                    ));
                }
                path.push(segment);
            }
        }
        if !query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in query {
                pairs.append_pair(key, value);
            }
        }
        Ok(url)
    }

    pub(crate) async fn get_json<T: DeserializeOwned>(
        &self,
        segments: &[&str],
        query: &[(&str, &str)],
    ) -> Result<T, ApiError> {
        self.request_json(
            Method::GET,
            segments,
            query,
            None::<&()>,
            RetryPolicy::Idempotent,
        )
        .await
    }

    pub(crate) async fn post_empty<T: DeserializeOwned>(
        &self,
        segments: &[&str],
        retry: RetryPolicy,
    ) -> Result<T, ApiError> {
        self.request_json(Method::POST, segments, &[], None::<&()>, retry)
            .await
    }

    pub(crate) async fn post_json<B: Serialize + Sync, T: DeserializeOwned>(
        &self,
        segments: &[&str],
        body: &B,
        retry: RetryPolicy,
    ) -> Result<T, ApiError> {
        self.request_json(Method::POST, segments, &[], Some(body), retry)
            .await
    }

    pub(crate) async fn patch_json<B: Serialize + Sync, T: DeserializeOwned>(
        &self,
        segments: &[&str],
        body: &B,
        retry: RetryPolicy,
    ) -> Result<T, ApiError> {
        self.request_json(Method::PATCH, segments, &[], Some(body), retry)
            .await
    }

    pub(crate) async fn put_empty<T: DeserializeOwned>(
        &self,
        segments: &[&str],
        retry: RetryPolicy,
    ) -> Result<T, ApiError> {
        self.request_json(Method::PUT, segments, &[], None::<&()>, retry)
            .await
    }

    pub(crate) async fn put_json<B: Serialize + Sync, T: DeserializeOwned>(
        &self,
        segments: &[&str],
        body: &B,
        retry: RetryPolicy,
    ) -> Result<T, ApiError> {
        self.request_json(Method::PUT, segments, &[], Some(body), retry)
            .await
    }

    pub(crate) async fn delete_json<T: DeserializeOwned>(
        &self,
        segments: &[&str],
        retry: RetryPolicy,
    ) -> Result<T, ApiError> {
        self.request_json(Method::DELETE, segments, &[], None::<&()>, retry)
            .await
    }

    pub(crate) async fn delete_json_body<B: Serialize + Sync, T: DeserializeOwned>(
        &self,
        segments: &[&str],
        body: &B,
        retry: RetryPolicy,
    ) -> Result<T, ApiError> {
        self.request_json(Method::DELETE, segments, &[], Some(body), retry)
            .await
    }

    async fn request_json<B: Serialize + Sync, T: DeserializeOwned>(
        &self,
        method: Method,
        segments: &[&str],
        query: &[(&str, &str)],
        body: Option<&B>,
        retry: RetryPolicy,
    ) -> Result<T, ApiError> {
        let url = self.endpoint_url(segments, query)?;
        let encoded_body = body.map(serde_json::to_vec).transpose().map_err(|source| {
            ApiError::InvalidConfig(format!("failed to encode body: {source}"))
        })?;

        let mut attempt: u32 = 0;
        loop {
            let mut req = self
                .http
                .request(method.clone(), url.clone())
                .bearer_auth(self.api_key.as_str())
                .header(ACCEPT, "application/json");

            if let Some(bytes) = encoded_body.as_ref() {
                req = req
                    .header(CONTENT_TYPE, "application/json")
                    .body(bytes.clone());
            }

            let resp = req.send().await?;
            let status = resp.status();
            let headers = resp.headers().clone();

            if status.is_success() {
                let text = resp.text().await?;
                return serde_json::from_str(&text).map_err(|source| ApiError::Decode {
                    status: status.as_u16(),
                    source,
                    body_preview: preview_body(&text),
                });
            }

            let body_text = resp.text().await.unwrap_or_default();
            let err = ApiError::from_http_response(status, &headers, &body_text, url.path());

            let is_retryable_status = status == StatusCode::TOO_MANY_REQUESTS
                || status == StatusCode::SERVICE_UNAVAILABLE;

            if retry == RetryPolicy::Idempotent && attempt < self.max_retries && is_retryable_status
            {
                let delay = match &err {
                    ApiError::RateLimited {
                        retry_after: Some(d),
                    } => *d,
                    _ if status == StatusCode::SERVICE_UNAVAILABLE => {
                        let parsed = parse_retry_after(
                            &headers,
                            serde_json::from_str::<Value>(&body_text).ok().as_ref(),
                        );
                        parsed.unwrap_or_else(|| backoff_delay(attempt))
                    }
                    _ => backoff_delay(attempt),
                };

                if delay <= self.max_retry_delay {
                    if !delay.is_zero() {
                        tokio::time::sleep(delay).await;
                    }
                    attempt += 1;
                    continue;
                }
            }

            return Err(err);
        }
    }

    /// Uploads raw bytes to a presigned URL without sending an `Authorization` header.
    pub(crate) async fn put_presigned_bytes(
        &self,
        url: &str,
        media_type: &str,
        bytes: &[u8],
    ) -> Result<(), ApiError> {
        let len = bytes.len() as u64;
        if len == 0 {
            return Err(ApiError::InvalidConfig(
                "presigned upload payload must be at least 1 byte".to_owned(),
            ));
        }
        if len > MAX_FILE_BYTES {
            return Err(ApiError::FileTooLarge {
                message: format!(
                    "upload payload ({len} bytes) exceeds 250 MiB limit ({MAX_FILE_BYTES} bytes)"
                ),
            });
        }
        let parsed = parse_presigned_url(url)?;

        let resp = self
            .http
            .put(parsed.clone())
            .header(CONTENT_TYPE, media_type)
            .header(CONTENT_LENGTH, len)
            .body(bytes.to_vec())
            .send()
            .await?;

        let status = resp.status();
        if status.is_success() {
            return Ok(());
        }
        let headers = resp.headers().clone();
        let body_text = resp.text().await.unwrap_or_default();
        Err(ApiError::from_http_response(
            status,
            &headers,
            &body_text,
            parsed.path(),
        ))
    }

    /// Downloads raw bytes from a presigned URL without sending an `Authorization` header.
    pub(crate) async fn get_presigned_bytes(&self, url: &str) -> Result<Vec<u8>, ApiError> {
        self.get_presigned_bytes_inner(url, None).await
    }

    /// Downloads raw bytes from a presigned URL without sending an `Authorization` header,
    /// aborting immediately if `Content-Length` or streamed bytes exceed `max_bytes`.
    pub(crate) async fn get_presigned_bytes_bounded(
        &self,
        url: &str,
        max_bytes: usize,
    ) -> Result<Vec<u8>, ApiError> {
        self.get_presigned_bytes_inner(url, Some(max_bytes)).await
    }

    async fn get_presigned_bytes_inner(
        &self,
        url: &str,
        max_bytes: Option<usize>,
    ) -> Result<Vec<u8>, ApiError> {
        let parsed = parse_presigned_url(url)?;
        let mut resp = self.http.get(parsed.clone()).send().await?;
        let status = resp.status();
        if !status.is_success() {
            let headers = resp.headers().clone();
            let body_text = resp.text().await.unwrap_or_default();
            return Err(ApiError::from_http_response(
                status,
                &headers,
                &body_text,
                parsed.path(),
            ));
        }

        if let Some(limit) = max_bytes {
            if let Some(len) = resp.content_length()
                && len > limit as u64
            {
                return Err(ApiError::FileTooLarge {
                    message: format!("download size ({len} bytes) exceeds limit ({limit} bytes)"),
                });
            }
            let cap = resp
                .content_length()
                .and_then(|l| usize::try_from(l).ok())
                .map_or(0, |l| l.min(limit));
            let mut buf = Vec::with_capacity(cap);
            while let Some(chunk) = resp.chunk().await? {
                if buf.len().saturating_add(chunk.len()) > limit {
                    return Err(ApiError::FileTooLarge {
                        message: format!("download exceeds limit ({limit} bytes)"),
                    });
                }
                buf.extend_from_slice(&chunk);
            }
            Ok(buf)
        } else {
            let bytes = resp.bytes().await?;
            Ok(bytes.to_vec())
        }
    }
}

fn parse_presigned_url(raw: &str) -> Result<Url, ApiError> {
    let parsed = Url::parse(raw.trim())
        .map_err(|err| ApiError::InvalidConfig(format!("invalid presigned URL: {err}")))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(ApiError::InvalidConfig(format!(
            "unsupported presigned URL scheme `{}`",
            parsed.scheme()
        )));
    }
    Ok(parsed)
}

fn backoff_delay(attempt: u32) -> Duration {
    Duration::from_millis(250 * 2_u64.saturating_pow(attempt.min(6)))
}
