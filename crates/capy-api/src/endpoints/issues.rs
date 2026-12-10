//! Issue, state, label, comment, timeline, and link endpoints.

use crate::client::{CapyClient, RetryPolicy};
use crate::error::ApiError;
use crate::models::issue::{
    CommentIssueRequest, CreateIssueRequest, Issue, IssueComment, IssueCommentList, IssueDetail,
    IssueLabel, IssueLinkRequest, IssuePriority, IssueState, IssueStateList, IssueStatusFilter,
    IssueTimelineEvent, IssueTimelineList, ListIssuesQuery, UpdateIssueRequest,
};
use crate::pagination::{Page, PageParams, collect_all};

impl CapyClient {
    /// Lists the organization's configured issue workflow states (`GET /issue-states`).
    pub async fn list_issue_states(&self) -> Result<Vec<IssueState>, ApiError> {
        let list: IssueStateList = self.get_json(&["issue-states"], &[]).await?;
        Ok(list.items)
    }

    /// Lists one cursor page of organization issue labels (`GET /issue-labels`).
    pub async fn list_issue_labels_page(
        &self,
        params: &PageParams,
    ) -> Result<Page<IssueLabel>, ApiError> {
        let mut query = Vec::new();
        let limit_str = params.limit.map(|l| l.to_string());
        if let Some(ref limit) = limit_str {
            query.push(("limit", limit.as_str()));
        }
        if let Some(ref cursor) = params.cursor {
            query.push(("cursor", cursor.as_str()));
        }
        self.get_json(&["issue-labels"], &query).await
    }

    /// Lists all organization issue labels across pages (`GET /issue-labels`).
    pub async fn list_issue_labels(&self) -> Result<Vec<IssueLabel>, ApiError> {
        collect_all(|cursor| async move {
            self.list_issue_labels_page(&PageParams {
                limit: Some(200),
                cursor,
            })
            .await
        })
        .await
    }

    /// Lists cursor-paginated issues with optional filters (`GET /issues`).
    pub async fn list_issues(&self, query: &ListIssuesQuery) -> Result<Page<Issue>, ApiError> {
        let mut params: Vec<(&str, String)> = Vec::new();
        if let Some(ref project_id) = query.project_id {
            params.push(("projectId", project_id.clone()));
        }
        if let Some(status) = query.status {
            let status_str = match status {
                IssueStatusFilter::Open => "open",
                IssueStatusFilter::Closed => "closed",
                IssueStatusFilter::All => "all",
            };
            params.push(("status", status_str.to_owned()));
        }
        for state_id in &query.state_ids {
            params.push(("stateIds", state_id.clone()));
        }
        for priority in &query.priorities {
            let prio_str = match priority {
                IssuePriority::Urgent => "urgent",
                IssuePriority::High => "high",
                IssuePriority::Normal => "normal",
                IssuePriority::Low => "low",
                IssuePriority::Unknown(raw) => raw.as_str(),
            };
            params.push(("priorities", prio_str.to_owned()));
        }
        if let Some(ref search) = query.search {
            params.push(("search", search.clone()));
        }
        if let Some(limit) = query.limit {
            params.push(("limit", limit.to_string()));
        }
        if let Some(ref cursor) = query.cursor {
            params.push(("cursor", cursor.clone()));
        }

        let refs: Vec<(&str, &str)> = params.iter().map(|(k, v)| (*k, v.as_str())).collect();
        self.get_json(&["issues"], &refs).await
    }

    /// Returns full details for an issue by code (`GET /issues/{code}`).
    pub async fn get_issue(&self, code: &str) -> Result<IssueDetail, ApiError> {
        self.get_json(&["issues", code], &[]).await
    }

    /// Creates a new issue (`POST /issues`).
    pub async fn create_issue(&self, req: &CreateIssueRequest) -> Result<IssueDetail, ApiError> {
        self.post_json(&["issues"], req, RetryPolicy::Never).await
    }

    /// Updates an issue (`PATCH /issues/{code}`).
    pub async fn update_issue(
        &self,
        code: &str,
        req: &UpdateIssueRequest,
    ) -> Result<IssueDetail, ApiError> {
        self.patch_json(&["issues", code], req, RetryPolicy::Never)
            .await
    }

    /// Lists all comments on an issue (`GET /issues/{code}/comments`).
    pub async fn list_issue_comments(&self, code: &str) -> Result<Vec<IssueComment>, ApiError> {
        let list: IssueCommentList = self.get_json(&["issues", code, "comments"], &[]).await?;
        Ok(list.items)
    }

    /// Posts a comment on an issue (`POST /issues/{code}/comments`).
    pub async fn comment_on_issue(
        &self,
        code: &str,
        req: &CommentIssueRequest,
    ) -> Result<IssueComment, ApiError> {
        self.post_json(&["issues", code, "comments"], req, RetryPolicy::Never)
            .await
    }

    /// Lists chronological timeline events for an issue (`GET /issues/{code}/timeline`).
    pub async fn list_issue_timeline(
        &self,
        code: &str,
    ) -> Result<Vec<IssueTimelineEvent>, ApiError> {
        let list: IssueTimelineList = self.get_json(&["issues", code, "timeline"], &[]).await?;
        Ok(list.items)
    }

    /// Links a GitHub pull request or Capy thread to an issue (`POST /issues/{code}/links`).
    pub async fn link_issue(&self, code: &str, reference: &str) -> Result<IssueDetail, ApiError> {
        let req = IssueLinkRequest {
            reference: reference.to_owned(),
        };
        self.post_json(&["issues", code, "links"], &req, RetryPolicy::Never)
            .await
    }

    /// Unlinks a GitHub pull request or Capy thread from an issue (`DELETE /issues/{code}/links`).
    pub async fn unlink_issue(&self, code: &str, reference: &str) -> Result<IssueDetail, ApiError> {
        let req = IssueLinkRequest {
            reference: reference.to_owned(),
        };
        self.delete_json_body(&["issues", code, "links"], &req, RetryPolicy::Never)
            .await
    }
}
