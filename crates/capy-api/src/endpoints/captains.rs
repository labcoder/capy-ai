//! Captain and crew management endpoints.

use crate::client::{CapyClient, RetryPolicy};
use crate::error::ApiError;
use crate::models::captain::{
    AddCrewRequest, Captain, CaptainDigest, CreateCaptainRequest, CrewList,
};
use crate::models::thread::Thread;
use crate::pagination::{Page, PageParams};

impl CapyClient {
    /// Lists Captains visible to the API key (`GET /captains`).
    pub async fn list_captains(&self, params: &PageParams) -> Result<Page<Captain>, ApiError> {
        let mut query = Vec::new();
        let limit_str = params.limit.map(|l| l.to_string());
        if let Some(ref limit) = limit_str {
            query.push(("limit", limit.as_str()));
        }
        if let Some(ref cursor) = params.cursor {
            query.push(("cursor", cursor.as_str()));
        }
        self.get_json(&["captains"], &query).await
    }

    /// Returns a single Captain by ID (`GET /captains/{captainId}`).
    pub async fn get_captain(&self, captain_id: &str) -> Result<Captain, ApiError> {
        self.get_json(&["captains", captain_id], &[]).await
    }

    /// Creates a Captain, idempotent by `request_id` (`POST /captains`).
    pub async fn create_captain(&self, req: &CreateCaptainRequest) -> Result<Captain, ApiError> {
        let retry = if req.request_id.is_empty() {
            RetryPolicy::Never
        } else {
            RetryPolicy::Idempotent
        };
        self.post_json(&["captains"], req, retry).await
    }

    /// Returns a Captain's Drive digest (`GET /captains/{captainId}/digest`).
    pub async fn get_captain_digest(&self, captain_id: &str) -> Result<CaptainDigest, ApiError> {
        self.get_json(&["captains", captain_id, "digest"], &[])
            .await
    }

    /// Lists all threads assigned to a Captain's crew (`GET /captains/{captainId}/crew`).
    pub async fn list_captain_crew(&self, captain_id: &str) -> Result<Vec<Thread>, ApiError> {
        let list: CrewList = self
            .get_json(&["captains", captain_id, "crew"], &[])
            .await?;
        Ok(list.items)
    }

    /// Adds a root thread to a Captain's crew (`POST /captains/{captainId}/crew`).
    pub async fn add_crew(
        &self,
        captain_id: &str,
        req: &AddCrewRequest,
    ) -> Result<Thread, ApiError> {
        self.post_json(&["captains", captain_id, "crew"], req, RetryPolicy::Never)
            .await
    }

    /// Removes a thread from a Captain's crew (`DELETE /captains/{captainId}/crew/{threadId}`).
    pub async fn remove_crew(&self, captain_id: &str, thread_id: &str) -> Result<Thread, ApiError> {
        self.delete_json(
            &["captains", captain_id, "crew", thread_id],
            RetryPolicy::Never,
        )
        .await
    }
}
