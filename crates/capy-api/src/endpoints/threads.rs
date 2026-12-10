//! Thread lifecycle and housekeeping endpoints.

use crate::client::{CapyClient, RetryPolicy};
use crate::error::ApiError;
use crate::models::thread::{
    CreateThreadRequest, FileThreadsResult, ListThreadsQuery, PinThreadsRequest, ReadThreadRequest,
    RenameThreadRequest, Thread, ThreadArchived,
};
use crate::pagination::Page;

impl CapyClient {
    /// Lists threads, optionally scoped to `project_id`, with cursor pagination (`GET /threads`).
    pub async fn list_threads(&self, query: &ListThreadsQuery) -> Result<Page<Thread>, ApiError> {
        let mut params = Vec::new();
        if let Some(ref project_id) = query.project_id {
            params.push(("projectId", project_id.as_str()));
        }
        let limit_str = query.limit.map(|l| l.to_string());
        if let Some(ref limit) = limit_str {
            params.push(("limit", limit.as_str()));
        }
        if let Some(ref cursor) = query.cursor {
            params.push(("cursor", cursor.as_str()));
        }
        self.get_json(&["threads"], &params).await
    }

    /// Returns a thread by canonical `jam_...` ID (`GET /threads/{threadId}`).
    pub async fn get_thread(&self, thread_id: &str) -> Result<Thread, ApiError> {
        self.get_json(&["threads", thread_id], &[]).await
    }

    /// Creates a thread with an initial message, idempotent by `request_id` (`POST /threads`).
    pub async fn create_thread(&self, req: &CreateThreadRequest) -> Result<Thread, ApiError> {
        let retry = if req.request_id.is_empty() {
            RetryPolicy::Never
        } else {
            RetryPolicy::Idempotent
        };
        self.post_json(&["threads"], req, retry).await
    }

    /// Sets or clears a thread's custom title (`PATCH /threads/{threadId}`).
    pub async fn rename_thread(
        &self,
        thread_id: &str,
        req: &RenameThreadRequest,
    ) -> Result<Thread, ApiError> {
        self.patch_json(&["threads", thread_id], req, RetryPolicy::Never)
            .await
    }

    /// Regenerates an automatic title for a thread (`POST /threads/{threadId}/regenerate-title`).
    pub async fn regenerate_thread_title(&self, thread_id: &str) -> Result<Thread, ApiError> {
        self.post_empty(
            &["threads", thread_id, "regenerate-title"],
            RetryPolicy::Never,
        )
        .await
    }

    /// Archives a thread and pauses any standing automation (`POST /threads/{threadId}/archive`).
    pub async fn archive_thread(&self, thread_id: &str) -> Result<ThreadArchived, ApiError> {
        self.post_empty(&["threads", thread_id, "archive"], RetryPolicy::Never)
            .await
    }

    /// Restores an archived thread (`POST /threads/{threadId}/unarchive`).
    pub async fn unarchive_thread(&self, thread_id: &str) -> Result<Thread, ApiError> {
        self.post_empty(&["threads", thread_id, "unarchive"], RetryPolicy::Never)
            .await
    }

    /// Advances the caller's read marker to `event_id` (`PUT /threads/{threadId}/read`).
    pub async fn mark_thread_read(
        &self,
        thread_id: &str,
        event_id: &str,
    ) -> Result<Thread, ApiError> {
        let req = ReadThreadRequest { event_id };
        self.put_json(&["threads", thread_id, "read"], &req, RetryPolicy::Never)
            .await
    }

    /// Marks a thread as unread for the caller (`PUT /threads/{threadId}/unread`).
    pub async fn mark_thread_unread(&self, thread_id: &str) -> Result<Thread, ApiError> {
        self.put_empty(&["threads", thread_id, "unread"], RetryPolicy::Never)
            .await
    }

    /// Pins one or more threads to a member's sidebar board (`POST /threads/pin`).
    pub async fn pin_threads(
        &self,
        thread_ids: &[String],
        user_id: Option<&str>,
    ) -> Result<FileThreadsResult, ApiError> {
        let req = PinThreadsRequest {
            thread_ids,
            user_id,
        };
        self.post_json(&["threads", "pin"], &req, RetryPolicy::Never)
            .await
    }

    /// Unpins one or more threads from a member's sidebar board (`POST /threads/unpin`).
    pub async fn unpin_threads(
        &self,
        thread_ids: &[String],
        user_id: Option<&str>,
    ) -> Result<FileThreadsResult, ApiError> {
        let req = PinThreadsRequest {
            thread_ids,
            user_id,
        };
        self.post_json(&["threads", "unpin"], &req, RetryPolicy::Never)
            .await
    }

    /// Subscribes the caller to a thread (`POST /threads/{threadId}/subscribe`).
    pub async fn subscribe_thread(&self, thread_id: &str) -> Result<Thread, ApiError> {
        self.post_empty(&["threads", thread_id, "subscribe"], RetryPolicy::Never)
            .await
    }

    /// Unsubscribes the caller from a thread (`POST /threads/{threadId}/unsubscribe`).
    pub async fn unsubscribe_thread(&self, thread_id: &str) -> Result<Thread, ApiError> {
        self.post_empty(&["threads", thread_id, "unsubscribe"], RetryPolicy::Never)
            .await
    }

    /// Transfers ownership of a thread to the authenticated human user (`POST /threads/{threadId}/takeover`).
    pub async fn takeover_thread(&self, thread_id: &str) -> Result<Thread, ApiError> {
        self.post_empty(&["threads", thread_id, "takeover"], RetryPolicy::Never)
            .await
    }
}
