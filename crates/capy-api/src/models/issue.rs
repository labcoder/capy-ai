//! Issue domain models, workflow states, labels, comments, timeline, and requests.

use serde::{Deserialize, Serialize};

use crate::models::common::{Visibility, default_on_null};
use crate::models::file::MessageFile;

/// Workflow category of an organization issue state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueStateType {
    Open,
    Closed,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Organization-configured issue workflow state returned by `GET /issue-states`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueState {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: IssueStateType,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub color: String,
    #[serde(default, deserialize_with = "default_on_null")]
    pub is_default: bool,
}

/// Compact issue state reference embedded on an issue record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueStateRef {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: IssueStateType,
}

/// Organization issue label returned by `GET /issue-labels`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueLabel {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
}

/// Compact issue label reference embedded on an issue record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueLabelRef {
    pub id: String,
    pub name: String,
}

/// Priority level of an issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssuePriority {
    Urgent,
    High,
    Normal,
    Low,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Kind of actor referenced on an issue or comment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueActorKind {
    User,
    Thread,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// User or thread actor on an issue, comment, or timeline event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueActor {
    pub kind: IssueActorKind,
    pub id: String,
    #[serde(default)]
    pub code: Option<String>,
}

/// Assignee selector sent when creating or updating an issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueAssigneeInput {
    pub kind: IssueActorKind,
    pub id: String,
}

/// Summary issue record returned by `GET /issues` and nested in issue details.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub id: String,
    pub code: String,
    pub number: i64,
    pub project_id: String,
    pub title: String,
    pub state: IssueStateRef,
    pub priority: IssuePriority,
    #[serde(default)]
    pub due_at: Option<String>,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub visibility: Option<Visibility>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub assignees: Vec<IssueActor>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub labels: Vec<IssueLabelRef>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub sub_issue_count: i64,
    #[serde(default, deserialize_with = "default_on_null")]
    pub closed_sub_issue_count: i64,
    #[serde(default, deserialize_with = "default_on_null")]
    pub open_blocker_count: i64,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub closed_at: Option<String>,
}

/// GitHub pull request state on a linked issue pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssuePullRequestState {
    Open,
    Draft,
    Merged,
    Closed,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// GitHub pull request linked to an issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssuePullRequest {
    pub repo_full_name: String,
    pub number: i64,
    pub state: IssuePullRequestState,
}

/// Capy thread linked to an issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueThread {
    pub id: String,
    #[serde(default)]
    pub code: Option<String>,
}

/// File attached to an issue description or comment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueFile {
    pub id: String,
    pub name: String,
    pub media_type: String,
    #[serde(default, deserialize_with = "default_on_null")]
    pub size_bytes: i64,
    #[serde(default)]
    pub comment_id: Option<String>,
}

/// Full issue record returned by `GET /issues/{code}`, `POST /issues`, `PATCH /issues/{code}`,
/// and link mutations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueDetail {
    pub id: String,
    pub code: String,
    pub number: i64,
    pub project_id: String,
    pub title: String,
    pub state: IssueStateRef,
    pub priority: IssuePriority,
    #[serde(default)]
    pub due_at: Option<String>,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub visibility: Option<Visibility>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub assignees: Vec<IssueActor>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub labels: Vec<IssueLabelRef>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub sub_issue_count: i64,
    #[serde(default, deserialize_with = "default_on_null")]
    pub closed_sub_issue_count: i64,
    #[serde(default, deserialize_with = "default_on_null")]
    pub open_blocker_count: i64,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub closed_at: Option<String>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub description: String,
    #[serde(default)]
    pub creator: Option<IssueActor>,
    #[serde(default)]
    pub parent: Option<Box<Issue>>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub sub_issues: Vec<Issue>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub pull_requests: Vec<IssuePullRequest>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub threads: Vec<IssueThread>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub files: Vec<IssueFile>,
}

/// Comment returned by `GET /issues/{code}/comments` and `POST /issues/{code}/comments`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueComment {
    pub id: String,
    #[serde(default)]
    pub parent_comment_id: Option<String>,
    #[serde(default)]
    pub reply_to_comment_id: Option<String>,
    pub author: IssueActor,
    #[serde(default, deserialize_with = "default_on_null")]
    pub body: String,
    pub created_at: String,
    #[serde(default)]
    pub edited_at: Option<String>,
}

/// Timeline event category on `GET /issues/{code}/timeline`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueTimelineEventKind {
    Created,
    StatusChanged,
    PriorityChanged,
    AssigneeChanged,
    TitleChanged,
    DescriptionEdited,
    ParentSet,
    SubIssueAdded,
    SubIssueRemoved,
    Linked,
    Unlinked,
    VisibilityChanged,
    StateChanged,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Relation type recorded on timeline relation events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueRelationKind {
    BlockedBy,
    Blocks,
    Related,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Chronological timeline event returned by `GET /issues/{code}/timeline`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueTimelineEvent {
    pub id: String,
    pub kind: IssueTimelineEventKind,
    #[serde(default)]
    pub actor: Option<IssueActor>,
    #[serde(default)]
    pub issue_code: Option<String>,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub added: Vec<IssueActor>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub removed: Vec<IssueActor>,
    #[serde(default)]
    pub issue: Option<String>,
    #[serde(default)]
    pub relation: Option<IssueRelationKind>,
    #[serde(default)]
    pub pull_request: Option<String>,
    #[serde(default)]
    pub thread: Option<IssueThread>,
    pub created_at: String,
}

/// Status filter parameter accepted by `GET /issues`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueStatusFilter {
    Open,
    Closed,
    All,
}

/// Query parameters for `GET /issues`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListIssuesQuery {
    pub project_id: Option<String>,
    pub status: Option<IssueStatusFilter>,
    pub state_ids: Vec<String>,
    pub priorities: Vec<IssuePriority>,
    pub search: Option<String>,
    pub limit: Option<u32>,
    pub cursor: Option<String>,
}

/// Request body for `POST /issues`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateIssueRequest {
    pub project_id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<IssuePriority>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignees: Option<Vec<IssueAssigneeInput>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_ids: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<Visibility>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<MessageFile>>,
}

impl CreateIssueRequest {
    /// Creates a minimal issue request for `project_id` and `title`.
    pub fn new(project_id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            project_id: project_id.into(),
            title: title.into(),
            description: None,
            state_id: None,
            priority: None,
            due_at: None,
            assignees: None,
            parent: None,
            label_ids: None,
            visibility: None,
            files: None,
        }
    }
}

/// Request body for `PATCH /issues/{code}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateIssueRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<IssuePriority>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignees: Option<Vec<IssueAssigneeInput>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_ids: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<Visibility>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<MessageFile>>,
}

/// Request body for `POST /issues/{code}/comments`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommentIssueRequest {
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<MessageFile>>,
}

/// Request body for `POST /issues/{code}/links` and `DELETE /issues/{code}/links`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueLinkRequest {
    #[serde(rename = "ref")]
    pub reference: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IssueStateList {
    #[serde(default, deserialize_with = "default_on_null")]
    pub items: Vec<IssueState>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IssueCommentList {
    #[serde(default, deserialize_with = "default_on_null")]
    pub items: Vec<IssueComment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IssueTimelineList {
    #[serde(default, deserialize_with = "default_on_null")]
    pub items: Vec<IssueTimelineEvent>,
}
