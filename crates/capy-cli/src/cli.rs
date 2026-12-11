//! Command-line surface for capy: flags, help text, and argument parsing.

use std::path::PathBuf;

use capy_api::models::{DeliveryMode, FindingStatus, IssuePriority, ReasoningMode, ThreadStatus};
use clap::{Parser, Subcommand, ValueEnum};

/// An unofficial CLI and TUI for Capy (running bare `capy` opens Mission Control on a TTY).
#[derive(Debug, Parser)]
#[command(name = "capy", version, about)]
#[allow(clippy::struct_excessive_bools)]
pub struct Args {
    /// Output JSON (single document for finite commands, NDJSON for streams).
    #[arg(short = 'j', long, global = true)]
    pub json: bool,

    /// Output canonical resource IDs only, one per line.
    #[arg(short = 'q', long, global = true)]
    pub quiet: bool,

    /// Disable OSC terminal escape sequences (7501, 7577, 8, 52).
    #[arg(long, global = true)]
    pub no_osc: bool,

    /// Disable ANSI color output.
    #[arg(long, global = true)]
    pub no_color: bool,

    /// Override the Capy API base URL (takes precedence over `CAPY_API_BASE_URL` and config).
    #[arg(long, global = true, value_name = "URL")]
    pub api_url: Option<String>,

    /// Per-read HTTP socket timeout in seconds (must be >= 1).
    #[arg(long, global = true, value_name = "SECS")]
    pub timeout: Option<u64>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

impl Command {
    /// Default `capy tui` invocation launched when bare `capy` runs on an interactive TTY.
    #[must_use]
    pub const fn default_tui() -> Self {
        Self::Tui {
            project: None,
            captain: None,
            thread: None,
            view: TuiViewArg::Captains,
            reduced_motion: false,
            no_mouse: false,
            images: None,
            compact: false,
            theme: None,
            no_splash: false,
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Open full-screen Mission Control (Captains, crew tree, live chat, and inbox).
    Tui {
        /// Scope view to a project (code or ID).
        #[arg(long)]
        project: Option<String>,
        /// Pre-select a Captain by ID (jam_...) or unambiguous name.
        #[arg(long)]
        captain: Option<String>,
        /// Pre-select a specific thread ID (jam_...).
        #[arg(long)]
        thread: Option<String>,
        /// Initial Mission Control view (captains, inbox, overview, or map).
        #[arg(long, value_enum, default_value_t = TuiViewArg::Captains)]
        view: TuiViewArg,
        /// Disable tachyonfx transitions and the breathing streaming rail.
        #[arg(long)]
        reduced_motion: bool,
        /// Start with SGR mouse capture released for native text selection.
        #[arg(long)]
        no_mouse: bool,
        /// Inline image preview protocol (auto, kitty, halfblocks, dither, or off; also honors `CAPY_IMAGES`).
        #[arg(long, value_enum)]
        images: Option<ImageModeArg>,
        /// Use compact spacing and full-width transcript layout (overrides `[ui] density`).
        #[arg(long)]
        compact: bool,
        /// Color theme preset (overrides `[ui] theme`).
        #[arg(long, value_enum)]
        theme: Option<ThemePresetArg>,
        /// Skip the startup Capy Bayer-dithered welcome splash (also honors `CAPY_NO_SPLASH=1`).
        #[arg(long)]
        no_splash: bool,
    },

    /// Open an interactive live TUI pane for a single thread.
    Attach {
        /// Target thread ID (jam_...).
        thread_id: String,
        /// Start with the subagents drawer expanded.
        #[arg(long)]
        subagents: bool,
        /// Disable tachyonfx transitions and the breathing streaming rail.
        #[arg(long)]
        reduced_motion: bool,
        /// Start with SGR mouse capture released for native text selection.
        #[arg(long)]
        no_mouse: bool,
        /// Inline image preview protocol (auto, kitty, halfblocks, dither, or off; also honors `CAPY_IMAGES`).
        #[arg(long, value_enum)]
        images: Option<ImageModeArg>,
        /// Use compact spacing and full-width transcript layout (overrides `[ui] density`).
        #[arg(long)]
        compact: bool,
        /// Color theme preset (overrides `[ui] theme`).
        #[arg(long, value_enum)]
        theme: Option<ThemePresetArg>,
    },

    /// Authenticate and manage stored API credentials.
    Auth {
        #[command(subcommand)]
        command: AuthCommand,
    },

    /// Inspect and update local CLI configuration.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },

    /// Install, remove, or inspect Rex Lua integration.
    Rex {
        #[command(subcommand)]
        command: RexCommand,
    },

    /// Check configuration, API authentication, terminal capabilities, and Rex availability.
    Doctor,

    /// List and inspect Capy projects.
    Projects {
        #[command(subcommand)]
        command: ProjectsCommand,
    },

    /// Manage Captains, digests, and Captain crews.
    Captains {
        #[command(subcommand)]
        command: CaptainsCommand,
    },

    /// List, create, inspect, and manage threads.
    Threads {
        #[command(subcommand)]
        command: ThreadsCommand,
    },

    /// Send a message to a thread.
    Send {
        /// Target thread ID (jam_...).
        thread_id: String,
        /// Message body text.
        message: String,
        /// Delivery mode when the thread is currently working.
        #[arg(long, value_enum, default_value_t = DeliveryArg::Steer)]
        delivery: DeliveryArg,
        /// Attach one or more local files (max 250 MiB/file, 2 GiB total).
        #[arg(long = "file", value_name = "PATH")]
        files: Vec<PathBuf>,
        /// Override model ID for this message.
        #[arg(long)]
        model: Option<String>,
        /// Reasoning effort mode (requires --model).
        #[arg(long, value_enum, requires = "model")]
        reasoning: Option<ReasoningArg>,
        /// Stream until the resulting run finishes (cannot be used with --delivery queue).
        #[arg(long)]
        wait: bool,
    },

    /// Interrupt an active turn on a thread.
    Interrupt {
        /// Target thread ID (jam_...).
        thread_id: String,
    },

    /// Fetch transcript messages for a thread.
    Messages {
        /// Target thread ID (jam_...).
        thread_id: String,
        /// Maximum number of messages to return.
        #[arg(long)]
        limit: Option<u32>,
        /// Fetch messages before this cursor.
        #[arg(long)]
        before: Option<String>,
        /// Fetch messages after this cursor.
        #[arg(long)]
        after: Option<String>,
    },

    /// Stream live thread events over SSE.
    Tail {
        /// Target thread ID (jam_...).
        thread_id: String,
        /// Exit once the active run settles (10 = needsYou, 11 = failed).
        #[arg(long)]
        until_run: bool,
        /// Include subagent status updates in output.
        #[arg(long)]
        subagents: bool,
        /// Start streaming after this cursor instead of fetching the tail page first.
        #[arg(long)]
        since: Option<String>,
    },

    /// Inspect and stream thread subagents.
    Subagents {
        #[command(subcommand)]
        command: SubagentsCommand,
    },

    /// List and download thread attachments.
    Attachments {
        #[command(subcommand)]
        command: AttachmentsCommand,
    },

    /// List, inspect, create, update, comment, and link issues.
    Issues {
        #[command(subcommand)]
        command: IssuesCommand,
    },

    /// Start, inspect, and triage pull request code reviews.
    Reviews {
        #[command(subcommand)]
        command: ReviewsCommand,
    },

    /// List available models, billing routes, and reasoning modes.
    Models {
        #[command(subcommand)]
        command: ModelsCommand,
    },

    /// Inspect organization usage reports, time series, and credit balance.
    Usage {
        #[command(subcommand)]
        command: Option<UsageCommand>,
        /// Start of UTC window (ISO-8601 timestamp or YYYY-MM-DD).
        #[arg(long)]
        from: Option<String>,
        /// End of UTC window (ISO-8601 timestamp or YYYY-MM-DD).
        #[arg(long)]
        to: Option<String>,
        /// Group usage breakdown by dimension.
        #[arg(long, value_enum)]
        by: Option<UsageByArg>,
        /// Scope series usage to a project code or ID.
        #[arg(long)]
        project: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum AuthCommand {
    /// Store an API key in config.toml after verifying it against GET /projects.
    Login {
        /// Read the API key from stdin instead of prompting interactively.
        #[arg(long)]
        key_stdin: bool,
    },
    /// Verify the active API key and optionally check organization credit balance.
    Status,
    /// Remove the stored API key from config.toml.
    Logout,
}

#[derive(Debug, Subcommand)]
pub enum ConfigCommand {
    /// Print the active config.toml path.
    Path,
    /// Display effective configuration (API key redacted).
    Show,
    /// Update a configuration setting (`default_project`, `base_url`).
    Set {
        /// Setting key (`default_project` or `base_url`).
        key: String,
        /// New value (empty string clears optional settings).
        value: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum RexCommand {
    /// Install managed capy.lua and the init.lua setup block for Rex.
    Install {
        /// Override Rex configuration directory.
        #[arg(long, value_name = "DIR")]
        path: Option<PathBuf>,
        /// Apply changes without interactive confirmation.
        #[arg(long)]
        yes: bool,
        /// Overwrite user-modified capy.lua.
        #[arg(long)]
        force: bool,
        /// Preview planned changes without writing files.
        #[arg(long)]
        dry_run: bool,
        /// Print bundled capy.lua to stdout without touching disk.
        #[arg(long)]
        print: bool,
    },
    /// Remove managed capy.lua and strip the capy-ai block from init.lua.
    Uninstall {
        /// Override Rex configuration directory.
        #[arg(long, value_name = "DIR")]
        path: Option<PathBuf>,
        /// Apply changes without interactive confirmation.
        #[arg(long)]
        yes: bool,
        /// Remove capy.lua even if modified by hand.
        #[arg(long)]
        force: bool,
        /// Preview planned removals without modifying files.
        #[arg(long)]
        dry_run: bool,
    },
    /// Show Rex config paths, capy.lua integrity, and Rex availability.
    Status {
        /// Override Rex configuration directory.
        #[arg(long, value_name = "DIR")]
        path: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
pub enum ProjectsCommand {
    /// List accessible projects.
    Ls,
    /// Show details for a project by code or ID.
    Show {
        /// Project code (e.g. REXC) or ID (project_...).
        project: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum CaptainsCommand {
    /// List Captains visible to your API key.
    Ls {
        /// Filter by project code or ID (client-side).
        #[arg(long)]
        project: Option<String>,
    },
    /// Show details for a Captain by name or ID.
    Show {
        /// Captain name or ID (jam_...).
        captain: String,
    },
    /// Create a new Captain.
    Create {
        /// Display name for the Captain.
        #[arg(long)]
        name: String,
        /// Target project code or ID (falls back to `CAPY_PROJECT`, git remote, or config).
        #[arg(long)]
        project: Option<String>,
        /// Initial brief/instructions for the Captain.
        #[arg(long)]
        brief: String,
        /// Optional author user ID.
        #[arg(long)]
        author: Option<String>,
    },
    /// Read a Captain's Drive digest.
    Digest {
        /// Captain name or ID (jam_...).
        captain: String,
        /// Print raw markdown only.
        #[arg(long)]
        raw: bool,
    },
    /// Manage a Captain's crew threads.
    Crew {
        #[command(subcommand)]
        command: CrewCommand,
    },
}

#[derive(Debug, Subcommand)]
pub enum CrewCommand {
    /// List threads in a Captain's crew.
    Ls {
        /// Captain name or ID (jam_...).
        captain: String,
        /// Filter crew threads by status.
        #[arg(long, value_enum)]
        status: Option<ThreadStatusArg>,
    },
    /// Add a root thread to a Captain's crew.
    Add {
        /// Captain name or ID (jam_...).
        captain: String,
        /// Thread ID (jam_...).
        thread_id: String,
        /// Confirm access widening when prompted by 409 `CrewRefused`.
        #[arg(long)]
        confirm_access: bool,
    },
    /// Remove a thread from a Captain's crew.
    Rm {
        /// Captain name or ID (jam_...).
        captain: String,
        /// Thread ID (jam_...).
        thread_id: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum ThreadsCommand {
    /// List threads (org-wide by default, or filtered by project/captain/status).
    Ls {
        /// Filter by project code or ID.
        #[arg(long)]
        project: Option<String>,
        /// List crew threads for a Captain (routes to /captains/{id}/crew).
        #[arg(long)]
        captain: Option<String>,
        /// Filter by thread status (client-side).
        #[arg(long, value_enum)]
        status: Option<ThreadStatusArg>,
        /// Show only threads waiting on user input (needsYou == true).
        #[arg(long)]
        needs_you: bool,
        /// Show only threads with unread activity.
        #[arg(long)]
        unread: bool,
        /// Show archived threads.
        #[arg(long)]
        archived: bool,
        /// Maximum number of threads to return.
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Show details for a thread.
    Show {
        /// Thread ID (jam_...).
        thread_id: String,
    },
    /// Create a new thread with an initial prompt.
    New {
        /// Initial user prompt.
        prompt: String,
        /// Target project code or ID (falls back to `CAPY_PROJECT`, git remote, or config).
        #[arg(long)]
        project: Option<String>,
        /// Assign the new thread to a Captain's crew.
        #[arg(long)]
        captain: Option<String>,
        /// Model ID to use for the initial turn.
        #[arg(long)]
        model: Option<String>,
        /// Reasoning effort mode (requires --model).
        #[arg(long, value_enum, requires = "model")]
        reasoning: Option<ReasoningArg>,
        /// Run on a paired device instead of a cloud VM.
        #[arg(long, requires = "workspace")]
        device_id: Option<String>,
        /// Workspace layout on the paired device.
        #[arg(long, value_enum, requires = "device_id")]
        workspace: Option<WorkspaceArg>,
        /// Explicit root path on the paired device (defaults to CWD for linked).
        #[arg(long, requires = "device_id")]
        workspace_root: Option<String>,
        /// Stream until the initial run settles (10 = needsYou, 11 = failed).
        #[arg(long)]
        until_run: bool,
    },
    /// Rename a thread.
    Rename {
        /// Thread ID (jam_...).
        thread_id: String,
        /// New thread title.
        title: String,
    },
    /// Regenerate an automatic title for a thread.
    RegenerateTitle {
        /// Thread ID (jam_...).
        thread_id: String,
    },
    /// Archive one or more threads.
    Archive {
        #[arg(required = true, num_args = 1..)]
        thread_ids: Vec<String>,
    },
    /// Restore one or more archived threads.
    Unarchive {
        #[arg(required = true, num_args = 1..)]
        thread_ids: Vec<String>,
    },
    /// Mark a thread read up to an event ID.
    Read {
        /// Thread ID (jam_...).
        thread_id: String,
        /// Last seen transcript event ID.
        #[arg(long)]
        event_id: String,
    },
    /// Mark one or more threads unread.
    Unread {
        #[arg(required = true, num_args = 1..)]
        thread_ids: Vec<String>,
    },
    /// Pin one or more threads to the sidebar board.
    Pin {
        #[arg(required = true, num_args = 1..)]
        thread_ids: Vec<String>,
        /// Optional target user ID.
        #[arg(long)]
        user_id: Option<String>,
    },
    /// Unpin one or more threads from the sidebar board.
    Unpin {
        #[arg(required = true, num_args = 1..)]
        thread_ids: Vec<String>,
        /// Optional target user ID.
        #[arg(long)]
        user_id: Option<String>,
    },
    /// Subscribe to notifications for a thread.
    Subscribe {
        /// Thread ID (jam_...).
        thread_id: String,
    },
    /// Unsubscribe from notifications for a thread.
    Unsubscribe {
        /// Thread ID (jam_...).
        thread_id: String,
    },
    /// Take over ownership of a thread.
    Takeover {
        /// Thread ID (jam_...).
        thread_id: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum SubagentsCommand {
    /// List subagents for a thread.
    Ls {
        /// Parent thread ID (jam_...).
        thread_id: String,
    },
    /// Show details for a subagent.
    Show {
        /// Subagent ID.
        subagent_id: String,
    },
    /// Stream live SSE events for a subagent.
    Tail {
        /// Subagent ID.
        subagent_id: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum AttachmentsCommand {
    /// List attachments in a thread.
    Ls {
        /// Thread ID (jam_...).
        thread_id: String,
    },
    /// Download an attachment via its presigned URL.
    Get {
        /// Thread ID (jam_...).
        thread_id: String,
        /// Attachment file ID.
        file_id: String,
        /// Destination path (defaults to sanitized attachment filename).
        #[arg(short = 'o', long)]
        output: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
pub enum IssuesCommand {
    /// List issues with optional filters.
    Ls {
        /// Filter by project code or ID.
        #[arg(long)]
        project: Option<String>,
        /// List open issues only.
        #[arg(long, conflicts_with_all = ["closed", "all"])]
        open: bool,
        /// List closed issues only.
        #[arg(long, conflicts_with_all = ["open", "all"])]
        closed: bool,
        /// List both open and closed issues.
        #[arg(long, conflicts_with_all = ["open", "closed"])]
        all: bool,
        /// Filter by organization workflow state name or ID.
        #[arg(long)]
        state: Option<String>,
        /// Filter by priority.
        #[arg(long, value_enum)]
        priority: Option<IssuePriorityArg>,
        /// Search issue titles and descriptions.
        #[arg(long)]
        search: Option<String>,
        /// Maximum number of issues to return.
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Show details for an issue by code.
    Show {
        /// Issue code (e.g. OSC-1608).
        code: String,
        /// Include issue comments.
        #[arg(long)]
        comments: bool,
        /// Include issue timeline events.
        #[arg(long)]
        timeline: bool,
    },
    /// Create a new issue.
    Create {
        /// Target project code or ID (falls back to `CAPY_PROJECT`, git remote, or config).
        #[arg(long)]
        project: Option<String>,
        /// Issue title.
        #[arg(long)]
        title: String,
        /// Optional Markdown description.
        #[arg(long)]
        desc: Option<String>,
        /// Initial workflow state name or ID.
        #[arg(long)]
        state: Option<String>,
        /// Issue priority.
        #[arg(long, value_enum)]
        priority: Option<IssuePriorityArg>,
        /// Parent issue code (for creating a sub-issue).
        #[arg(long)]
        parent: Option<String>,
    },
    /// Update an issue's fields, workflow state, or labels.
    Update {
        /// Issue code (e.g. OSC-1608).
        code: String,
        /// New workflow state name or ID.
        #[arg(long)]
        state: Option<String>,
        /// New priority.
        #[arg(long, value_enum)]
        priority: Option<IssuePriorityArg>,
        /// New issue title.
        #[arg(long)]
        title: Option<String>,
        /// Add a label by name or ID (repeatable).
        #[arg(long = "add-label", value_name = "LABEL")]
        add_label: Vec<String>,
        /// Remove a label by name or ID (repeatable).
        #[arg(long = "rm-label", value_name = "LABEL")]
        rm_label: Vec<String>,
    },
    /// Post a comment on an issue.
    Comment {
        /// Issue code (e.g. OSC-1608).
        code: String,
        /// Comment body text.
        body: String,
        /// Reply to an existing comment ID.
        #[arg(long)]
        reply_to: Option<String>,
        /// Attach one or more local files.
        #[arg(long = "file", value_name = "PATH")]
        files: Vec<PathBuf>,
    },
    /// Link a GitHub pull request or Capy thread to an issue.
    Link {
        /// Issue code (e.g. OSC-1608).
        code: String,
        /// PR (owner/repo#N, repo#N, or URL) or thread code/ID.
        target: String,
    },
    /// Unlink a GitHub pull request or Capy thread from an issue.
    Unlink {
        /// Issue code (e.g. OSC-1608).
        code: String,
        /// PR (owner/repo#N, repo#N, or URL) or thread code/ID.
        target: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum ReviewsCommand {
    /// Start a code review round on a GitHub pull request.
    Start {
        /// Pull request reference (<owner/repo#N>).
        pr: String,
    },
    /// Show the latest review state and findings for a pull request.
    Show {
        /// Pull request reference (<owner/repo#N>).
        pr: String,
    },
    /// Triage one or more review findings on a pull request.
    Triage {
        /// Pull request reference (<owner/repo#N>).
        pr: String,
        /// One or more finding IDs to update (max 100).
        #[arg(required = true, num_args = 1..)]
        finding_ids: Vec<String>,
        /// Target triage status.
        #[arg(long, value_enum)]
        status: FindingStatusArg,
        /// Optional reason for the status change.
        #[arg(long)]
        reason: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum ModelsCommand {
    /// List models available to your API key (GET /models).
    Ls {
        /// Filter models case-insensitively across ID, name, and billing.
        #[arg(long)]
        search: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum UsageCommand {
    /// Show the organization's remaining spendable USD credit balance.
    Balance,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum IssuePriorityArg {
    Urgent,
    High,
    Normal,
    Low,
}

impl IssuePriorityArg {
    pub const fn to_api(self) -> IssuePriority {
        match self {
            Self::Urgent => IssuePriority::Urgent,
            Self::High => IssuePriority::High,
            Self::Normal => IssuePriority::Normal,
            Self::Low => IssuePriority::Low,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum FindingStatusArg {
    Resolved,
    Irrelevant,
    Open,
}

impl FindingStatusArg {
    pub const fn to_api(self) -> FindingStatus {
        match self {
            Self::Resolved => FindingStatus::Resolved,
            Self::Irrelevant => FindingStatus::Irrelevant,
            Self::Open => FindingStatus::Open,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum UsageByArg {
    Model,
    Member,
    Thread,
    Item,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TuiViewArg {
    Captains,
    Inbox,
    Overview,
    Map,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ThemePresetArg {
    Auto,
    #[value(name = "capy-warm")]
    CapyWarm,
    Catppuccin,
    #[value(name = "tokyo-night")]
    TokyoNight,
    #[value(name = "charm-rose")]
    CharmRose,
    Mono,
}

impl ThemePresetArg {
    pub const fn to_config(self) -> crate::config::ThemePreset {
        match self {
            Self::Auto => crate::config::ThemePreset::Auto,
            Self::CapyWarm => crate::config::ThemePreset::CapyWarm,
            Self::Catppuccin => crate::config::ThemePreset::Catppuccin,
            Self::TokyoNight => crate::config::ThemePreset::TokyoNight,
            Self::CharmRose => crate::config::ThemePreset::CharmRose,
            Self::Mono => crate::config::ThemePreset::Mono,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ImageModeArg {
    Auto,
    Kitty,
    Halfblocks,
    Dither,
    Off,
}

impl ImageModeArg {
    pub const fn to_tui(self) -> crate::tui::images::ImageMode {
        match self {
            Self::Auto => crate::tui::images::ImageMode::Auto,
            Self::Kitty => crate::tui::images::ImageMode::Kitty,
            Self::Halfblocks => crate::tui::images::ImageMode::Halfblocks,
            Self::Dither => crate::tui::images::ImageMode::Dither,
            Self::Off => crate::tui::images::ImageMode::Off,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum DeliveryArg {
    Steer,
    Interrupt,
    Queue,
}

impl DeliveryArg {
    pub const fn to_api(self) -> DeliveryMode {
        match self {
            Self::Steer => DeliveryMode::Steer,
            Self::Interrupt => DeliveryMode::Interrupt,
            Self::Queue => DeliveryMode::Queue,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ThreadStatusArg {
    Working,
    Waiting,
    Idle,
    Failed,
    Archived,
}

impl ThreadStatusArg {
    pub const fn to_api(self) -> ThreadStatus {
        match self {
            Self::Working => ThreadStatus::Working,
            Self::Waiting => ThreadStatus::Waiting,
            Self::Idle => ThreadStatus::Idle,
            Self::Failed => ThreadStatus::Failed,
            Self::Archived => ThreadStatus::Archived,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ReasoningArg {
    None,
    Instant,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl ReasoningArg {
    pub const fn to_api(self) -> ReasoningMode {
        match self {
            Self::None => ReasoningMode::None,
            Self::Instant => ReasoningMode::Instant,
            Self::Minimal => ReasoningMode::Minimal,
            Self::Low => ReasoningMode::Low,
            Self::Medium => ReasoningMode::Medium,
            Self::High => ReasoningMode::High,
            Self::Xhigh => ReasoningMode::Xhigh,
            Self::Max => ReasoningMode::Max,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum WorkspaceArg {
    Linked,
    Worktree,
}
