//! Pull request review and finding triage endpoints.

use crate::client::{CapyClient, RetryPolicy};
use crate::error::ApiError;
use crate::models::review::{
    PullReviewState, ReviewStarted, StartReviewRequest, UpdateFindingStatusesRequest,
};

impl CapyClient {
    /// Starts a code review round on a GitHub pull request (`POST /reviews`).
    pub async fn start_review(&self, req: &StartReviewRequest) -> Result<ReviewStarted, ApiError> {
        let retry = if req
            .idempotency_key
            .as_deref()
            .is_some_and(|k| !k.is_empty())
        {
            RetryPolicy::Idempotent
        } else {
            RetryPolicy::Never
        };
        self.post_json(&["reviews"], req, retry).await
    }

    /// Returns the latest review state for a GitHub pull request (`GET /reviews/pulls`),
    /// returning `Ok(None)` gracefully when the server responds with `200 null`.
    pub async fn get_pull_request_review(
        &self,
        repo: &str,
        pr_number: u64,
    ) -> Result<Option<PullReviewState>, ApiError> {
        let pr_str = pr_number.to_string();
        self.get_json(
            &["reviews", "pulls"],
            &[("repo", repo), ("prNumber", pr_str.as_str())],
        )
        .await
    }

    /// Updates triage statuses for up to 100 review findings (`POST /reviews/findings/status`).
    pub async fn update_finding_statuses(
        &self,
        req: &UpdateFindingStatusesRequest,
    ) -> Result<PullReviewState, ApiError> {
        self.post_json(&["reviews", "findings", "status"], req, RetryPolicy::Never)
            .await
    }
}
