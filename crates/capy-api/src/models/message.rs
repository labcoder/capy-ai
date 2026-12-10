//! Transcript message, delivery mode, and admit receipt models.

use serde::{Deserialize, Serialize};

use crate::models::common::{
    DefaultedModel, ModelSelection, PullRequestAuthor, default_on_null, lenient_f64,
    lenient_opt_f64,
};
use crate::models::file::MessageFile;

/// Author kind of a transcript entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageSource {
    User,
    Assistant,
    Tool,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// State of a feedback request embedded on a tool transcript row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackRequestState {
    Proposed,
    Sent,
    Declined,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Feedback tool proposal metadata on a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedbackRequest {
    pub tool_call_id: String,
    pub state: FeedbackRequestState,
}

/// Individual tool call summary attached to a `tool` transcript row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallSummary {
    pub tool: String,
    #[serde(with = "lenient_f64")]
    pub duration_ms: f64,
}

/// Sender relationship when an agent sends a message to another thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageSenderRelation {
    Parent,
    Ancestor,
    Captain,
    Peer,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Agent sender attribution on a `user` transcript message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageSender {
    pub id: String,
    pub relation: MessageSenderRelation,
}

/// File metadata nested inside a transcript message attachment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageAttachmentFile {
    pub file_id: String,
    pub name: String,
    pub media_type: String,
    #[serde(with = "lenient_f64")]
    pub size_bytes: f64,
    #[serde(default)]
    pub preview: Option<bool>,
    #[serde(default, with = "lenient_opt_f64")]
    pub preview_bytes: Option<f64>,
    #[serde(default, with = "lenient_opt_f64")]
    pub width: Option<f64>,
    #[serde(default, with = "lenient_opt_f64")]
    pub height: Option<f64>,
    #[serde(default)]
    pub page_count: Option<i64>,
    #[serde(default)]
    pub source_path: Option<String>,
    #[serde(default)]
    pub content_sha: Option<String>,
    #[serde(default)]
    pub transcript: Option<String>,
}

/// Attachment entry on a transcript message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageAttachment {
    pub file: MessageAttachmentFile,
    #[serde(default)]
    pub title: Option<String>,
}

/// Capy Drive reference delivered alongside an assistant message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageDriveReference {
    pub location: String,
    pub path: String,
    pub version: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default, with = "lenient_opt_f64")]
    pub size_bytes: Option<f64>,
    #[serde(default)]
    pub file_id: Option<String>,
    #[serde(default)]
    pub root: Option<String>,
}

/// A single transcript entry from `GET /threads/{id}/messages` or `/subagents/{id}/messages`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: String,
    pub source: MessageSource,
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub feedback_request: Option<FeedbackRequest>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub calls: Vec<ToolCallSummary>,
    pub text: String,
    #[serde(default)]
    pub author_name: Option<String>,
    #[serde(default)]
    pub sender: Option<MessageSender>,
    #[serde(default)]
    pub client_key: Option<String>,
    #[serde(default)]
    pub edit_of: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub model_default: Option<DefaultedModel>,
    #[serde(default)]
    pub call_id: Option<String>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub attachments: Vec<MessageAttachment>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub references: Vec<MessageDriveReference>,
    pub created_at: String,
}

/// Bidirectional transcript page returned by `GET /threads/{threadId}/messages`
/// and forward-only page returned by `GET /subagents/{subagentId}/messages`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessagePage {
    pub items: Vec<Message>,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub before_cursor: Option<String>,
}

/// Delivery semantics when sending a message to a working thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryMode {
    Steer,
    Interrupt,
    Queue,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Request payload for `POST /threads/{threadId}/message`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendMessageRequest {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<MessageFile>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelSelection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery: Option<DeliveryMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit_of: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request_author: Option<PullRequestAuthor>,
}

impl SendMessageRequest {
    /// Creates a `SendMessageRequest` with a freshly generated `UUIDv4` `client_key`
    /// so retries deduplicate safely on the server.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            files: None,
            model: None,
            delivery: None,
            client_key: Some(uuid::Uuid::new_v4().to_string()),
            edit_of: None,
            switch_to: None,
            pull_request_author: None,
        }
    }
}

/// Receipt returned by `POST /threads/{id}/message` and `POST /threads/{id}/interrupt`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdmitReceipt {
    pub id: String,
    pub deduped: bool,
}
