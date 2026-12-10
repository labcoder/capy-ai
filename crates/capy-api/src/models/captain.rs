//! Captain, digest, and crew management models.

use serde::{Deserialize, Serialize};

use crate::models::common::{
    DefaultedModel, ModelSelection, PullRequestAuthor, Visibility, default_on_null,
};
use crate::models::thread::{Thread, ThreadAsk, ThreadCaptain, ThreadLinearIssue, ThreadStatus};
use crate::models::usage::ThreadUsage;

/// Avatar kind for a Captain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptainAvatarKind {
    Preset,
    Emoji,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Visual avatar configuration for a Captain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptainAvatar {
    pub kind: CaptainAvatarKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library: Option<String>,
}

/// Captain thread record returned by `/captains` endpoints.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Captain {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub avatar: Option<CaptainAvatar>,
    #[serde(default)]
    pub description: Option<String>,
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

/// Drive file name backing a Captain digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptainDigestPath {
    #[serde(rename = "DIGEST.md")]
    Digest,
    #[serde(rename = "ONGOING.md")]
    Ongoing,
    #[serde(rename = "NOTES.md")]
    Notes,
    /// Forward-compatible fallback for unrecognized file paths.
    #[serde(untagged)]
    Unknown(String),
}

impl CaptainDigestPath {
    /// Returns the canonical filename string.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Digest => "DIGEST.md",
            Self::Ongoing => "ONGOING.md",
            Self::Notes => "NOTES.md",
            Self::Unknown(s) => s,
        }
    }
}

/// Digest snapshot returned by `GET /captains/{captainId}/digest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptainDigest {
    #[serde(default)]
    pub path: Option<CaptainDigestPath>,
    #[serde(default)]
    pub markdown: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

/// Request payload for `POST /captains` (idempotent by `request_id`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCaptainRequest {
    pub request_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelSelection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<CaptainAvatar>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_id: Option<String>,
}

impl CreateCaptainRequest {
    /// Creates a `CreateCaptainRequest` with a freshly generated `UUIDv4` `request_id`.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            request_id: uuid::Uuid::new_v4().to_string(),
            project_id: None,
            name: name.into(),
            brief: None,
            model: None,
            avatar: None,
            author_id: None,
        }
    }
}

/// Request payload for `POST /captains/{captainId}/crew`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddCrewRequest {
    pub thread_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm_access: Option<bool>,
}

impl AddCrewRequest {
    /// Creates a new `AddCrewRequest` without `confirm_access`.
    pub fn new(thread_id: impl Into<String>) -> Self {
        Self {
            thread_id: thread_id.into(),
            confirm_access: None,
        }
    }
}

/// Unpaged response envelope for `GET /captains/{captainId}/crew`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CrewList {
    pub items: Vec<Thread>,
}

/// Structured refusal reason returned on `409 capy/CrewRefused`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrewRefusal {
    NotFound,
    CrossOrg,
    NotRoot,
    Captain,
    Archived,
    Related,
    OwnerOutside,
    Widening,
    Narrowing,
    CrossProject,
    DeviceAccess,
    Moved,
    NotInCrew,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}
