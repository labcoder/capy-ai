//! Lenient domain request and response models for the Capy public API.

pub mod captain;
pub mod common;
pub mod file;
pub mod message;
pub mod project;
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
pub use message::{
    AdmitReceipt, DeliveryMode, FeedbackRequest, FeedbackRequestState, Message, MessageAttachment,
    MessageAttachmentFile, MessageDriveReference, MessagePage, MessageSender,
    MessageSenderRelation, MessageSource, SendMessageRequest, ToolCallSummary,
};
pub use project::{Project, ProjectRepo, ProjectRepoMode};
pub use subagent::{Subagent, SubagentPage, SubagentStatus};
pub use thread::{
    CreateThreadRequest, EnvironmentVariableWrite, FileThreadsResult, ListThreadsQuery,
    PausedAutomation, RenameThreadRequest, Thread, ThreadArchived, ThreadAsk, ThreadAskKind,
    ThreadAskRequestKind, ThreadCaptain, ThreadLinearIssue, ThreadOutcome, ThreadOutcomeKind,
    ThreadStatus,
};
pub use usage::{ThreadUsage, UsageBalance, UsageTotals};
