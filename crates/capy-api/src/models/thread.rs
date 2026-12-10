//! Thread domain models and thread mutation request types.

use serde::{Deserialize, Serialize};

use crate::models::captain::CaptainAvatar;
use crate::models::common::{
    DefaultedModel, DeviceTarget, MachineSize, ModelSelection, PullRequestAuthor, Visibility,
    default_on_null,
};
use crate::models::usage::ThreadUsage;

/// Execution status of a thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadStatus {
    Working,
    Waiting,
    Idle,
    Failed,
    Archived,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Category of an open ask blocking a thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadAskKind {
    Conversation,
    Environment,
    Mcp,
    Credits,
    Desktop,
    Feedback,
    Terminal,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Specific request subtype for an open ask.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadAskRequestKind {
    Conversation,
    Environment,
    Mcp,
    Credits,
    Desktop,
    Feedback,
    Terminal,
    Explore,
    DeviceMessage,
    DeviceExecution,
    ComputerUse,
    SlackUserRead,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Read-only state of the ask blocking a thread (`needsYou == true`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadAsk {
    pub key: String,
    pub kind: ThreadAskKind,
    #[serde(default)]
    pub request_kind: Option<ThreadAskRequestKind>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub cause_key: Option<String>,
}

/// Captain attribution embedded on a crew thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadCaptain {
    pub jam_id: String,
    pub name: String,
    #[serde(default)]
    pub avatar: Option<CaptainAvatar>,
}

/// Linked Linear issue summary embedded on a thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadLinearIssue {
    pub key: String,
    #[serde(default)]
    pub url: Option<String>,
}

/// Thread record returned by `/threads` endpoints.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    pub id: String,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub author_id: Option<String>,
    #[serde(default)]
    pub previous_author_id: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub title_custom: bool,
    pub status: ThreadStatus,
    pub archived: bool,
    #[serde(default)]
    pub last_model_id: Option<String>,
    #[serde(default)]
    pub model_default: Option<DefaultedModel>,
    #[serde(default)]
    pub queued_at: Option<String>,
    #[serde(default)]
    pub linear_issue: Option<ThreadLinearIssue>,
    #[serde(default)]
    pub pull_request_author: Option<PullRequestAuthor>,
    pub usage: ThreadUsage,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub last_activity_at: Option<String>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub has_unreads: bool,
    #[serde(default, deserialize_with = "default_on_null")]
    pub mention_count: i64,
    #[serde(default, deserialize_with = "default_on_null")]
    pub owed: bool,
    #[serde(default, deserialize_with = "default_on_null")]
    pub needs_you: bool,
    #[serde(default)]
    pub ask: Option<ThreadAsk>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub crew_needs_you: i64,
    #[serde(default, deserialize_with = "default_on_null")]
    pub participated: bool,
    #[serde(default, deserialize_with = "default_on_null")]
    pub crew_mention_count: i64,
    #[serde(default)]
    pub captain: Option<ThreadCaptain>,
    #[serde(default)]
    pub crew_count: Option<i64>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub member: bool,
    #[serde(default, deserialize_with = "default_on_null")]
    pub subscribed: bool,
    #[serde(default, deserialize_with = "default_on_null")]
    pub personal: bool,
    #[serde(default)]
    pub visibility: Option<Visibility>,
}

/// Automation paused when its standing thread is archived.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PausedAutomation {
    pub id: String,
    pub name: String,
}

/// Response returned by `POST /threads/{threadId}/archive`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadArchived {
    #[serde(flatten)]
    pub thread: Thread,
    #[serde(default)]
    pub automation: Option<PausedAutomation>,
}

/// Outcome of a bulk pin/unpin operation for one thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadOutcomeKind {
    Ok,
    NotFound,
    NotAllowed,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Per-thread result entry from `POST /threads/pin` or `POST /threads/unpin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadOutcome {
    pub thread_id: String,
    pub outcome: ThreadOutcomeKind,
}

/// Response returned by `POST /threads/pin` and `POST /threads/unpin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileThreadsResult {
    #[serde(default, deserialize_with = "default_on_null")]
    pub outcomes: Vec<ThreadOutcome>,
}

/// Write-only environment variable entry for `CreateThreadRequest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentVariableWrite {
    pub name: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Query parameters for `GET /threads`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListThreadsQuery {
    pub project_id: Option<String>,
    pub limit: Option<u32>,
    pub cursor: Option<String>,
}

/// Request payload for `POST /threads` (idempotent by `request_id`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateThreadRequest {
    pub request_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment_variables: Option<Vec<EnvironmentVariableWrite>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelSelection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine_size: Option<MachineSize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<DeviceTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<Visibility>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personal: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request_author: Option<PullRequestAuthor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captain_id: Option<String>,
}

impl CreateThreadRequest {
    /// Creates a `CreateThreadRequest` with a freshly generated `UUIDv4` `request_id`.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            request_id: uuid::Uuid::new_v4().to_string(),
            project_id: None,
            title: None,
            message: message.into(),
            environment_variables: None,
            model: None,
            machine_size: None,
            device: None,
            author_id: None,
            visibility: None,
            personal: None,
            pull_request_author: None,
            captain_id: None,
        }
    }
}

/// Request payload for `PATCH /threads/{threadId}`.
///
/// Passing `title: None` serializes `{"title": null}`, which clears a custom title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameThreadRequest {
    pub title: Option<String>,
}

/// Request payload for `PUT /threads/{threadId}/read`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReadThreadRequest<'a> {
    pub event_id: &'a str,
}

/// Request payload for `POST /threads/pin` and `POST /threads/unpin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PinThreadsRequest<'a> {
    pub thread_ids: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<&'a str>,
}
