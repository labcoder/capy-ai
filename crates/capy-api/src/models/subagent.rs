//! Read-only subagent domain models.

use serde::{Deserialize, Serialize};

use crate::models::usage::ThreadUsage;
use crate::pagination::Page;

/// Execution status of a subagent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubagentStatus {
    Working,
    Waiting,
    Idle,
    Done,
    Failed,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Read-only subagent record returned by `/subagents` endpoints.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Subagent {
    pub id: String,
    pub thread_id: String,
    pub parent_id: String,
    pub subagent_path: String,
    pub task_path: String,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    pub status: SubagentStatus,
    pub archived: bool,
    pub usage: ThreadUsage,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub last_activity_at: Option<String>,
}

/// Paginated list of subagents.
pub type SubagentPage = Page<Subagent>;
