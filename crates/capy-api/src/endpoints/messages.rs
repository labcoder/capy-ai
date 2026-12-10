//! Thread messaging and interrupt endpoints.

use crate::client::{CapyClient, RetryPolicy};
use crate::error::ApiError;
use crate::models::message::{AdmitReceipt, MessagePage, SendMessageRequest};
use crate::pagination::TranscriptPageParams;

impl CapyClient {
    /// Lists a thread's transcript messages (`GET /threads/{threadId}/messages`).
    pub async fn list_messages(
        &self,
        thread_id: &str,
        params: &TranscriptPageParams,
    ) -> Result<MessagePage, ApiError> {
        let mut query = Vec::new();
        if let Some(ref after) = params.after {
            query.push(("after", after.as_str()));
        }
        if let Some(ref before) = params.before {
            query.push(("before", before.as_str()));
        }
        let limit_str = params.limit.map(|l| l.to_string());
        if let Some(ref limit) = limit_str {
            query.push(("limit", limit.as_str()));
        }
        self.get_json(&["threads", thread_id, "messages"], &query)
            .await
    }

    /// Sends a message to a thread (`POST /threads/{threadId}/message`).
    ///
    /// Retries on `429`/`503` only when `req.client_key` is populated and non-empty,
    /// reusing the exact same `clientKey` so server-side deduplication prevents duplicates.
    pub async fn send_message(
        &self,
        thread_id: &str,
        req: &SendMessageRequest,
    ) -> Result<AdmitReceipt, ApiError> {
        let retry = if req.client_key.as_deref().is_some_and(|k| !k.is_empty()) {
            RetryPolicy::Idempotent
        } else {
            RetryPolicy::Never
        };
        self.post_json(&["threads", thread_id, "message"], req, retry)
            .await
    }

    /// Interrupts an active turn on a thread (`POST /threads/{threadId}/interrupt`).
    pub async fn interrupt_thread(&self, thread_id: &str) -> Result<AdmitReceipt, ApiError> {
        self.post_empty(&["threads", thread_id, "interrupt"], RetryPolicy::Never)
            .await
    }
}
