//! Read-only subagent endpoints.

use crate::client::CapyClient;
use crate::error::ApiError;
use crate::models::message::MessagePage;
use crate::models::subagent::{Subagent, SubagentPage};
use crate::pagination::ForwardPageParams;

impl CapyClient {
    /// Lists a thread's read-only subagent tree (`GET /threads/{threadId}/subagents`).
    pub async fn list_subagents(
        &self,
        thread_id: &str,
        params: &ForwardPageParams,
    ) -> Result<SubagentPage, ApiError> {
        let mut query = Vec::new();
        if let Some(ref after) = params.after {
            query.push(("after", after.as_str()));
        }
        let limit_str = params.limit.map(|l| l.to_string());
        if let Some(ref limit) = limit_str {
            query.push(("limit", limit.as_str()));
        }
        self.get_json(&["threads", thread_id, "subagents"], &query)
            .await
    }

    /// Returns one read-only subagent by ID (`GET /subagents/{subagentId}`).
    pub async fn get_subagent(&self, subagent_id: &str) -> Result<Subagent, ApiError> {
        self.get_json(&["subagents", subagent_id], &[]).await
    }

    /// Lists a subagent's committed transcript messages (`GET /subagents/{subagentId}/messages`).
    pub async fn list_subagent_messages(
        &self,
        subagent_id: &str,
        params: &ForwardPageParams,
    ) -> Result<MessagePage, ApiError> {
        let mut query = Vec::new();
        if let Some(ref after) = params.after {
            query.push(("after", after.as_str()));
        }
        let limit_str = params.limit.map(|l| l.to_string());
        if let Some(ref limit) = limit_str {
            query.push(("limit", limit.as_str()));
        }
        self.get_json(&["subagents", subagent_id, "messages"], &query)
            .await
    }
}
