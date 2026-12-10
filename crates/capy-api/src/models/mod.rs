//! Lenient domain request and response models for the Capy public API.

pub mod captain;
pub mod common;
pub mod file;
pub mod issue;
pub mod message;
pub mod model;
pub mod project;
pub mod review;
pub mod subagent;
pub mod thread;
pub mod usage;

pub use captain::{
    AddCrewRequest, Captain, CaptainAvatar, CaptainAvatarKind, CaptainDigest, CaptainDigestPath,
    CreateCaptainRequest, CrewRefusal,
};
pub use common::{
    DefaultedModel, DeviceTarget, DeviceWorkspace, MachineSize, ModelDefaultSkip,
    ModelDefaultSource, ModelModes, ModelSelection, PullRequestAuthor, ReasoningMode, Visibility,
};
pub use file::{
    AttachmentDownload, AttachmentSource, FileUploadTarget, MAX_FILE_BYTES, MAX_MESSAGE_BYTES,
    MessageFile, ThreadAttachment, ThreadAttachmentPage, UploadFileSpec, validate_upload_specs,
};
pub use issue::{
    CommentIssueRequest, CreateIssueRequest, Issue, IssueActor, IssueActorKind, IssueAssigneeInput,
    IssueComment, IssueDetail, IssueFile, IssueLabel, IssueLabelRef, IssueLinkRequest,
    IssuePriority, IssuePullRequest, IssuePullRequestState, IssueRelationKind, IssueState,
    IssueStateRef, IssueStateType, IssueStatusFilter, IssueThread, IssueTimelineEvent,
    IssueTimelineEventKind, ListIssuesQuery, UpdateIssueRequest,
};
pub use message::{
    AdmitReceipt, DeliveryMode, FeedbackRequest, FeedbackRequestState, Message, MessageAttachment,
    MessageAttachmentFile, MessageDriveReference, MessagePage, MessageSender,
    MessageSenderRelation, MessageSource, SendMessageRequest, ToolCallSummary,
};
pub use model::{ModelEntry, ModelListResponse, ModelRoute};
pub use project::{Project, ProjectRepo, ProjectRepoMode};
pub use review::{
    AnchorSide, FindingCategory, FindingConfidence, FindingKind, FindingSeverity, FindingState,
    FindingStatus, FindingStatusSource, FindingStatusUpdate, PullFinding, PullFindingGithubAnchor,
    PullFindingMemory, PullFindingTelemetry, PullReviewRound, PullReviewRoundMemory,
    PullReviewState, ReviewMemoryReason, ReviewMemorySelection, ReviewRoundStatus, ReviewStarted,
    ReviewTier, ReviewTrigger, StartReviewRequest, UpdateFindingStatusesRequest,
};
pub use subagent::{Subagent, SubagentPage, SubagentStatus};
pub use thread::{
    CreateThreadRequest, EnvironmentVariableWrite, FileThreadsResult, ListThreadsQuery,
    PausedAutomation, RenameThreadRequest, Thread, ThreadArchived, ThreadAsk, ThreadAskKind,
    ThreadAskRequestKind, ThreadCaptain, ThreadLinearIssue, ThreadOutcome, ThreadOutcomeKind,
    ThreadStatus,
};
pub use usage::{
    ThreadUsage, UsageBalance, UsageDimensions, UsageDollars, UsageGranularity, UsageGroupBy,
    UsageImageDollars, UsageItemType, UsageMemberDollars, UsageModelDollars, UsageReferenceDollars,
    UsageReport, UsageReportQuery, UsageSeriesItem, UsageSeriesPage, UsageSeriesQuery,
    UsageTokenTotals, UsageTotals,
};
