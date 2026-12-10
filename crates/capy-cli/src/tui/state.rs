//! Pure, synchronous TEA state machine for `capy attach`.
//!
//! Zero async tasks or terminal I/O live here: `reduce(&mut state, action)`
//! mutates state deterministically and returns a list of `AttachEffect`s for
//! the async runner to execute.

use std::path::PathBuf;

use capy_api::models::{
    DeliveryMode, Message, MessageFile, Subagent, SubagentStatus, Thread, ThreadAskKind,
    ThreadStatus,
};
use capy_api::stream::{RunPhase, StreamEvent, StreamFrame, TranscriptReducer, TurnPhase};
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::style::Style;
use ratatui_textarea::TextArea;

use crate::term::sanitize::{sanitize_single_line, validate_http_url};
use crate::tui::keymap::{Focus, KeyAction, map_key};

/// Maximum committed messages retained in memory per transcript view.
pub const MAX_SCROLLBACK_MESSAGES: usize = 2_000;

/// Built-in curated model suggestions shown alongside the thread's active model.
const DEFAULT_MODELS: &[&str] = &[
    "anthropic/claude-sonnet-4-6",
    "anthropic/claude-opus-4-6",
    "openai/gpt-5.4",
    "google/gemini-3.1-pro",
];

/// Active modal dialog overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModalKind {
    CommandPalette { query: String, selected: usize },
    ModelPicker { query: String, selected: usize },
    Help,
}

/// Commands executable from the Command Palette modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteCommand {
    FocusComposer,
    ToggleSubagents,
    CycleDelivery,
    OpenModelPicker,
    ToggleToolCalls,
    ToggleMouseCapture,
    OpenExternalUrl,
    RefreshAll,
    InterruptRun,
    ShowHelp,
    Quit,
}

impl PaletteCommand {
    /// All palette commands in display order.
    pub const ALL: &'static [Self] = &[
        Self::FocusComposer,
        Self::ToggleSubagents,
        Self::CycleDelivery,
        Self::OpenModelPicker,
        Self::ToggleToolCalls,
        Self::ToggleMouseCapture,
        Self::OpenExternalUrl,
        Self::RefreshAll,
        Self::InterruptRun,
        Self::ShowHelp,
        Self::Quit,
    ];

    /// Human-readable title shown in the Command Palette.
    pub const fn label(self) -> &'static str {
        match self {
            Self::FocusComposer => "Focus composer",
            Self::ToggleSubagents => "Toggle subagents drawer",
            Self::CycleDelivery => "Cycle delivery mode (steer / interrupt / queue)",
            Self::OpenModelPicker => "Switch model",
            Self::ToggleToolCalls => "Toggle expanded tool-call details",
            Self::ToggleMouseCapture => "Toggle mouse capture (native copy)",
            Self::OpenExternalUrl => "Open thread in capy.ai",
            Self::RefreshAll => "Refresh thread & subagents",
            Self::InterruptRun => "Interrupt active run",
            Self::ShowHelp => "Show keyboard shortcuts",
            Self::Quit => "Quit capy attach",
        }
    }

    /// Shortcut hint shown on the right edge of the Command Palette row.
    pub const fn shortcut(self) -> &'static str {
        match self {
            Self::FocusComposer => "i / Tab",
            Self::ToggleSubagents => "s",
            Self::CycleDelivery => "Alt+D / F2",
            Self::OpenModelPicker => "Alt+M / F3",
            Self::ToggleToolCalls => "t",
            Self::ToggleMouseCapture => "Alt+X",
            Self::OpenExternalUrl => "o",
            Self::RefreshAll => "r",
            Self::InterruptRun => "",
            Self::ShowHelp => "?",
            Self::Quit => "q",
        }
    }
}

/// Lifecycle of a pasted local file attachment chip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttachChipStatus {
    /// Queued from bracketed paste; requires explicit `Enter` to upload or `Esc` to paste as text.
    Unconfirmed,
    /// User confirmed upload; `POST /files` + presigned `PUT` in flight.
    Uploading,
    /// Uploaded and ready to send with the next message.
    Uploaded(MessageFile),
    /// Upload failed with a sanitized error message.
    Failed(String),
}

/// One pending attachment chip surfaced above the composer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingAttachChip {
    pub id: u64,
    pub raw_paste: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub status: AttachChipStatus,
}

/// State of replying to a `ThreadAskKind::Conversation` ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskReplyState {
    None,
    RefreshingAfterReply,
}

/// Live transport status for the root thread stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamHealth {
    Connecting,
    Live,
    PollingFallback { reason: String },
    Reconnecting { message: String },
}

/// Synchronous input events handled by [`reduce`].
#[derive(Debug, Clone)]
pub enum AttachAction {
    Key(KeyEvent),
    Paste(String),
    MouseScrollUp(u16),
    MouseScrollDown(u16),
    FocusChanged(bool),
    Resize(u16, u16),
    InitialLoaded {
        thread: Box<Thread>,
        messages: Vec<Message>,
        subagents: Vec<Subagent>,
    },
    ThreadRefreshed(Box<Thread>),
    SubagentsRefreshed(Vec<Subagent>),
    StreamFrames(Vec<StreamFrame>),
    StreamHealthChanged(StreamHealth),
    SubagentLoaded {
        subagent_id: String,
        messages: Vec<Message>,
    },
    SubagentStreamFrames {
        subagent_id: String,
        frames: Vec<StreamFrame>,
    },
    ChipUploaded {
        chip_id: u64,
        file: MessageFile,
    },
    ChipUploadFailed {
        chip_id: u64,
        error: String,
    },
    MessageSent {
        receipt_id: String,
        deduped: bool,
        was_conversation_ask: bool,
    },
    MessageSendFailed(String),
    InterruptSent,
    InterruptFailed(String),
    Tick,
}

/// Side effects emitted by [`reduce`] for the async runner to perform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttachEffect {
    SendMessage {
        text: String,
        files: Vec<MessageFile>,
        delivery: DeliveryMode,
        model: Option<String>,
        client_key: String,
        was_conversation_ask: bool,
    },
    UploadFile {
        chip_id: u64,
        path: PathBuf,
    },
    FocusSubagentStream(Option<String>),
    RefreshThread,
    RefreshAll,
    InterruptThread,
    SetMouseCapture(bool),
    OpenUrl(String),
    TriggerModalMotion,
    TriggerDrawerMotion,
    ClearModalMotion,
    SyncOsc7501,
}

/// Complete UI state for `capy attach <THREAD_ID>`.
#[allow(clippy::struct_excessive_bools)]
pub struct AttachState {
    pub thread_id: String,
    pub thread: Option<Thread>,
    pub reducer: TranscriptReducer,
    pub subagents: Vec<Subagent>,
    pub subagents_open: bool,
    pub subagent_cursor: usize,
    pub focused_subagent_id: Option<String>,
    pub subagent_reducer: Option<TranscriptReducer>,
    pub focus: Focus,
    pub prev_focus: Focus,
    pub modal: Option<ModalKind>,
    pub composer: TextArea<'static>,
    pub delivery: DeliveryMode,
    pub selected_model: Option<String>,
    pub known_models: Vec<String>,
    pub pending_chips: Vec<PendingAttachChip>,
    next_chip_id: u64,
    pub scroll_offset: u16,
    pub follow: bool,
    pub expand_tools: bool,
    pub mouse_captured: bool,
    pub ask_reply_state: AskReplyState,
    pub stream_health: StreamHealth,
    pub sending: bool,
    pub status_toast: Option<String>,
    pub should_quit: bool,
    pub dirty: bool,
    pub last_viewport_height: u16,
    pub last_max_scroll: u16,
    pub spinner_tick: usize,
}

impl AttachState {
    /// Creates initial state for attaching to `thread_id`.
    pub fn new(thread_id: impl Into<String>, subagents_open: bool, mouse_captured: bool) -> Self {
        let mut composer = TextArea::default();
        composer.set_cursor_line_style(Style::default());
        let initial_focus = if subagents_open {
            Focus::Subagents
        } else {
            Focus::Transcript
        };

        Self {
            thread_id: thread_id.into(),
            thread: None,
            reducer: TranscriptReducer::new(),
            subagents: Vec::new(),
            subagents_open,
            subagent_cursor: 0,
            focused_subagent_id: None,
            subagent_reducer: None,
            focus: initial_focus,
            prev_focus: Focus::Transcript,
            modal: None,
            composer,
            delivery: DeliveryMode::Steer,
            selected_model: None,
            known_models: DEFAULT_MODELS.iter().map(|s| (*s).to_owned()).collect(),
            pending_chips: Vec::new(),
            next_chip_id: 1,
            scroll_offset: 0,
            follow: true,
            expand_tools: false,
            mouse_captured,
            ask_reply_state: AskReplyState::None,
            stream_health: StreamHealth::Connecting,
            sending: false,
            status_toast: None,
            should_quit: false,
            dirty: true,
            last_viewport_height: 20,
            last_max_scroll: 0,
            spinner_tick: 0,
        }
    }

    /// Returns the transcript reducer currently visible in the main pane.
    pub fn active_reducer(&self) -> &TranscriptReducer {
        self.subagent_reducer.as_ref().unwrap_or(&self.reducer)
    }

    /// Returns the focused subagent metadata when viewing a subagent stream.
    pub fn focused_subagent(&self) -> Option<&Subagent> {
        let id = self.focused_subagent_id.as_deref()?;
        self.subagents.iter().find(|s| s.id == id)
    }

    /// Returns `true` while live assistant or tool previews are streaming.
    pub fn is_streaming(&self) -> bool {
        let r = self.active_reducer();
        !r.assistant_previews().is_empty() || !r.tool_call_previews().is_empty()
    }

    /// Returns `true` when at least one unconfirmed paste attach chip is queued.
    pub fn has_unconfirmed_chip(&self) -> bool {
        self.pending_chips
            .iter()
            .any(|c| c.status == AttachChipStatus::Unconfirmed)
    }

    /// Returns the effective model label shown in the header and composer.
    pub fn active_model_label(&self) -> Option<&str> {
        self.selected_model.as_deref().or_else(|| {
            self.thread
                .as_ref()
                .and_then(|t| t.last_model_id.as_deref())
        })
    }

    /// Returns the canonical `https://capy.ai/thread/<id>` web URL for this thread.
    pub fn thread_web_url(&self) -> String {
        format!("https://capy.ai/thread/{}", self.thread_id)
    }

    /// Returns `true` when the thread currently has an open `conversation` ask.
    pub fn is_conversation_ask(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| {
            t.needs_you
                && t.ask
                    .as_ref()
                    .is_some_and(|a| a.kind == ThreadAskKind::Conversation)
        })
    }

    /// Returns filtered Command Palette items for `query`.
    pub fn filtered_palette_commands(query: &str) -> Vec<PaletteCommand> {
        let needle = query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return PaletteCommand::ALL.to_vec();
        }
        PaletteCommand::ALL
            .iter()
            .copied()
            .filter(|cmd| cmd.label().to_ascii_lowercase().contains(&needle))
            .collect()
    }

    /// Returns filtered model choices for the Model Picker, including an explicit
    /// custom-ID entry when `query` doesn't exactly match an existing model.
    pub fn filtered_models(&self, query: &str) -> Vec<String> {
        let trimmed = query.trim();
        let needle = trimmed.to_ascii_lowercase();
        let mut items: Vec<String> = self
            .known_models
            .iter()
            .filter(|m| needle.is_empty() || m.to_ascii_lowercase().contains(&needle))
            .cloned()
            .collect();
        if !trimmed.is_empty() && !items.iter().any(|m| m == trimmed) {
            items.push(trimmed.to_owned());
        }
        items
    }

    fn record_known_model(&mut self, model: Option<&str>) {
        if let Some(m) = model.map(str::trim).filter(|s| !s.is_empty())
            && !self.known_models.iter().any(|existing| existing == m)
        {
            self.known_models.insert(0, m.to_owned());
        }
    }

    fn open_modal(&mut self, modal: ModalKind, effects: &mut Vec<AttachEffect>) {
        if self.focus != Focus::Modal {
            self.prev_focus = self.focus;
        }
        self.modal = Some(modal);
        self.focus = Focus::Modal;
        effects.push(AttachEffect::TriggerModalMotion);
    }

    fn close_modal(&mut self, effects: &mut Vec<AttachEffect>) {
        self.modal = None;
        self.focus = self.prev_focus;
        effects.push(AttachEffect::ClearModalMotion);
    }

    fn cycle_delivery(&mut self) {
        self.delivery = match self.delivery {
            DeliveryMode::Steer => DeliveryMode::Interrupt,
            DeliveryMode::Interrupt => DeliveryMode::Queue,
            DeliveryMode::Queue | DeliveryMode::Unknown(_) => DeliveryMode::Steer,
        };
        let label = delivery_label(&self.delivery);
        self.status_toast = Some(format!("Delivery mode: {label}"));
    }

    fn scroll_up(&mut self, lines: u16) {
        let next = self
            .scroll_offset
            .saturating_add(lines)
            .min(self.last_max_scroll);
        self.scroll_offset = next;
        if self.scroll_offset > 0 {
            self.follow = false;
        }
    }

    fn scroll_down(&mut self, lines: u16) {
        self.scroll_offset = self.scroll_offset.saturating_sub(lines);
        if self.scroll_offset == 0 {
            self.follow = true;
        }
    }

    fn scroll_to_top(&mut self) {
        self.scroll_offset = self.last_max_scroll;
        if self.scroll_offset > 0 {
            self.follow = false;
        }
    }

    fn scroll_to_bottom(&mut self) {
        self.scroll_offset = 0;
        self.follow = true;
    }

    fn clamp_subagent_cursor(&mut self) {
        let max_idx = self.subagents.len();
        if self.subagent_cursor > max_idx {
            self.subagent_cursor = max_idx;
        }
    }
}

/// Pure TEA reducer: applies `action` to `state` and returns side effects.
#[allow(clippy::too_many_lines)]
pub fn reduce(state: &mut AttachState, action: AttachAction) -> Vec<AttachEffect> {
    let mut effects = Vec::new();

    match action {
        AttachAction::Key(key) => {
            let key_action = map_key(state.focus, key, state.has_unconfirmed_chip());
            apply_key_action(state, key_action, &mut effects);
        }
        AttachAction::Paste(raw) => {
            apply_paste(state, raw);
        }
        AttachAction::MouseScrollUp(lines) => {
            if state.focus != Focus::Modal {
                state.scroll_up(lines);
                state.dirty = true;
            }
        }
        AttachAction::MouseScrollDown(lines) => {
            if state.focus != Focus::Modal {
                state.scroll_down(lines);
                state.dirty = true;
            }
        }
        AttachAction::FocusChanged(_) | AttachAction::Resize(_, _) => {
            state.dirty = true;
        }
        AttachAction::InitialLoaded {
            thread,
            messages,
            subagents,
        } => {
            state.record_known_model(thread.last_model_id.as_deref());
            for msg in &messages {
                state.record_known_model(msg.model.as_deref());
            }
            state.reducer = TranscriptReducer::with_messages(bound_messages(messages));
            state.thread = Some(*thread);
            state.subagents = subagents;
            state.clamp_subagent_cursor();
            state.dirty = true;
            effects.push(AttachEffect::SyncOsc7501);
        }
        AttachAction::ThreadRefreshed(thread) => {
            state.record_known_model(thread.last_model_id.as_deref());
            if !thread.needs_you {
                state.ask_reply_state = AskReplyState::None;
            }
            state.thread = Some(*thread);
            state.dirty = true;
            effects.push(AttachEffect::SyncOsc7501);
        }
        AttachAction::SubagentsRefreshed(subagents) => {
            state.subagents = subagents;
            state.clamp_subagent_cursor();
            state.dirty = true;
            effects.push(AttachEffect::SyncOsc7501);
        }
        AttachAction::StreamFrames(frames) => {
            apply_root_stream_frames(state, &frames, &mut effects);
        }
        AttachAction::StreamHealthChanged(health) => {
            if state.stream_health != health {
                state.stream_health = health;
                state.dirty = true;
            }
        }
        AttachAction::SubagentLoaded {
            subagent_id,
            messages,
        } => {
            if state.focused_subagent_id.as_deref() == Some(subagent_id.as_str()) {
                state.subagent_reducer =
                    Some(TranscriptReducer::with_messages(bound_messages(messages)));
                state.scroll_to_bottom();
                state.dirty = true;
            }
        }
        AttachAction::SubagentStreamFrames {
            subagent_id,
            frames,
        } => {
            if state.focused_subagent_id.as_deref() == Some(subagent_id.as_str()) {
                let mut changed = false;
                let reducer = state
                    .subagent_reducer
                    .get_or_insert_with(TranscriptReducer::new);
                for frame in &frames {
                    if !matches!(frame.event, StreamEvent::Heartbeat) {
                        changed = true;
                    }
                    reducer.apply_frame(frame);
                }
                compact_reducer_if_needed(reducer);
                if changed {
                    if state.follow {
                        state.scroll_offset = 0;
                    }
                    state.dirty = true;
                }
            }
        }
        AttachAction::ChipUploaded { chip_id, file } => {
            if let Some(chip) = state.pending_chips.iter_mut().find(|c| c.id == chip_id) {
                chip.status = AttachChipStatus::Uploaded(file);
                state.status_toast = Some("Attachment uploaded — press Enter to send".to_owned());
                state.dirty = true;
            }
        }
        AttachAction::ChipUploadFailed { chip_id, error } => {
            if let Some(chip) = state.pending_chips.iter_mut().find(|c| c.id == chip_id) {
                chip.status = AttachChipStatus::Failed(error.clone());
                state.status_toast = Some(format!("Upload failed: {error}"));
                state.dirty = true;
            }
        }
        AttachAction::MessageSent {
            receipt_id,
            deduped,
            was_conversation_ask,
        } => {
            state.sending = false;
            if was_conversation_ask {
                state.ask_reply_state = AskReplyState::RefreshingAfterReply;
                state.status_toast = Some("Reply sent — refreshing…".to_owned());
            } else if deduped {
                state.status_toast = Some(format!("Message deduped ({})", short_id(&receipt_id)));
            } else {
                state.status_toast = Some(format!("Sent {}", short_id(&receipt_id)));
            }
            state.dirty = true;
            effects.push(AttachEffect::RefreshThread);
        }
        AttachAction::MessageSendFailed(err) => {
            state.sending = false;
            state.status_toast = Some(format!("Send failed: {err}"));
            state.dirty = true;
        }
        AttachAction::InterruptSent => {
            state.status_toast = Some("Interrupt requested".to_owned());
            state.dirty = true;
            effects.push(AttachEffect::RefreshThread);
        }
        AttachAction::InterruptFailed(err) => {
            state.status_toast = Some(format!("Interrupt failed: {err}"));
            state.dirty = true;
        }
        AttachAction::Tick => {
            if state.is_streaming() {
                state.spinner_tick = state.spinner_tick.wrapping_add(1);
            }
        }
    }

    effects
}

#[allow(clippy::too_many_lines)]
fn apply_key_action(state: &mut AttachState, action: KeyAction, effects: &mut Vec<AttachEffect>) {
    match action {
        KeyAction::Noop => return,
        KeyAction::Quit => state.should_quit = true,
        KeyAction::FocusComposer => state.focus = Focus::Composer,
        KeyAction::FocusTranscript => state.focus = Focus::Transcript,
        KeyAction::ToggleSubagents => {
            state.subagents_open = !state.subagents_open;
            if state.subagents_open {
                state.focus = Focus::Subagents;
                effects.push(AttachEffect::TriggerDrawerMotion);
            } else if state.focus == Focus::Subagents {
                state.focus = Focus::Transcript;
            }
        }
        KeyAction::ScrollUp(n) => state.scroll_up(n),
        KeyAction::ScrollDown(n) => state.scroll_down(n),
        KeyAction::PageUp => {
            let page = state.last_viewport_height.saturating_sub(2).max(1);
            state.scroll_up(page);
        }
        KeyAction::PageDown => {
            let page = state.last_viewport_height.saturating_sub(2).max(1);
            state.scroll_down(page);
        }
        KeyAction::ScrollTop => state.scroll_to_top(),
        KeyAction::ScrollBottom => state.scroll_to_bottom(),
        KeyAction::SubagentUp => {
            state.subagent_cursor = state.subagent_cursor.saturating_sub(1);
        }
        KeyAction::SubagentDown => {
            let max_idx = state.subagents.len();
            if state.subagent_cursor < max_idx {
                state.subagent_cursor += 1;
            }
        }
        KeyAction::SubagentSelect => select_subagent_row(state, effects),
        KeyAction::ToggleToolCalls => {
            state.expand_tools = !state.expand_tools;
            state.status_toast = Some(if state.expand_tools {
                "Tool calls expanded".to_owned()
            } else {
                "Tool calls collapsed".to_owned()
            });
        }
        KeyAction::OpenExternalUrl => {
            let url = state.thread_web_url();
            if let Ok(valid) = validate_http_url(&url) {
                effects.push(AttachEffect::OpenUrl(valid.to_owned()));
                state.status_toast = Some(format!("Opening {valid}"));
            }
        }
        KeyAction::ToggleMouseCapture => {
            state.mouse_captured = !state.mouse_captured;
            effects.push(AttachEffect::SetMouseCapture(state.mouse_captured));
            state.status_toast = Some(if state.mouse_captured {
                "Mouse capture enabled".to_owned()
            } else {
                "Mouse released — native text selection active".to_owned()
            });
        }
        KeyAction::OpenCommandPalette => {
            state.open_modal(
                ModalKind::CommandPalette {
                    query: String::new(),
                    selected: 0,
                },
                effects,
            );
        }
        KeyAction::OpenModelPicker => {
            state.open_modal(
                ModalKind::ModelPicker {
                    query: String::new(),
                    selected: 0,
                },
                effects,
            );
        }
        KeyAction::ToggleHelp => {
            if matches!(state.modal, Some(ModalKind::Help)) {
                state.close_modal(effects);
            } else {
                state.open_modal(ModalKind::Help, effects);
            }
        }
        KeyAction::Refresh => {
            state.status_toast = Some("Refreshing…".to_owned());
            effects.push(AttachEffect::RefreshAll);
        }
        KeyAction::CycleDelivery => state.cycle_delivery(),
        KeyAction::ConfirmAttachChip => confirm_next_chip(state, effects),
        KeyAction::CancelOrEscape => handle_escape(state, effects),
        KeyAction::ComposerNewline => state.composer.insert_newline(),
        KeyAction::ComposerSubmit => submit_composer(state, effects),
        KeyAction::ComposerInput(ev) => {
            state.composer.input(ev);
        }
        KeyAction::ModalUp => move_modal_selection(state, -1),
        KeyAction::ModalDown => move_modal_selection(state, 1),
        KeyAction::ModalConfirm => confirm_modal(state, effects),
        KeyAction::ModalInput(ev) => handle_modal_input(state, ev, effects),
    }

    state.dirty = true;
}

fn select_subagent_row(state: &mut AttachState, effects: &mut Vec<AttachEffect>) {
    if state.subagent_cursor == 0 {
        if state.focused_subagent_id.take().is_some() {
            state.subagent_reducer = None;
            state.scroll_to_bottom();
            effects.push(AttachEffect::FocusSubagentStream(None));
        }
        state.focus = Focus::Transcript;
    } else if let Some(sa) = state.subagents.get(state.subagent_cursor - 1) {
        let id = sa.id.clone();
        if state.focused_subagent_id.as_deref() != Some(id.as_str()) {
            state.focused_subagent_id = Some(id.clone());
            state.subagent_reducer = Some(TranscriptReducer::new());
            state.scroll_to_bottom();
            effects.push(AttachEffect::FocusSubagentStream(Some(id)));
        }
        state.focus = Focus::Transcript;
    }
}

fn confirm_next_chip(state: &mut AttachState, effects: &mut Vec<AttachEffect>) {
    if let Some(chip) = state
        .pending_chips
        .iter_mut()
        .find(|c| c.status == AttachChipStatus::Unconfirmed)
    {
        chip.status = AttachChipStatus::Uploading;
        effects.push(AttachEffect::UploadFile {
            chip_id: chip.id,
            path: chip.path.clone(),
        });
        state.status_toast = Some("Uploading attachment…".to_owned());
    }
}

fn handle_escape(state: &mut AttachState, effects: &mut Vec<AttachEffect>) {
    match state.focus {
        Focus::Modal => state.close_modal(effects),
        Focus::Composer => {
            if let Some(pos) = state
                .pending_chips
                .iter()
                .rposition(|c| c.status == AttachChipStatus::Unconfirmed)
            {
                let chip = state.pending_chips.remove(pos);
                state.composer.insert_str(&chip.raw_paste);
                state.status_toast = Some("Pasted file path as plain text".to_owned());
            } else {
                state.focus = Focus::Transcript;
            }
        }
        Focus::Subagents => state.focus = Focus::Transcript,
        Focus::Transcript => {
            if state.focused_subagent_id.take().is_some() {
                state.subagent_reducer = None;
                state.subagent_cursor = 0;
                state.scroll_to_bottom();
                effects.push(AttachEffect::FocusSubagentStream(None));
                state.status_toast = Some("Returned to root thread".to_owned());
            } else {
                state.status_toast = None;
            }
        }
    }
}

fn apply_paste(state: &mut AttachState, raw: String) {
    if raw.is_empty() {
        return;
    }

    match &mut state.modal {
        Some(
            ModalKind::CommandPalette { query, selected }
            | ModalKind::ModelPicker { query, selected },
        ) => {
            let clean = sanitize_single_line(&raw);
            if !clean.is_empty() {
                query.push_str(&clean);
                *selected = 0;
                state.dirty = true;
            }
            return;
        }
        Some(ModalKind::Help) => return,
        None => {}
    }

    state.focus = Focus::Composer;
    if let Some((path, size_bytes)) = detect_local_file_path(&raw) {
        let id = state.next_chip_id;
        state.next_chip_id = state.next_chip_id.wrapping_add(1);
        state.pending_chips.push(PendingAttachChip {
            id,
            raw_paste: raw,
            path,
            size_bytes,
            status: AttachChipStatus::Unconfirmed,
        });
        state.status_toast = Some("Confirm attachment with Enter or Esc to paste text".to_owned());
    } else {
        state.composer.insert_str(&raw);
    }
    state.dirty = true;
}

fn submit_composer(state: &mut AttachState, effects: &mut Vec<AttachEffect>) {
    if state.sending {
        state.status_toast = Some("Message already sending…".to_owned());
        return;
    }

    if state
        .pending_chips
        .iter()
        .any(|c| c.status == AttachChipStatus::Uploading)
    {
        state.status_toast = Some("Waiting for attachment upload to finish…".to_owned());
        return;
    }

    let text = state.composer.lines().join(
        "
",
    );
    let uploaded_files: Vec<MessageFile> = state
        .pending_chips
        .iter()
        .filter_map(|chip| match &chip.status {
            AttachChipStatus::Uploaded(file) => Some(file.clone()),
            _ => None,
        })
        .collect();

    if text.trim().is_empty() && uploaded_files.is_empty() {
        return;
    }

    let was_conversation_ask = state.is_conversation_ask();
    state.composer = TextArea::default();
    state.composer.set_cursor_line_style(Style::default());
    state
        .pending_chips
        .retain(|c| c.status == AttachChipStatus::Unconfirmed);
    state.sending = true;
    state.scroll_to_bottom();

    let client_key = format!("capy-tui-{}", uuid::Uuid::new_v4());
    effects.push(AttachEffect::SendMessage {
        text,
        files: uploaded_files,
        delivery: state.delivery.clone(),
        model: state.selected_model.clone(),
        client_key,
        was_conversation_ask,
    });
}

fn move_modal_selection(state: &mut AttachState, delta: isize) {
    let count = match &state.modal {
        Some(ModalKind::CommandPalette { query, .. }) => {
            AttachState::filtered_palette_commands(query).len()
        }
        Some(ModalKind::ModelPicker { query, .. }) => state.filtered_models(query).len(),
        Some(ModalKind::Help) | None => return,
    };
    if count == 0 {
        return;
    }
    if let Some(
        ModalKind::CommandPalette { selected, .. } | ModalKind::ModelPicker { selected, .. },
    ) = &mut state.modal
    {
        if delta < 0 {
            *selected = selected.saturating_sub(1);
        } else {
            *selected = (*selected + 1).min(count - 1);
        }
    }
}

fn confirm_modal(state: &mut AttachState, effects: &mut Vec<AttachEffect>) {
    match state.modal.clone() {
        Some(ModalKind::CommandPalette { query, selected }) => {
            let items = AttachState::filtered_palette_commands(&query);
            state.close_modal(effects);
            if let Some(&cmd) = items.get(selected) {
                execute_palette_command(state, cmd, effects);
            }
        }
        Some(ModalKind::ModelPicker { query, selected }) => {
            let items = state.filtered_models(&query);
            state.close_modal(effects);
            if let Some(chosen) = items.get(selected).cloned() {
                state.record_known_model(Some(&chosen));
                state.selected_model = Some(chosen.clone());
                state.status_toast = Some(format!("Model override: {chosen}"));
            }
        }
        Some(ModalKind::Help) => state.close_modal(effects),
        None => {}
    }
}

fn execute_palette_command(
    state: &mut AttachState,
    cmd: PaletteCommand,
    effects: &mut Vec<AttachEffect>,
) {
    match cmd {
        PaletteCommand::FocusComposer => state.focus = Focus::Composer,
        PaletteCommand::ToggleSubagents => {
            apply_key_action(state, KeyAction::ToggleSubagents, effects);
        }
        PaletteCommand::CycleDelivery => state.cycle_delivery(),
        PaletteCommand::OpenModelPicker => {
            state.open_modal(
                ModalKind::ModelPicker {
                    query: String::new(),
                    selected: 0,
                },
                effects,
            );
        }
        PaletteCommand::ToggleToolCalls => {
            apply_key_action(state, KeyAction::ToggleToolCalls, effects);
        }
        PaletteCommand::ToggleMouseCapture => {
            apply_key_action(state, KeyAction::ToggleMouseCapture, effects);
        }
        PaletteCommand::OpenExternalUrl => {
            apply_key_action(state, KeyAction::OpenExternalUrl, effects);
        }
        PaletteCommand::RefreshAll => {
            apply_key_action(state, KeyAction::Refresh, effects);
        }
        PaletteCommand::InterruptRun => {
            state.status_toast = Some("Requesting interrupt…".to_owned());
            effects.push(AttachEffect::InterruptThread);
        }
        PaletteCommand::ShowHelp => state.open_modal(ModalKind::Help, effects),
        PaletteCommand::Quit => state.should_quit = true,
    }
}

fn handle_modal_input(state: &mut AttachState, key: KeyEvent, effects: &mut Vec<AttachEffect>) {
    match &mut state.modal {
        Some(ModalKind::Help) => {
            if matches!(key.code, KeyCode::Char('?' | 'q')) {
                state.close_modal(effects);
            }
        }
        Some(
            ModalKind::CommandPalette { query, selected }
            | ModalKind::ModelPicker { query, selected },
        ) => match key.code {
            KeyCode::Backspace => {
                query.pop();
                *selected = 0;
            }
            KeyCode::Char(c) => {
                query.push(c);
                *selected = 0;
            }
            _ => {}
        },
        None => {}
    }
}

fn apply_root_stream_frames(
    state: &mut AttachState,
    frames: &[StreamFrame],
    effects: &mut Vec<AttachEffect>,
) {
    let mut changed = false;
    let mut need_osc_sync = false;
    let mut need_refresh = false;

    for frame in frames {
        state.reducer.apply_frame(frame);
        match &frame.event {
            StreamEvent::Heartbeat => {}
            StreamEvent::Status(st) => {
                changed = true;
                need_osc_sync = true;
                if let Some(thread) = state.thread.as_mut() {
                    thread.status = st.status.clone();
                }
            }
            StreamEvent::SubagentStatus(sa_frame) => {
                changed = true;
                need_osc_sync = true;
                if let Some(existing) = state
                    .subagents
                    .iter_mut()
                    .find(|s| s.id == sa_frame.subagent_id)
                {
                    existing.status = sa_frame.status.clone();
                    existing.archived = sa_frame.archived;
                } else {
                    need_refresh = true;
                }
            }
            StreamEvent::Transcript(msg) => {
                changed = true;
                state.record_known_model(msg.model.as_deref());
            }
            StreamEvent::Run(run) if run.phase == RunPhase::End => {
                changed = true;
                need_refresh = true;
                need_osc_sync = true;
            }
            StreamEvent::Turn(turn) if turn.phase == TurnPhase::End => {
                changed = true;
                need_refresh = true;
                need_osc_sync = true;
            }
            StreamEvent::Done => {
                changed = true;
                need_refresh = true;
                need_osc_sync = true;
            }
            StreamEvent::Error(err) => {
                changed = true;
                state.status_toast = Some(format!("Stream error: {}", err.message));
            }
            _ => {
                changed = true;
            }
        }
    }

    compact_reducer_if_needed(&mut state.reducer);

    if changed {
        if state.focused_subagent_id.is_none() && state.follow {
            state.scroll_offset = 0;
        }
        state.dirty = true;
    }
    if need_osc_sync {
        effects.push(AttachEffect::SyncOsc7501);
    }
    if need_refresh {
        effects.push(AttachEffect::RefreshAll);
    }
}

fn bound_messages(mut messages: Vec<Message>) -> Vec<Message> {
    if messages.len() > MAX_SCROLLBACK_MESSAGES {
        let drop_count = messages.len() - MAX_SCROLLBACK_MESSAGES;
        messages.drain(..drop_count);
    }
    messages
}

fn compact_reducer_if_needed(reducer: &mut TranscriptReducer) {
    if reducer.messages().len() > MAX_SCROLLBACK_MESSAGES
        && reducer.assistant_previews().is_empty()
        && reducer.tool_call_previews().is_empty()
    {
        let start = reducer.messages().len() - MAX_SCROLLBACK_MESSAGES;
        let kept = reducer.messages()[start..].to_vec();
        *reducer = TranscriptReducer::with_messages(kept);
    }
}

/// Detects whether a single-line bracketed paste resolves to an existing local regular file.
pub fn detect_local_file_path(raw: &str) -> Option<(PathBuf, u64)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\n') || trimmed.contains('\r') {
        return None;
    }

    let unquoted = strip_matching_quotes(trimmed);
    if let Some(found) = check_regular_file(unquoted) {
        return Some(found);
    }

    if unquoted.contains('\\') {
        let unescaped = unescape_shell_path(unquoted);
        if let Some(found) = check_regular_file(&unescaped) {
            return Some(found);
        }
    }

    None
}

fn strip_matching_quotes(s: &str) -> &str {
    if s.len() >= 2
        && ((s.starts_with('\'') && s.ends_with('\'')) || (s.starts_with('"') && s.ends_with('"')))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

fn unescape_shell_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(next) = chars.next()
        {
            out.push(next);
            continue;
        }
        out.push(c);
    }
    out
}

fn check_regular_file(candidate: &str) -> Option<(PathBuf, u64)> {
    let path = PathBuf::from(candidate);
    let meta = std::fs::metadata(&path).ok()?;
    if meta.is_file() {
        Some((path, meta.len()))
    } else {
        None
    }
}

/// Short human label for a `DeliveryMode`.
pub fn delivery_label(mode: &DeliveryMode) -> &str {
    match mode {
        DeliveryMode::Steer => "steer",
        DeliveryMode::Interrupt => "interrupt",
        DeliveryMode::Queue => "queue",
        DeliveryMode::Unknown(s) => s.as_str(),
    }
}

/// Short human label for a `ThreadStatus`.
pub fn thread_status_label(status: &ThreadStatus) -> &str {
    match status {
        ThreadStatus::Working => "working",
        ThreadStatus::Waiting => "waiting",
        ThreadStatus::Idle => "idle",
        ThreadStatus::Failed => "failed",
        ThreadStatus::Archived => "archived",
        ThreadStatus::Unknown(s) => s.as_str(),
    }
}

/// Short human label for a `SubagentStatus`.
pub fn subagent_status_label(status: &SubagentStatus) -> &str {
    match status {
        SubagentStatus::Working => "working",
        SubagentStatus::Waiting => "waiting",
        SubagentStatus::Idle => "idle",
        SubagentStatus::Done => "done",
        SubagentStatus::Failed => "failed",
        SubagentStatus::Unknown(s) => s.as_str(),
    }
}

/// Short display ID preserving prefix + tail (e.g. `jam_01M9…Q19X`).
pub fn short_id(id: &str) -> String {
    let chars: Vec<char> = id.chars().collect();
    if chars.len() <= 14 {
        return id.to_owned();
    }
    let head: String = chars[..8].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}…{tail}")
}
