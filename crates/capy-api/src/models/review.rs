//! Pull request review and finding triage domain models.

use serde::{Deserialize, Serialize};

use crate::models::common::{ReasoningMode, default_on_null, lenient_opt_f64};

/// Review tier configured for a review round.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewTier {
    Low,
    Medium,
    High,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Memory selection mode used for a review round.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewMemorySelection {
    Index,
    Paths,
    Select,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Lifecycle status of a pull request review round.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewRoundStatus {
    Pending,
    Running,
    Completed,
    Failed,
    Stale,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Trigger that started a pull request review round.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewTrigger {
    Automatic,
    Manual,
    ForceRefresh,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Reason why repository memory was unavailable for a review round.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewMemoryReason {
    NoProject,
    SeveralProjects,
    MemoryOff,
    Empty,
    Fork,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Finding classification kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    Issue,
    Note,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Severity level of a review finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingSeverity {
    Low,
    Medium,
    High,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Confidence level of a review finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingConfidence {
    Confirmed,
    Investigate,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Category of a review finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingCategory {
    Bug,
    Risk,
    Maintainability,
    Refactor,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Triage status of a review finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingStatus {
    Open,
    Resolved,
    Irrelevant,
}

/// Leniently decoded triage status of a review finding (with `Unknown` fallback).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingState {
    Open,
    Resolved,
    Irrelevant,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Actor source that last updated a finding's triage status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingStatusSource {
    Review,
    Jam,
    User,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// GitHub diff side on a finding anchor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum AnchorSide {
    Left,
    Right,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Request body for `POST /reviews`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartReviewRequest {
    pub repo: String,
    pub pr_number: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force_refresh: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<ReasoningMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<ReviewTier>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_sha: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_selection: Option<ReviewMemorySelection>,
}

impl StartReviewRequest {
    /// Creates a review request for `repo` and `pr_number`.
    pub fn new(repo: impl Into<String>, pr_number: u64) -> Self {
        Self {
            repo: repo.into(),
            pr_number,
            idempotency_key: None,
            force_refresh: None,
            source_thread_id: None,
            model: None,
            effort: None,
            tier: None,
            shadow: None,
            head_sha: None,
            project_id: None,
            memory_selection: None,
        }
    }
}

/// Response returned by `POST /reviews`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewStarted {
    pub review_id: String,
    pub request_id: String,
    pub thread_id: String,
    pub head_sha: String,
    #[serde(default, deserialize_with = "default_on_null")]
    pub adopted: bool,
    #[serde(default, deserialize_with = "default_on_null")]
    pub source_recorded: bool,
}

/// Memory volume reference attached to a review round.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullReviewRoundMemory {
    pub project_id: String,
    pub volume_id: String,
    pub version_id: String,
}

/// Single review round inside `PullReviewState`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullReviewRound {
    pub request_id: String,
    #[serde(default)]
    pub tier: Option<ReviewTier>,
    #[serde(default)]
    pub baseline_sha: Option<String>,
    pub status: ReviewRoundStatus,
    pub trigger: ReviewTrigger,
    #[serde(default, with = "lenient_opt_f64")]
    pub github_review_id: Option<f64>,
    #[serde(default)]
    pub title: Option<String>,
    pub head_sha: String,
    #[serde(default)]
    pub failure_reason: Option<String>,
    #[serde(default)]
    pub failure_message: Option<String>,
    #[serde(default)]
    pub memory: Option<PullReviewRoundMemory>,
    #[serde(default)]
    pub memory_reason: Option<ReviewMemoryReason>,
    #[serde(default)]
    pub memory_selection: Option<ReviewMemorySelection>,
    pub created_at: String,
    #[serde(default)]
    pub settled_at: Option<String>,
}

/// Memory document attribution on a finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullFindingMemory {
    pub volume_id: String,
    pub version_id: String,
    pub path: String,
    pub title: String,
}

/// Telemetry window annotation on a finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullFindingTelemetry {
    #[serde(default)]
    pub window: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

/// GitHub inline diff anchor on a finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullFindingGithubAnchor {
    pub head_sha: String,
    pub file: String,
    #[serde(default)]
    pub line: Option<i64>,
    #[serde(default)]
    pub start_line: Option<i64>,
    pub side: AnchorSide,
    #[serde(default, deserialize_with = "default_on_null")]
    pub outdated: bool,
}

/// Review finding returned inside `PullReviewState`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullFinding {
    pub id: String,
    #[serde(default)]
    pub rule_id: Option<String>,
    #[serde(default)]
    pub memory: Option<PullFindingMemory>,
    #[serde(default)]
    pub telemetry: Option<PullFindingTelemetry>,
    pub request_id: String,
    pub observing_head_sha: String,
    #[serde(default)]
    pub github_anchor: Option<PullFindingGithubAnchor>,
    pub kind: FindingKind,
    #[serde(default)]
    pub severity: Option<FindingSeverity>,
    #[serde(default)]
    pub confidence: Option<FindingConfidence>,
    #[serde(default)]
    pub category: Option<FindingCategory>,
    pub summary: String,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub suggestion: Option<String>,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub line: Option<i64>,
    #[serde(default)]
    pub start_line: Option<i64>,
    #[serde(default)]
    pub files: Option<Vec<String>>,
    pub status: FindingState,
    #[serde(default)]
    pub status_source: Option<FindingStatusSource>,
    #[serde(default)]
    pub status_reason: Option<String>,
    #[serde(default, with = "lenient_opt_f64")]
    pub github_comment_id: Option<f64>,
    #[serde(default)]
    pub github_comment_url: Option<String>,
    #[serde(default)]
    pub human_resolved_at: Option<String>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub github_delivery_expired: bool,
    #[serde(default)]
    pub human_resolved_by: Option<String>,
    #[serde(default)]
    pub human_resolved_head_sha: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Pull request review state returned by `GET /reviews/pulls` and `POST /reviews/findings/status`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullReviewState {
    pub thread_id: String,
    #[serde(default)]
    pub reviewed_head_sha: Option<String>,
    #[serde(default)]
    pub current_request_id: Option<String>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub rounds: Vec<PullReviewRound>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub findings: Vec<PullFinding>,
}

/// One finding triage update sent to `POST /reviews/findings/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FindingStatusUpdate {
    pub finding_id: String,
    pub status: FindingStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Request body for `POST /reviews/findings/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateFindingStatusesRequest {
    pub repo: String,
    pub pr_number: u64,
    pub updates: Vec<FindingStatusUpdate>,
}
