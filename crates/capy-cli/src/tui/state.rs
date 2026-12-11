//! Pure, synchronous TEA state machine for `capy attach`.
//!
//! Zero async tasks or terminal I/O live here: `reduce(&mut state, action)`
//! mutates state deterministically and returns a list of `AttachEffect`s for
//! the async runner to execute.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use capy_api::models::{
    CaptainAvatar, DeliveryMode, Message, MessageFile, ModelEntry, ModelListResponse, Subagent,
    SubagentStatus, Thread, ThreadAskKind, ThreadStatus,
};
use capy_api::stream::{RunPhase, StreamEvent, StreamFrame, TranscriptReducer, TurnPhase};
use crossterm::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use image::DynamicImage;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui_textarea::{CursorMove, TextArea};

use crate::cmd::messages::is_ulid_cursor;
use crate::config::{ThemePreset, UiDensity};
use crate::term::sanitize::{sanitize_single_line, validate_http_url};
use crate::tui::dither::SplashState;
use crate::tui::images::{ImageCache, ImageConfig, ImageMode, is_supported_image_attachment};
use crate::tui::keymap::{Focus, KeyAction, map_key};
use crate::tui::modal::{
    ModelPickerItem, confirm_modal, filtered_model_items, filtered_models,
    filtered_palette_commands, handle_modal_input, move_modal_selection, step_lightbox_index,
};
use crate::tui::paste::{apply_paste, cancel_unconfirmed_chip, confirm_next_chip};
use crate::tui::selection::{RenderedViewport, TextSelection, format_copy_toast};
use crate::tui::slash::{
    SlashCommand, SlashSubmit, filtered_slash_commands, is_slash_candidate, resolve_slash_submit,
};
use crate::tui::theme::captain_avatar_rgb;

pub use crate::tui::modal::{ImageThumbnailHit, LightboxItem, ModalKind, PaletteCommand};
pub use crate::tui::paste::{AttachChipStatus, PendingAttachChip, detect_local_file_path};

/// Maximum committed messages retained in memory per transcript view.
pub const MAX_SCROLLBACK_MESSAGES: usize = 2_000;

/// Page size requested when seeding and scrolling back through older transcript history.
pub const HISTORY_PAGE_LIMIT: usize = 50;

/// Built-in curated model suggestions shown alongside the thread's active model.
pub(crate) const DEFAULT_MODELS: &[&str] = &[
    "anthropic/claude-sonnet-4-6",
    "anthropic/claude-opus-4-6",
    "openai/gpt-5.4",
    "google/gemini-3.1-pro",
];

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
    Mouse(MouseEvent),
    MouseScrollUp(u16),
    MouseScrollDown(u16),
    FocusChanged(bool),
    Resize(u16, u16),
    ModelsLoaded(ModelListResponse),
    InitialLoaded {
        thread: Box<Thread>,
        messages: Vec<Message>,
        subagents: Vec<Subagent>,
        before_cursor: Option<String>,
    },
    OlderMessagesLoaded {
        messages: Vec<Message>,
        before_cursor: Option<String>,
    },
    OlderMessagesFailed(String),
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
    ImageLoaded {
        file_id: String,
        image: Arc<DynamicImage>,
    },
    ImageFailed {
        file_id: String,
        error: String,
    },
    ImageTooLarge {
        file_id: String,
    },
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
    CopyToClipboard(String),
    LoadOlderMessages {
        thread_id: String,
        before: String,
    },
    MissionSlash {
        cmd: SlashCommand,
        arg: Option<String>,
    },
    TriggerModalMotion,
    TriggerDrawerMotion,
    ClearModalMotion,
    SyncOsc7501,
}

/// Hit-tested layout rectangles populated on each rendered frame for `capy attach`.
#[derive(Debug, Clone, Default)]
pub struct AttachHitMap {
    pub transcript_area: Rect,
    pub transcript_viewport: RenderedViewport,
    pub links: Vec<(Rect, String)>,
    pub code_copy_buttons: Vec<(Rect, String)>,
    pub tool_pills: Vec<(Rect, String)>,
    pub image_thumbnails: Vec<ImageThumbnailHit>,
    pub composer_area: Rect,
    pub subagents_area: Rect,
    pub subagent_rows: Vec<(Rect, usize)>,
    pub slash_popup_area: Rect,
    pub slash_rows: Vec<(Rect, usize)>,
    pub modal_area: Rect,
    pub modal_rows: Vec<(Rect, usize)>,
    pub lightbox_prev: Rect,
    pub lightbox_next: Rect,
}

pub(crate) const fn rect_contains(rect: Rect, col: u16, row: u16) -> bool {
    rect.width > 0
        && rect.height > 0
        && col >= rect.x
        && col < rect.x.saturating_add(rect.width)
        && row >= rect.y
        && row < rect.y.saturating_add(rect.height)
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
    pub model_catalog: Vec<ModelEntry>,
    pub default_model_id: Option<String>,
    pub slash_selected: usize,
    pub slash_dismissed: bool,
    pub is_mission_chat: bool,
    pub layout: AttachHitMap,
    pub pending_chips: Vec<PendingAttachChip>,
    next_chip_id: u64,
    pub scroll_offset: u16,
    pub follow: bool,
    pub expand_tools: bool,
    pub expanded_tool_ids: HashSet<String>,
    collapsed_tool_ids: HashSet<String>,
    pub selection: Option<TextSelection>,
    pub oldest_cursor: Option<String>,
    pub has_more_older: bool,
    pub loading_older: bool,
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
    pub image_mode: ImageMode,
    pub image_config: ImageConfig,
    pub image_cache: ImageCache,
    pub density: UiDensity,
    pub theme_preset: ThemePreset,
    pub captain_badge: Option<(String, Option<CaptainAvatar>)>,
    pub splash: SplashState,
    pub backdrop_phase: f32,
    pub reduced_motion: bool,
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
            model_catalog: Vec::new(),
            default_model_id: None,
            slash_selected: 0,
            slash_dismissed: false,
            is_mission_chat: false,
            layout: AttachHitMap::default(),
            pending_chips: Vec::new(),
            next_chip_id: 1,
            scroll_offset: 0,
            follow: true,
            expand_tools: false,
            expanded_tool_ids: HashSet::new(),
            collapsed_tool_ids: HashSet::new(),
            selection: None,
            oldest_cursor: None,
            has_more_older: false,
            loading_older: false,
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
            image_mode: ImageMode::Auto,
            image_config: ImageConfig::for_tests(),
            image_cache: ImageCache::new(),
            density: UiDensity::Comfortable,
            theme_preset: ThemePreset::Auto,
            captain_badge: None,
            splash: SplashState::default(),
            backdrop_phase: 0.0,
            reduced_motion: false,
        }
    }

    /// Configures inline image preview mode and terminal image capabilities.
    #[must_use]
    pub fn with_image_settings(mut self, mode: ImageMode, config: ImageConfig) -> Self {
        self.image_mode = mode;
        self.image_config = config;
        self
    }

    /// Configures UI layout density (`comfortable` or `compact`).
    #[must_use]
    pub const fn with_density(mut self, density: UiDensity) -> Self {
        self.density = density;
        self
    }

    /// Configures the active theme preset.
    #[must_use]
    pub const fn with_theme_preset(mut self, preset: ThemePreset) -> Self {
        self.theme_preset = preset;
        self
    }

    /// Configures reduced-motion preference for ambient backdrop/splash animation.
    #[must_use]
    pub const fn with_reduced_motion(mut self, reduced: bool) -> Self {
        self.reduced_motion = reduced;
        self
    }

    /// Cycles the active theme preset live.
    pub fn cycle_theme(&mut self) {
        self.theme_preset = self.theme_preset.cycle();
        self.status_toast = Some(format!("Theme: {}", self.theme_preset.as_str()));
        self.dirty = true;
    }

    /// Brings up the Capy welcome splash overlay on demand.
    pub fn trigger_splash(&mut self) {
        self.splash.trigger();
        self.dirty = true;
    }

    /// Returns `true` when a subtle ambient dither backdrop or splash needs 8 fps ticks.
    pub fn has_ambient_backdrop(&self) -> bool {
        self.splash.active
            || (self.active_reducer().messages().is_empty()
                && self.active_reducer().assistant_previews().is_empty()
                && self.active_reducer().tool_call_previews().is_empty())
    }

    /// Toggles live UI density between `comfortable` and `compact`.
    pub fn toggle_density(&mut self) {
        self.density = self.density.toggle();
        self.status_toast = Some(format!("Density: {}", self.density.as_str()));
        self.dirty = true;
    }

    /// Cycles runtime inline image mode (`auto` -> `halfblocks` -> `off` -> `auto`).
    pub fn cycle_image_mode(&mut self) {
        self.image_mode = self.image_mode.cycle();
        self.status_toast = Some(format!("Images: {}", self.image_mode.label()));
    }

    /// Creates initial state pre-seeded with cached thread metadata for 0ms switches.
    pub(crate) fn from_thread_preview(thread: Thread, mouse_captured: bool) -> Self {
        let mut state = Self::new(thread.id.clone(), false, mouse_captured);
        state.record_known_model(thread.last_model_id.as_deref());
        if let Some(cap) = &thread.captain {
            state.captain_badge = Some((cap.name.clone(), cap.avatar.clone()));
        }
        state.thread = Some(thread);
        state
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

    /// Returns the assistant speaker name and optional Captain RGB accent for transcript turns.
    ///
    /// Uses the active Captain's name & avatar hex accent on Captain threads, falling back cleanly
    /// to `("Capy", None)` on standalone non-Captain threads.
    pub fn assistant_speaker(&self) -> (String, Option<(u8, u8, u8)>) {
        if let Some((name, avatar)) = &self.captain_badge {
            let clean = sanitize_single_line(name);
            if !clean.is_empty() {
                return (clean, captain_avatar_rgb(avatar.as_ref()));
            }
        }
        if let Some(thread) = &self.thread {
            if let Some(cap) = &thread.captain {
                let clean = sanitize_single_line(&cap.name);
                if !clean.is_empty() {
                    return (clean, captain_avatar_rgb(cap.avatar.as_ref()));
                }
            }
            if thread.crew_count.is_some()
                && let Some(title) = thread.title.as_deref()
            {
                let clean = sanitize_single_line(title);
                if !clean.is_empty() {
                    return (clean, None);
                }
            }
        }
        ("Capy".to_owned(), None)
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
        filtered_palette_commands(query)
    }

    /// Returns filtered model IDs for the Model Picker.
    pub fn filtered_models(&self, query: &str) -> Vec<String> {
        if self.model_catalog.is_empty() {
            filtered_models(&self.known_models, query)
        } else {
            self.filtered_model_items(query)
                .into_iter()
                .map(|m| m.id)
                .collect()
        }
    }

    /// Returns rich, fuzzy-filtered model entries for the Model Picker.
    pub fn filtered_model_items(&self, query: &str) -> Vec<ModelPickerItem> {
        filtered_model_items(
            &self.model_catalog,
            &self.known_models,
            self.default_model_id.as_deref(),
            query,
        )
    }

    /// Stores live model catalog entries from `GET /models`.
    pub fn apply_models_loaded(&mut self, resp: ModelListResponse) {
        self.default_model_id = resp.default_model_id().map(str::to_owned);
        self.model_catalog = resp.items;
        self.dirty = true;
    }

    /// Returns `true` when the inline `/` slash-command popup should render.
    pub fn is_slash_popup_open(&self) -> bool {
        self.focus == Focus::Composer
            && !self.slash_dismissed
            && !self.has_unconfirmed_chip()
            && is_slash_candidate(self.composer.lines())
    }

    /// Returns matching slash commands for the current composer text.
    pub fn slash_matches(&self) -> Vec<SlashCommand> {
        if !self.is_slash_popup_open() {
            return Vec::new();
        }
        let input = self.composer.lines().first().map_or("", String::as_str);
        filtered_slash_commands(input, self.is_mission_chat)
    }

    pub(crate) fn alloc_chip_id(&mut self) -> u64 {
        let id = self.next_chip_id;
        self.next_chip_id = self.next_chip_id.wrapping_add(1);
        id
    }

    pub(crate) fn record_known_model(&mut self, model: Option<&str>) {
        if let Some(m) = model.map(str::trim).filter(|s| !s.is_empty())
            && !self.known_models.iter().any(|existing| existing == m)
        {
            self.known_models.insert(0, m.to_owned());
        }
    }

    /// Returns `true` when the individual tool message `tool_id` should render expanded.
    pub fn is_tool_expanded(&self, tool_id: &str) -> bool {
        if self.expand_tools {
            !self.collapsed_tool_ids.contains(tool_id)
        } else {
            self.expanded_tool_ids.contains(tool_id)
        }
    }

    /// Toggles the expanded state of one individual tool call, returning its new state.
    pub fn toggle_tool_expanded(&mut self, tool_id: &str) -> bool {
        if self.expand_tools {
            if self.collapsed_tool_ids.remove(tool_id) {
                true
            } else {
                self.collapsed_tool_ids.insert(tool_id.to_owned());
                false
            }
        } else if self.expanded_tool_ids.remove(tool_id) {
            false
        } else {
            self.expanded_tool_ids.insert(tool_id.to_owned());
            true
        }
    }

    pub(crate) fn open_modal(&mut self, modal: ModalKind, effects: &mut Vec<AttachEffect>) {
        if self.focus != Focus::Modal {
            self.prev_focus = self.focus;
        }
        self.selection = None;
        self.modal = Some(modal);
        self.focus = Focus::Modal;
        effects.push(AttachEffect::TriggerModalMotion);
    }

    pub(crate) fn close_modal(&mut self, effects: &mut Vec<AttachEffect>) {
        self.modal = None;
        self.focus = self.prev_focus;
        effects.push(AttachEffect::ClearModalMotion);
    }

    pub(crate) fn cycle_delivery(&mut self) {
        self.delivery = match self.delivery {
            DeliveryMode::Steer => DeliveryMode::Interrupt,
            DeliveryMode::Interrupt => DeliveryMode::Queue,
            DeliveryMode::Queue | DeliveryMode::Unknown(_) => DeliveryMode::Steer,
        };
        let label = delivery_label(&self.delivery);
        self.status_toast = Some(format!("Delivery mode: {label}"));
    }

    pub(crate) fn apply_key_action(&mut self, action: KeyAction, effects: &mut Vec<AttachEffect>) {
        apply_key_action(self, action, effects);
    }

    fn scroll_up(&mut self, lines: u16, effects: &mut Vec<AttachEffect>) {
        self.selection = None;
        let next = self
            .scroll_offset
            .saturating_add(lines)
            .min(self.last_max_scroll);
        self.scroll_offset = next;
        if self.scroll_offset > 0 {
            self.follow = false;
        }
        self.maybe_trigger_load_older(effects);
    }

    fn scroll_down(&mut self, lines: u16) {
        self.selection = None;
        self.scroll_offset = self.scroll_offset.saturating_sub(lines);
        if self.scroll_offset == 0 {
            self.follow = true;
        }
    }

    fn scroll_to_top(&mut self, effects: &mut Vec<AttachEffect>) {
        self.selection = None;
        self.scroll_offset = self.last_max_scroll;
        if self.scroll_offset > 0 {
            self.follow = false;
        }
        self.maybe_trigger_load_older(effects);
    }

    fn scroll_to_bottom(&mut self) {
        self.selection = None;
        self.scroll_offset = 0;
        self.follow = true;
    }

    fn maybe_trigger_load_older(&mut self, effects: &mut Vec<AttachEffect>) {
        if self.focused_subagent_id.is_none()
            && self.has_more_older
            && !self.loading_older
            && self.scroll_offset >= self.last_max_scroll.saturating_sub(2)
            && self.reducer.messages().len() < MAX_SCROLLBACK_MESSAGES
            && let Some(before) = self.oldest_cursor.clone()
        {
            self.loading_older = true;
            self.follow = false;
            self.dirty = true;
            effects.push(AttachEffect::LoadOlderMessages {
                thread_id: self.thread_id.clone(),
                before,
            });
        }
    }

    /// Handles left-button click/drag/release inside the transcript viewport
    /// (links, code copy buttons, per-tool pills, and drag-to-copy selection).
    /// Shared by `capy attach` and `capy tui`.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn handle_transcript_mouse(
        &mut self,
        mouse: MouseEvent,
        effects: &mut Vec<AttachEffect>,
    ) -> bool {
        let col = mouse.column;
        let row = mouse.row;
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if !rect_contains(self.layout.transcript_area, col, row) {
                    return false;
                }
                self.focus = Focus::Transcript;
                if let Some((_, url)) = self
                    .layout
                    .links
                    .iter()
                    .find(|(r, _)| rect_contains(*r, col, row))
                    .cloned()
                {
                    self.selection = None;
                    if let Ok(valid) = validate_http_url(&url) {
                        effects.push(AttachEffect::OpenUrl(valid.to_owned()));
                        self.status_toast = Some(format!("Opening {valid}"));
                    }
                    self.dirty = true;
                    return true;
                }
                if let Some((_, raw_code)) = self
                    .layout
                    .code_copy_buttons
                    .iter()
                    .find(|(r, _)| rect_contains(*r, col, row))
                    .cloned()
                {
                    self.selection = None;
                    let line_count = if raw_code.is_empty() {
                        0
                    } else {
                        raw_code.split('\n').count()
                    };
                    let noun = if line_count == 1 { "line" } else { "lines" };
                    self.status_toast = Some(format!("Copied code block ({line_count} {noun})"));
                    effects.push(AttachEffect::CopyToClipboard(raw_code));
                    self.dirty = true;
                    return true;
                }
                if let Some((_, tool_id)) = self
                    .layout
                    .tool_pills
                    .iter()
                    .find(|(r, _)| rect_contains(*r, col, row))
                    .cloned()
                {
                    self.selection = None;
                    self.toggle_tool_expanded(&tool_id);
                    self.dirty = true;
                    return true;
                }
                if let Some((attachments, index)) = self.hit_image_thumbnail(col, row) {
                    self.selection = None;
                    self.open_modal(ModalKind::ImageLightbox { attachments, index }, effects);
                    self.dirty = true;
                    return true;
                }
                let point = self
                    .layout
                    .transcript_viewport
                    .clamp_point(col, row)
                    .unwrap_or((col, row));
                self.selection = Some(TextSelection::start(point.0, point.1));
                self.dirty = true;
                true
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                let Some(sel) = &mut self.selection else {
                    return false;
                };
                if !sel.dragging {
                    return false;
                }
                let point = self
                    .layout
                    .transcript_viewport
                    .clamp_point(col, row)
                    .unwrap_or((col, row));
                if sel.cursor != point {
                    sel.cursor = point;
                    self.dirty = true;
                }
                true
            }
            MouseEventKind::Up(MouseButton::Left) => {
                let Some(mut sel) = self.selection else {
                    return false;
                };
                if !sel.dragging {
                    return false;
                }
                let point = self
                    .layout
                    .transcript_viewport
                    .clamp_point(col, row)
                    .unwrap_or((col, row));
                sel.cursor = point;
                sel.dragging = false;
                if sel.is_non_empty() {
                    let extracted = self.layout.transcript_viewport.extract_text(sel);
                    if extracted.is_empty() {
                        self.selection = None;
                    } else {
                        self.selection = Some(sel);
                        self.status_toast = Some(format_copy_toast(&extracted));
                        effects.push(AttachEffect::CopyToClipboard(extracted));
                    }
                } else {
                    self.selection = None;
                }
                self.dirty = true;
                true
            }
            _ => false,
        }
    }

    /// Checks whether `(col, row)` hits a rendered image thumbnail card and, if so,
    /// collects all supported image attachments across the active transcript for the Lightbox.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub(crate) fn hit_image_thumbnail(
        &self,
        col: u16,
        row: u16,
    ) -> Option<(Vec<LightboxItem>, usize)> {
        let hit = self
            .layout
            .image_thumbnails
            .iter()
            .find(|h| rect_contains(h.rect, col, row))?;

        let mut items = Vec::new();
        let mut seen = HashSet::new();
        for msg in self.active_reducer().messages() {
            for att in &msg.attachments {
                if is_supported_image_attachment(&att.file) && seen.insert(att.file.file_id.clone())
                {
                    let size_bytes = if att.file.size_bytes.is_finite() && att.file.size_bytes > 0.0
                    {
                        att.file.size_bytes.round() as u64
                    } else {
                        0
                    };
                    items.push(LightboxItem {
                        file_id: att.file.file_id.clone(),
                        filename: sanitize_single_line(&att.file.name),
                        size_bytes,
                    });
                }
            }
        }

        if let Some(pos) = items.iter().position(|it| it.file_id == hit.file_id) {
            Some((items, pos))
        } else {
            let fallback = LightboxItem {
                file_id: hit.file_id.clone(),
                filename: hit.filename.clone(),
                size_bytes: hit.size_bytes,
            };
            items.push(fallback);
            let idx = items.len().saturating_sub(1);
            Some((items, idx))
        }
    }

    pub(crate) fn copy_active_selection(&mut self, effects: &mut Vec<AttachEffect>) -> bool {
        let Some(sel) = self.selection else {
            return false;
        };
        if !sel.is_non_empty() {
            return false;
        }
        let extracted = self.layout.transcript_viewport.extract_text(sel);
        if extracted.is_empty() {
            return false;
        }
        self.status_toast = Some(format_copy_toast(&extracted));
        effects.push(AttachEffect::CopyToClipboard(extracted));
        self.dirty = true;
        true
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

    if state.splash.active {
        match &action {
            AttachAction::Key(key) if key.kind == KeyEventKind::Press => {
                state.splash.dismiss();
                state.dirty = true;
                return effects;
            }
            AttachAction::Mouse(mouse) if matches!(mouse.kind, MouseEventKind::Down(_)) => {
                state.splash.dismiss();
                state.dirty = true;
                return effects;
            }
            _ => {}
        }
    }

    match action {
        AttachAction::Key(key) => {
            let key_action = map_key(state.focus, key, state.has_unconfirmed_chip());
            apply_key_action(state, key_action, &mut effects);
        }
        AttachAction::Paste(raw) => apply_paste(state, raw),
        AttachAction::Mouse(mouse) => apply_mouse(state, mouse, &mut effects),
        AttachAction::MouseScrollUp(lines) => {
            if state.focus != Focus::Modal {
                state.scroll_up(lines, &mut effects);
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
        AttachAction::ModelsLoaded(resp) => {
            state.apply_models_loaded(resp);
        }
        AttachAction::InitialLoaded {
            thread,
            messages,
            subagents,
            before_cursor,
        } => {
            state.record_known_model(thread.last_model_id.as_deref());
            if let Some(cap) = &thread.captain {
                state.captain_badge = Some((cap.name.clone(), cap.avatar.clone()));
            }
            for msg in &messages {
                state.record_known_model(msg.model.as_deref());
            }
            let (oldest_cursor, has_more_older) =
                resolve_initial_pagination(before_cursor, &messages);
            state.oldest_cursor = oldest_cursor;
            state.has_more_older = has_more_older;
            state.loading_older = false;
            state.reducer = TranscriptReducer::with_messages(bound_messages(messages));
            state.thread = Some(*thread);
            state.subagents = subagents;
            state.clamp_subagent_cursor();
            state.dirty = true;
            effects.push(AttachEffect::SyncOsc7501);
        }
        AttachAction::OlderMessagesLoaded {
            messages,
            before_cursor,
        } => {
            state.loading_older = false;
            for msg in &messages {
                state.record_known_model(msg.model.as_deref());
            }
            let raw_len = messages.len();
            let page_oldest_ulid = oldest_ulid_cursor(&messages);
            let added = state.reducer.prepend_messages(messages);
            let prev_cursor = state.oldest_cursor.clone();
            if let Some(next) = before_cursor.filter(|s| !s.is_empty()) {
                if prev_cursor.as_deref() == Some(next.as_str()) || added == 0 {
                    state.has_more_older = false;
                } else {
                    state.oldest_cursor = Some(next);
                    state.has_more_older = true;
                }
            } else if added > 0 && raw_len >= HISTORY_PAGE_LIMIT {
                if let Some(ulid) = page_oldest_ulid
                    && prev_cursor.as_deref() != Some(ulid.as_str())
                {
                    state.oldest_cursor = Some(ulid);
                    state.has_more_older = true;
                } else {
                    state.has_more_older = false;
                }
            } else {
                state.has_more_older = false;
            }
            if state.reducer.messages().len() >= MAX_SCROLLBACK_MESSAGES {
                state.has_more_older = false;
            }
            state.dirty = true;
        }
        AttachAction::OlderMessagesFailed(err) => {
            state.loading_older = false;
            state.status_toast = Some(format!("Failed to load earlier messages: {err}"));
            state.dirty = true;
        }
        AttachAction::ThreadRefreshed(thread) => {
            state.record_known_model(thread.last_model_id.as_deref());
            if let Some(cap) = &thread.captain {
                state.captain_badge = Some((cap.name.clone(), cap.avatar.clone()));
            }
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
        } => apply_subagent_stream_frames(state, &subagent_id, &frames),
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
        AttachAction::ImageLoaded { file_id, image } => {
            state.image_cache.insert_decoded(file_id, image);
            state.dirty = true;
        }
        AttachAction::ImageFailed { file_id, error } => {
            state.image_cache.mark_failed(file_id, error);
            state.dirty = true;
        }
        AttachAction::ImageTooLarge { file_id } => {
            state.image_cache.mark_too_large(file_id);
            state.dirty = true;
        }
        AttachAction::Tick => {
            if state.is_streaming() {
                state.spinner_tick = state.spinner_tick.wrapping_add(1);
            }
            if state.splash.active {
                let _ = state.splash.advance(125, state.reduced_motion);
                if !state.reduced_motion || !state.splash.active {
                    state.dirty = true;
                }
            } else if state.has_ambient_backdrop() && !state.reduced_motion {
                state.backdrop_phase = (state.backdrop_phase + 0.125) % 1024.0;
                state.dirty = true;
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
        KeyAction::ScrollUp(n) => state.scroll_up(n, effects),
        KeyAction::ScrollDown(n) => state.scroll_down(n),
        KeyAction::PageUp => {
            let page = state.last_viewport_height.saturating_sub(2).max(1);
            state.scroll_up(page, effects);
        }
        KeyAction::PageDown => {
            let page = state.last_viewport_height.saturating_sub(2).max(1);
            state.scroll_down(page);
        }
        KeyAction::ScrollTop => state.scroll_to_top(effects),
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
            state.expanded_tool_ids.clear();
            state.collapsed_tool_ids.clear();
            state.status_toast = Some(if state.expand_tools {
                "Tool calls expanded".to_owned()
            } else {
                "Tool calls collapsed".to_owned()
            });
        }
        KeyAction::CopySelection => {
            let _ = state.copy_active_selection(effects);
        }
        KeyAction::CycleImageMode => state.cycle_image_mode(),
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
        KeyAction::ComposerNewline => {
            state.composer.insert_newline();
            state.slash_dismissed = false;
            state.slash_selected = 0;
        }
        KeyAction::ComposerSubmit => {
            if !try_backslash_newline(&mut state.composer) {
                if !state.slash_dismissed && is_slash_candidate(state.composer.lines()) {
                    let line = state.composer.lines()[0].clone();
                    match resolve_slash_submit(&line, state.slash_selected, state.is_mission_chat) {
                        SlashSubmit::Execute { cmd, arg } => {
                            reset_composer(&mut state.composer);
                            state.slash_dismissed = false;
                            state.slash_selected = 0;
                            execute_slash_command(state, cmd, arg, effects);
                        }
                        SlashSubmit::Unknown(raw) => {
                            state.status_toast = Some(format!(
                                "Unknown command '{raw}' — Esc then Enter to send literally, or /help"
                            ));
                        }
                        SlashSubmit::NotSlash => submit_composer(state, effects),
                    }
                } else {
                    submit_composer(state, effects);
                }
            }
        }
        KeyAction::ComposerInput(ev) => {
            handle_composer_input(state, ev, effects);
        }
        KeyAction::ModalUp => move_modal_selection(state, -1),
        KeyAction::ModalDown => move_modal_selection(state, 1),
        KeyAction::ModalConfirm => confirm_modal(state, effects),
        KeyAction::ModalInput(ev) => handle_modal_input(state, ev, effects),
    }

    state.dirty = true;
}

pub(crate) fn reset_composer(composer: &mut TextArea<'static>) {
    *composer = TextArea::default();
    composer.set_cursor_line_style(Style::default());
}

fn set_composer_single_line(composer: &mut TextArea<'static>, text: String) {
    let mut fresh = TextArea::from([text]);
    fresh.set_cursor_line_style(Style::default());
    fresh.move_cursor(CursorMove::End);
    *composer = fresh;
}

fn handle_composer_input(state: &mut AttachState, ev: KeyEvent, _effects: &mut Vec<AttachEffect>) {
    if state.is_slash_popup_open() {
        let matches = state.slash_matches();
        if !matches.is_empty() {
            let ctrl = ev.modifiers.contains(KeyModifiers::CONTROL);
            let alt = ev.modifiers.contains(KeyModifiers::ALT);
            match ev.code {
                KeyCode::Up => {
                    state.slash_selected = state.slash_selected.saturating_sub(1);
                    return;
                }
                KeyCode::Down => {
                    state.slash_selected = (state.slash_selected + 1).min(matches.len() - 1);
                    return;
                }
                KeyCode::Char('p' | 'P') if ctrl && !alt => {
                    state.slash_selected = state.slash_selected.saturating_sub(1);
                    return;
                }
                KeyCode::Char('n' | 'N') if ctrl && !alt => {
                    state.slash_selected = (state.slash_selected + 1).min(matches.len() - 1);
                    return;
                }
                KeyCode::Tab if !ctrl && !alt => {
                    let idx = state.slash_selected.min(matches.len() - 1);
                    if let Some(&cmd) = matches.get(idx) {
                        set_composer_single_line(&mut state.composer, cmd.completion_text());
                        state.slash_selected = 0;
                    }
                    return;
                }
                _ => {}
            }
        }
    }

    let prev = state.composer.lines().to_vec();
    state.composer.input(ev);
    if !is_slash_candidate(state.composer.lines()) {
        state.slash_dismissed = false;
        state.slash_selected = 0;
    } else if state.composer.lines() != prev.as_slice() {
        state.slash_selected = 0;
    }
}

pub(crate) fn apply_density_arg(
    density: &mut UiDensity,
    arg: Option<&str>,
    toast: &mut Option<String>,
) {
    match arg.map(str::trim).filter(|s| !s.is_empty()) {
        None => {
            *density = density.toggle();
            *toast = Some(format!("Density: {}", density.as_str()));
        }
        Some(val) if val.eq_ignore_ascii_case("comfortable") => {
            *density = UiDensity::Comfortable;
            *toast = Some("Density: comfortable".to_owned());
        }
        Some(val) if val.eq_ignore_ascii_case("compact") => {
            *density = UiDensity::Compact;
            *toast = Some("Density: compact".to_owned());
        }
        Some(_) => {
            *toast = Some("Usage: /density [comfortable|compact]".to_owned());
        }
    }
}

pub(crate) fn apply_images_arg(
    mode: &mut ImageMode,
    arg: Option<&str>,
    toast: &mut Option<String>,
) {
    match arg.map(str::trim).filter(|s| !s.is_empty()) {
        None => {
            *mode = mode.cycle();
            *toast = Some(format!("Images: {}", mode.label()));
        }
        Some(val) if val.eq_ignore_ascii_case("auto") => {
            *mode = ImageMode::Auto;
            *toast = Some("Images: auto".to_owned());
        }
        Some(val) if val.eq_ignore_ascii_case("kitty") => {
            *mode = ImageMode::Kitty;
            *toast = Some("Images: kitty".to_owned());
        }
        Some(val) if val.eq_ignore_ascii_case("halfblocks") => {
            *mode = ImageMode::Halfblocks;
            *toast = Some("Images: halfblocks".to_owned());
        }
        Some(val) if val.eq_ignore_ascii_case("dither") => {
            *mode = ImageMode::Dither;
            *toast = Some("Images: dither".to_owned());
        }
        Some(val) if val.eq_ignore_ascii_case("off") => {
            *mode = ImageMode::Off;
            *toast = Some("Images: off".to_owned());
        }
        Some(_) => {
            *toast = Some("Usage: /images [auto|kitty|halfblocks|dither|off]".to_owned());
        }
    }
}

pub(crate) fn apply_delivery_arg(
    delivery: &mut DeliveryMode,
    arg: Option<&str>,
    toast: &mut Option<String>,
) {
    match arg.map(str::trim).filter(|s| !s.is_empty()) {
        None => {
            *delivery = match delivery {
                DeliveryMode::Steer => DeliveryMode::Interrupt,
                DeliveryMode::Interrupt => DeliveryMode::Queue,
                DeliveryMode::Queue | DeliveryMode::Unknown(_) => DeliveryMode::Steer,
            };
            *toast = Some(format!("Delivery mode: {}", delivery_label(delivery)));
        }
        Some(val) if val.eq_ignore_ascii_case("steer") => {
            *delivery = DeliveryMode::Steer;
            *toast = Some("Delivery mode: steer".to_owned());
        }
        Some(val) if val.eq_ignore_ascii_case("interrupt") => {
            *delivery = DeliveryMode::Interrupt;
            *toast = Some("Delivery mode: interrupt".to_owned());
        }
        Some(val) if val.eq_ignore_ascii_case("queue") => {
            *delivery = DeliveryMode::Queue;
            *toast = Some("Delivery mode: queue".to_owned());
        }
        Some(_) => {
            *toast = Some("Usage: /delivery [steer|interrupt|queue]".to_owned());
        }
    }
}

pub(crate) fn apply_theme_arg(
    preset: &mut ThemePreset,
    arg: Option<&str>,
    toast: &mut Option<String>,
) {
    match arg.map(str::trim).filter(|s| !s.is_empty()) {
        None => {
            *preset = preset.cycle();
            *toast = Some(format!("Theme: {}", preset.as_str()));
        }
        Some(val) => {
            if let Some(parsed) = ThemePreset::parse_strict(val) {
                *preset = parsed;
                *toast = Some(format!("Theme: {}", preset.as_str()));
            } else {
                *toast = Some(
                    "Usage: /theme [auto|capy-warm|catppuccin|tokyo-night|charm-rose|mono]"
                        .to_owned(),
                );
            }
        }
    }
}

pub(crate) fn apply_splash_arg(
    splash: &mut SplashState,
    arg: Option<&str>,
    toast: &mut Option<String>,
) {
    match arg.map(str::trim).filter(|s| !s.is_empty()) {
        None => {
            splash.trigger();
            *toast = None;
        }
        Some(val) if val.eq_ignore_ascii_case("on") || val.eq_ignore_ascii_case("true") => {
            splash.trigger();
            *toast = Some("Screensaver active".to_owned());
        }
        Some(val) if val.eq_ignore_ascii_case("off") || val.eq_ignore_ascii_case("false") => {
            splash.dismiss();
            splash.enabled = false;
            *toast = Some("Splash disabled".to_owned());
        }
        Some(_) => {
            *toast = Some("Usage: /splash [on|off]".to_owned());
        }
    }
}

fn execute_slash_command(
    state: &mut AttachState,
    cmd: SlashCommand,
    arg: Option<String>,
    effects: &mut Vec<AttachEffect>,
) {
    if state.is_mission_chat {
        effects.push(AttachEffect::MissionSlash { cmd, arg });
        return;
    }

    match cmd {
        SlashCommand::Model => {
            state.open_modal(
                ModalKind::ModelPicker {
                    query: arg.unwrap_or_default(),
                    selected: 0,
                },
                effects,
            );
        }
        SlashCommand::Theme => {
            apply_theme_arg(
                &mut state.theme_preset,
                arg.as_deref(),
                &mut state.status_toast,
            );
        }
        SlashCommand::Splash => {
            apply_splash_arg(&mut state.splash, arg.as_deref(), &mut state.status_toast);
        }
        SlashCommand::Compact => state.toggle_density(),
        SlashCommand::Density => {
            apply_density_arg(&mut state.density, arg.as_deref(), &mut state.status_toast);
        }
        SlashCommand::Images => {
            apply_images_arg(
                &mut state.image_mode,
                arg.as_deref(),
                &mut state.status_toast,
            );
        }
        SlashCommand::Delivery => {
            apply_delivery_arg(&mut state.delivery, arg.as_deref(), &mut state.status_toast);
        }
        SlashCommand::Subagents => state.apply_key_action(KeyAction::ToggleSubagents, effects),
        SlashCommand::Tools => state.apply_key_action(KeyAction::ToggleToolCalls, effects),
        SlashCommand::Digest
        | SlashCommand::Captains
        | SlashCommand::Inbox
        | SlashCommand::Overview
        | SlashCommand::Map => {
            state.status_toast =
                Some("This command is available in `capy tui` Mission Control".to_owned());
        }
        SlashCommand::Refresh => state.apply_key_action(KeyAction::Refresh, effects),
        SlashCommand::Interrupt => {
            state.status_toast = Some("Requesting interrupt…".to_owned());
            effects.push(AttachEffect::InterruptThread);
        }
        SlashCommand::Open => state.apply_key_action(KeyAction::OpenExternalUrl, effects),
        SlashCommand::Mouse => state.apply_key_action(KeyAction::ToggleMouseCapture, effects),
        SlashCommand::Help => state.open_modal(ModalKind::Help, effects),
        SlashCommand::Quit => state.should_quit = true,
    }
}

#[allow(clippy::too_many_lines)]
fn apply_mouse(state: &mut AttachState, mouse: MouseEvent, effects: &mut Vec<AttachEffect>) {
    let col = mouse.column;
    let row = mouse.row;

    match mouse.kind {
        MouseEventKind::Down(MouseButton::Left) => {
            if state.modal.is_some() {
                if let Some(ModalKind::ImageLightbox { attachments, index }) = &mut state.modal {
                    if rect_contains(state.layout.lightbox_prev, col, row) {
                        step_lightbox_index(index, attachments.len(), -1);
                    } else if rect_contains(state.layout.lightbox_next, col, row) {
                        step_lightbox_index(index, attachments.len(), 1);
                    } else if !rect_contains(state.layout.modal_area, col, row) {
                        state.close_modal(effects);
                    }
                    state.dirty = true;
                    return;
                }
                if let Some(&(_, item_idx)) = state
                    .layout
                    .modal_rows
                    .iter()
                    .find(|(r, _)| rect_contains(*r, col, row))
                {
                    if let Some(
                        ModalKind::CommandPalette { selected, .. }
                        | ModalKind::ModelPicker { selected, .. },
                    ) = &mut state.modal
                    {
                        *selected = item_idx;
                    }
                    confirm_modal(state, effects);
                } else if !rect_contains(state.layout.modal_area, col, row) {
                    state.close_modal(effects);
                }
                state.dirty = true;
                return;
            }

            if state.is_slash_popup_open() {
                if let Some(&(_, match_idx)) = state
                    .layout
                    .slash_rows
                    .iter()
                    .find(|(r, _)| rect_contains(*r, col, row))
                {
                    let matches = state.slash_matches();
                    if let Some(&cmd) = matches.get(match_idx) {
                        reset_composer(&mut state.composer);
                        state.slash_dismissed = false;
                        state.slash_selected = 0;
                        execute_slash_command(state, cmd, None, effects);
                        state.dirty = true;
                    }
                    return;
                }
                if rect_contains(state.layout.slash_popup_area, col, row) {
                    return;
                }
            }

            if state.subagents_open
                && let Some(&(_, row_idx)) = state
                    .layout
                    .subagent_rows
                    .iter()
                    .find(|(r, _)| rect_contains(*r, col, row))
            {
                state.subagent_cursor = row_idx;
                select_subagent_row(state, effects);
                state.dirty = true;
                return;
            }

            if state.subagents_open && rect_contains(state.layout.subagents_area, col, row) {
                state.focus = Focus::Subagents;
                state.dirty = true;
                return;
            }

            if rect_contains(state.layout.composer_area, col, row) {
                state.selection = None;
                state.focus = Focus::Composer;
                state.dirty = true;
                return;
            }

            let _ = state.handle_transcript_mouse(mouse, effects);
        }
        MouseEventKind::Drag(MouseButton::Left) | MouseEventKind::Up(MouseButton::Left) => {
            if state.modal.is_none() {
                let _ = state.handle_transcript_mouse(mouse, effects);
            }
        }
        MouseEventKind::ScrollUp => {
            if state.modal.is_some() {
                if rect_contains(state.layout.modal_area, col, row) {
                    move_modal_selection(state, -1);
                    state.dirty = true;
                }
                return;
            }
            if state.is_slash_popup_open() && rect_contains(state.layout.slash_popup_area, col, row)
            {
                state.slash_selected = state.slash_selected.saturating_sub(1);
                state.dirty = true;
                return;
            }
            if state.subagents_open && rect_contains(state.layout.subagents_area, col, row) {
                state.subagent_cursor = state.subagent_cursor.saturating_sub(1);
                state.dirty = true;
                return;
            }
            state.scroll_up(3, effects);
            state.dirty = true;
        }
        MouseEventKind::ScrollDown => {
            if state.modal.is_some() {
                if rect_contains(state.layout.modal_area, col, row) {
                    move_modal_selection(state, 1);
                    state.dirty = true;
                }
                return;
            }
            if state.is_slash_popup_open() && rect_contains(state.layout.slash_popup_area, col, row)
            {
                let count = state.slash_matches().len();
                if count > 0 {
                    state.slash_selected = (state.slash_selected + 1).min(count - 1);
                    state.dirty = true;
                }
                return;
            }
            if state.subagents_open && rect_contains(state.layout.subagents_area, col, row) {
                let max_idx = state.subagents.len();
                if state.subagent_cursor < max_idx {
                    state.subagent_cursor += 1;
                    state.dirty = true;
                }
                return;
            }
            state.scroll_down(3);
            state.dirty = true;
        }
        _ => {}
    }
}

pub(crate) fn select_subagent_row(state: &mut AttachState, effects: &mut Vec<AttachEffect>) {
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

fn handle_escape(state: &mut AttachState, effects: &mut Vec<AttachEffect>) {
    match state.focus {
        Focus::Modal => state.close_modal(effects),
        Focus::Composer => {
            if state.is_slash_popup_open() {
                state.slash_dismissed = true;
                state.slash_selected = 0;
            } else if !cancel_unconfirmed_chip(state) {
                state.focus = Focus::Transcript;
            }
        }
        Focus::Subagents => state.focus = Focus::Transcript,
        Focus::Transcript => {
            if state.selection.take().is_some() {
                return;
            }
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

/// Handles trailing-backslash continuation (`\` + `Enter` -> newline),
/// deleting the backslash immediately before the cursor and inserting a newline.
pub(crate) fn try_backslash_newline(textarea: &mut TextArea<'_>) -> bool {
    let cursor = textarea.cursor();
    let (row, col) = (cursor.0, cursor.1);
    if col == 0 {
        return false;
    }
    let has_trailing_backslash = textarea
        .lines()
        .get(row)
        .and_then(|line| line.chars().nth(col - 1))
        == Some('\\');
    if !has_trailing_backslash {
        return false;
    }
    textarea.delete_char();
    textarea.insert_newline();
    true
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

    let text = state.composer.lines().join("\n");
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
    reset_composer(&mut state.composer);
    state.slash_dismissed = false;
    state.slash_selected = 0;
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
            _ => changed = true,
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

fn apply_subagent_stream_frames(
    state: &mut AttachState,
    subagent_id: &str,
    frames: &[StreamFrame],
) {
    if state.focused_subagent_id.as_deref() != Some(subagent_id) {
        return;
    }
    let mut changed = false;
    let reducer = state
        .subagent_reducer
        .get_or_insert_with(TranscriptReducer::new);
    for frame in frames {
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

pub(crate) fn oldest_ulid_cursor(messages: &[Message]) -> Option<String> {
    messages
        .iter()
        .find(|m| is_ulid_cursor(&m.id))
        .map(|m| m.id.clone())
}

fn resolve_initial_pagination(
    before_cursor: Option<String>,
    messages: &[Message],
) -> (Option<String>, bool) {
    if let Some(cursor) = before_cursor.filter(|s| !s.is_empty()) {
        return (Some(cursor), true);
    }
    let oldest = oldest_ulid_cursor(messages);
    if messages.len() >= HISTORY_PAGE_LIMIT {
        let has_more = oldest.is_some();
        (oldest, has_more)
    } else {
        (oldest, false)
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
