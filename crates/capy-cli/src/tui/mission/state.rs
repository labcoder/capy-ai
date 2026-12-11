//! Pure synchronous TEA state machine for `capy tui` Mission Control.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use capy_api::models::{
    Captain, CaptainDigest, DeliveryMode, Issue, IssueState, Message, MessageFile, ModelEntry,
    ModelListResponse, Project, Subagent, Thread, ThreadAskKind, ThreadStatus,
};
use capy_api::stream::StreamFrame;
use crossterm::event::{KeyEvent, KeyEventKind, MouseEvent, MouseEventKind};
use image::DynamicImage;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui_textarea::TextArea;

use crate::config::{ThemePreset, UiDensity};
use crate::term::osc7501::{BlockedKind, StatusRecord};
use crate::tui::dither::SplashState;
use crate::tui::images::{ImageCache, ImageConfig, ImageMode};
use crate::tui::keymap::Focus;
use crate::tui::mission::MissionView;
use crate::tui::mission::actions::{
    apply_key_action, apply_mouse, apply_mouse_scroll, apply_paste, execute_slash_command,
};
use crate::tui::mission::digest::{DigestLoadStatus, DigestState};
use crate::tui::mission::inbox::{InboxItem, build_inbox_items};
use crate::tui::mission::keymap::{MissionFocus, map_mission_key};
use crate::tui::mission::map::{MapHitNode, MapState, MapTopology, build_map_topology};
use crate::tui::mission::overview::{OverviewState, UsageBalanceStatus};
use crate::tui::mission::tree::{CrewTree, TreeHitRow};
use crate::tui::modal::{ModelPickerItem, filtered_model_items, filtered_models};
use crate::tui::osc_sync::build_mission_osc7501_record;
use crate::tui::state::{
    AskReplyState, AttachAction, AttachEffect, AttachState, DEFAULT_MODELS, StreamHealth,
    delivery_label, reduce as reduce_attach, short_id,
};
use crate::tui::widgets::NARROW_BREAKPOINT;

pub use crate::tui::mission::modal::{
    MissionModal, MissionPaletteCommand, filtered_mission_commands,
};
pub use crate::tui::modal::{ImageThumbnailHit, LightboxItem};

/// Active pane when terminal width is below 80 columns (Rex iOS / narrow split).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NarrowPane {
    #[default]
    List,
    Chat,
}

/// Aggregate status summary across unique visible Mission Control threads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MissionSummary {
    pub working: usize,
    pub needs_you: usize,
    pub failed: usize,
    pub idle: usize,
    pub top_blocked_kind: Option<BlockedKind>,
}

impl MissionSummary {
    /// Converts this aggregate summary into a root-only OSC 7501 record.
    pub fn to_osc7501_record(self) -> StatusRecord {
        build_mission_osc7501_record(
            self.working,
            self.needs_you,
            self.failed,
            self.idle,
            self.top_blocked_kind,
        )
    }
}

/// Synchronous input events handled by [`reduce`].
#[derive(Debug, Clone)]
pub enum MissionAction {
    Key(KeyEvent),
    Paste(String),
    Mouse(MouseEvent),
    MouseScrollUp(u16),
    MouseScrollDown(u16),
    FocusChanged(bool),
    Resize(u16, u16),
    ModelsLoaded(ModelListResponse),
    SnapshotLoaded {
        captains: Vec<Captain>,
        threads: Vec<Thread>,
    },
    SnapshotFailed(String),
    CrewLoaded {
        captain_id: String,
        crew: Vec<Thread>,
    },
    CrewLoadFailed {
        captain_id: String,
        error: String,
    },
    DigestLoaded {
        captain_id: String,
        digest: CaptainDigest,
    },
    DigestLoadFailed {
        captain_id: String,
        error: String,
    },
    ThreadLoaded {
        thread_id: String,
        thread: Box<Thread>,
        messages: Vec<Message>,
        subagents: Vec<Subagent>,
        before_cursor: Option<String>,
    },
    OlderMessagesLoaded {
        thread_id: String,
        messages: Vec<Message>,
        before_cursor: Option<String>,
    },
    OlderMessagesFailed {
        thread_id: String,
        error: String,
    },
    ThreadRefreshed {
        thread_id: String,
        thread: Box<Thread>,
    },
    SubagentsRefreshed {
        thread_id: String,
        subagents: Vec<Subagent>,
    },
    ThreadStreamFrames {
        thread_id: String,
        frames: Vec<StreamFrame>,
    },
    ThreadStreamHealth {
        thread_id: String,
        health: StreamHealth,
    },
    SubagentLoaded {
        thread_id: String,
        subagent_id: String,
        messages: Vec<Message>,
    },
    SubagentStreamFrames {
        thread_id: String,
        subagent_id: String,
        frames: Vec<StreamFrame>,
    },
    ChipUploaded {
        thread_id: String,
        chip_id: u64,
        file: MessageFile,
    },
    ChipUploadFailed {
        thread_id: String,
        chip_id: u64,
        error: String,
    },
    MessageSent {
        thread_id: String,
        receipt_id: String,
        deduped: bool,
        was_conversation_ask: bool,
    },
    MessageSendFailed {
        thread_id: String,
        error: String,
    },
    InboxReplySent {
        thread_id: String,
        receipt_id: String,
    },
    InboxReplyFailed {
        thread_id: String,
        error: String,
    },
    InterruptSent(String),
    InterruptFailed(String),
    ImageLoaded {
        thread_id: String,
        file_id: String,
        image: Arc<DynamicImage>,
    },
    ImageFailed {
        thread_id: String,
        file_id: String,
        error: String,
    },
    ImageTooLarge {
        thread_id: String,
        file_id: String,
    },
    AvatarImageLoaded {
        key: String,
        image: Arc<DynamicImage>,
    },
    AvatarImageFailed {
        key: String,
        error: String,
    },
    AvatarImageTooLarge {
        key: String,
    },
    OverviewLoaded {
        projects: Vec<Project>,
        issue_states: Vec<IssueState>,
        open_issues: Vec<Issue>,
        balance: UsageBalanceStatus,
    },
    OverviewFailed(String),
    Tick,
    FreshnessUpdated(u64),
}

/// Async/IO side effects emitted by [`reduce`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MissionEffect {
    RefreshSnapshot,
    LoadCaptainCrew(String),
    LoadCaptainDigest(String),
    LoadOverview,
    FocusThread(String),
    FocusSubagentStream {
        thread_id: String,
        subagent_id: Option<String>,
    },
    SendMessage {
        thread_id: String,
        text: String,
        files: Vec<MessageFile>,
        delivery: DeliveryMode,
        model: Option<String>,
        client_key: String,
        was_conversation_ask: bool,
    },
    SendInboxReply {
        thread_id: String,
        text: String,
        delivery: DeliveryMode,
        client_key: String,
    },
    UploadFile {
        thread_id: String,
        chip_id: u64,
        path: PathBuf,
    },
    RefreshThread(String),
    RefreshActiveAll(String),
    InterruptThread(String),
    SetMouseCapture(bool),
    OpenUrl(String),
    CopyToClipboard(String),
    LoadOlderMessages {
        thread_id: String,
        before: String,
    },
    TriggerModalMotion,
    TriggerDrawerMotion,
    ClearModalMotion,
    SyncOsc7501,
}

/// Complete synchronous UI state for `capy tui` Mission Control.
#[allow(clippy::struct_excessive_bools)]
pub struct MissionState {
    pub project_label: Option<String>,
    pub view: MissionView,
    pub focus: MissionFocus,
    pub prev_focus: MissionFocus,
    pub narrow_pane: NarrowPane,
    pub viewport_width: u16,
    pub tree: CrewTree,
    pub digest: DigestState,
    pub overview: OverviewState,
    pub map: MapState,
    pub active_thread_id: Option<String>,
    pub chat: Option<AttachState>,
    pub inbox_cursor: usize,
    pub inbox_composer: TextArea<'static>,
    pub inbox_sending: bool,
    pub inbox_reply_states: BTreeMap<String, AskReplyState>,
    pub modal: Option<MissionModal>,
    pub delivery: DeliveryMode,
    pub mouse_captured: bool,
    pub window_focused: bool,
    pub refreshing_snapshot: bool,
    pub refreshed_secs_ago: u64,
    pub status_toast: Option<String>,
    pub should_quit: bool,
    pub dirty: bool,
    pub image_mode: ImageMode,
    pub image_config: ImageConfig,
    pub avatar_cache: ImageCache,
    pub density: UiDensity,
    pub theme_preset: ThemePreset,
    pub splash: SplashState,
    pub backdrop_phase: f32,
    pub reduced_motion: bool,
    pub model_catalog: Vec<ModelEntry>,
    pub default_model_id: Option<String>,
    pub layout: MissionHitMap,
}

/// Hit-tested layout rectangles populated on each rendered frame for `capy tui`.
#[derive(Debug, Clone, Default)]
pub struct MissionHitMap {
    pub tab_captains: Rect,
    pub tab_inbox: Rect,
    pub tab_overview: Rect,
    pub tab_map: Rect,
    pub sidebar_area: Rect,
    pub tree_rows: Vec<TreeHitRow>,
    pub links: Vec<(Rect, String)>,
    pub digest_area: Rect,
    pub inbox_list_area: Rect,
    pub inbox_rows: Vec<(Rect, usize)>,
    pub inbox_detail_area: Rect,
    pub inbox_composer_area: Rect,
    pub overview_area: Rect,
    pub map_area: Rect,
    pub map_col_rects: [Rect; 3],
    pub map_nodes: Vec<MapHitNode>,
    pub modal_area: Rect,
    pub modal_rows: Vec<(Rect, usize)>,
    pub lightbox_prev: Rect,
    pub lightbox_next: Rect,
}

impl MissionState {
    /// Creates a new Mission Control state for `view` and `mouse_captured`.
    pub fn new(view: MissionView, project_label: Option<String>, mouse_captured: bool) -> Self {
        let mut inbox_composer = TextArea::default();
        inbox_composer.set_cursor_line_style(Style::default());
        Self {
            project_label,
            view,
            focus: MissionFocus::Sidebar,
            prev_focus: MissionFocus::Sidebar,
            narrow_pane: NarrowPane::List,
            viewport_width: 120,
            tree: CrewTree::new(),
            digest: DigestState::default(),
            overview: OverviewState::default(),
            map: MapState::default(),
            active_thread_id: None,
            chat: None,
            inbox_cursor: 0,
            inbox_composer,
            inbox_sending: false,
            inbox_reply_states: BTreeMap::new(),
            modal: None,
            delivery: DeliveryMode::Steer,
            mouse_captured,
            window_focused: true,
            refreshing_snapshot: false,
            refreshed_secs_ago: 0,
            status_toast: None,
            should_quit: false,
            dirty: true,
            image_mode: ImageMode::Auto,
            image_config: ImageConfig::for_tests(),
            avatar_cache: ImageCache::new(),
            density: UiDensity::Comfortable,
            theme_preset: ThemePreset::Auto,
            splash: SplashState::default(),
            backdrop_phase: 0.0,
            reduced_motion: false,
            model_catalog: Vec::new(),
            default_model_id: None,
            layout: MissionHitMap::default(),
        }
    }

    /// Configures inline image preview mode and terminal image capabilities.
    #[must_use]
    pub fn with_image_settings(mut self, mode: ImageMode, config: ImageConfig) -> Self {
        self.image_mode = mode;
        self.image_config = config;
        if let Some(chat) = &mut self.chat {
            chat.image_mode = mode;
            chat.image_config = config;
        }
        self
    }

    /// Configures UI layout density (`comfortable` or `compact`).
    #[must_use]
    pub fn with_density(mut self, density: UiDensity) -> Self {
        self.density = density;
        if let Some(chat) = &mut self.chat {
            chat.density = density;
        }
        self
    }

    /// Configures the active theme preset.
    #[must_use]
    pub fn with_theme_preset(mut self, preset: ThemePreset) -> Self {
        self.theme_preset = preset;
        if let Some(chat) = &mut self.chat {
            chat.theme_preset = preset;
        }
        self
    }

    /// Enables or disables the startup welcome splash overlay.
    #[must_use]
    pub const fn with_splash(mut self, enabled: bool) -> Self {
        self.splash = SplashState::new(enabled);
        self
    }

    /// Configures reduced-motion preference for ambient backdrop/splash animation.
    #[must_use]
    pub fn with_reduced_motion(mut self, reduced: bool) -> Self {
        self.reduced_motion = reduced;
        if let Some(chat) = &mut self.chat {
            chat.reduced_motion = reduced;
        }
        self
    }

    /// Cycles the active theme preset live.
    pub fn cycle_theme(&mut self) {
        self.theme_preset = self.theme_preset.cycle();
        if let Some(chat) = &mut self.chat {
            chat.theme_preset = self.theme_preset;
        }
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
        if self.splash.active {
            return true;
        }
        match self.view {
            MissionView::Captains => self
                .chat
                .as_ref()
                .is_none_or(AttachState::has_ambient_backdrop),
            MissionView::Inbox => self.inbox_items().is_empty(),
            MissionView::Overview | MissionView::Map => false,
        }
    }

    /// Toggles live UI density between `comfortable` and `compact`.
    pub fn toggle_density(&mut self) {
        self.density = self.density.toggle();
        if let Some(chat) = &mut self.chat {
            chat.density = self.density;
        }
        self.status_toast = Some(format!("Density: {}", self.density.as_str()));
        self.dirty = true;
    }

    /// Cycles runtime inline image preview mode (`auto` -> `halfblocks` -> `off` -> `auto`).
    pub fn cycle_image_mode(&mut self) {
        self.image_mode = self.image_mode.cycle();
        if let Some(chat) = &mut self.chat {
            chat.image_mode = self.image_mode;
        }
        self.status_toast = Some(format!("Images: {}", self.image_mode.label()));
        self.dirty = true;
    }

    /// Returns `true` when rendering in single-column narrow mode (`< 80` cols).
    pub const fn is_narrow(&self) -> bool {
        self.viewport_width < NARROW_BREAKPOINT
    }

    /// Returns `true` when the active chat pane is currently streaming tokens or tool calls.
    pub fn is_streaming(&self) -> bool {
        self.view == MissionView::Captains
            && self.chat.as_ref().is_some_and(AttachState::is_streaming)
    }

    /// Returns `true` when the active chat composer has an unconfirmed paste attach chip.
    pub fn has_unconfirmed_chip(&self) -> bool {
        self.view == MissionView::Captains
            && self
                .chat
                .as_ref()
                .is_some_and(AttachState::has_unconfirmed_chip)
    }

    /// Builds the deduplicated Needs-You Inbox list.
    pub fn inbox_items(&self) -> Vec<InboxItem> {
        build_inbox_items(&self.tree, &self.inbox_reply_states)
    }

    /// Derives the live Project -> Captain -> Crew topology for View 4 (`[4] Map`).
    pub fn map_topology(&self) -> MapTopology {
        let active_subagents = self
            .chat
            .as_ref()
            .filter(|c| !c.subagents.is_empty())
            .map(|c| (c.thread_id.as_str(), c.subagents.len()));
        build_map_topology(
            &self.overview.projects,
            &self.tree,
            self.project_label.as_deref(),
            active_subagents,
            &self.map,
        )
    }

    /// Clamps Map selection indices and lazily requests crew for the selected Captain if unloaded.
    pub fn sync_map_and_lazy_load(&mut self, effects: &mut Vec<MissionEffect>) {
        let topo = self.map_topology();
        self.map.clamp(&topo);
        if let Some((cap_id, _)) = topo.selected_captain_target()
            && self.tree.request_crew_load(&cap_id)
        {
            effects.push(MissionEffect::LoadCaptainCrew(cap_id));
        }
    }

    /// Computes the deduplicated thread summary used for root-only OSC 7501 emission.
    pub fn summary(&self) -> MissionSummary {
        let mut summary = MissionSummary::default();
        for thread in self.tree.all_visible_threads() {
            if thread.needs_you {
                summary.needs_you += 1;
                if summary.top_blocked_kind.is_none() {
                    summary.top_blocked_kind = Some(blocked_kind_for_thread(&thread));
                }
            } else {
                match thread.status {
                    ThreadStatus::Working | ThreadStatus::Waiting => summary.working += 1,
                    ThreadStatus::Failed => summary.failed += 1,
                    ThreadStatus::Idle | ThreadStatus::Archived | ThreadStatus::Unknown(_) => {
                        summary.idle += 1;
                    }
                }
            }
        }
        summary
    }

    /// Human-readable snapshot freshness indicator for the top bar.
    pub fn freshness_label(&self) -> String {
        if self.refreshing_snapshot {
            "refreshing…".to_owned()
        } else if self.refreshed_secs_ago == 0 {
            "refreshed just now".to_owned()
        } else {
            format!("refreshed {}s ago", self.refreshed_secs_ago)
        }
    }

    /// Immediately switches the active live chat pane to `thread_id` (0ms state swap).
    pub fn activate_thread(&mut self, thread_id: &str, effects: &mut Vec<MissionEffect>) {
        if self.active_thread_id.as_deref() == Some(thread_id) && self.chat.is_some() {
            return;
        }

        let prev_delivery = self.delivery.clone();
        let prev_expand_tools = self.chat.as_ref().is_some_and(|c| c.expand_tools);
        let prev_models = self
            .chat
            .as_ref()
            .map(|c| c.known_models.clone())
            .unwrap_or_default();
        let prev_image_cache = self.chat.take().map_or_else(ImageCache::new, |mut c| {
            c.image_cache.reset_loading();
            c.image_cache
        });

        let mut next_chat = match self.tree.find_thread(thread_id) {
            Some(preview) => AttachState::from_thread_preview(preview, self.mouse_captured),
            None => AttachState::new(thread_id, false, self.mouse_captured),
        };
        next_chat.delivery = prev_delivery;
        next_chat.expand_tools = prev_expand_tools;
        next_chat.image_mode = self.image_mode;
        next_chat.image_config = self.image_config;
        next_chat.image_cache = prev_image_cache;
        next_chat.density = self.density;
        next_chat.theme_preset = self.theme_preset;
        next_chat.reduced_motion = self.reduced_motion;
        next_chat.backdrop_phase = self.backdrop_phase;
        if let Some(cap) = self.tree.captains.iter().find(|c| c.id == thread_id) {
            next_chat.captain_badge = Some((cap.name.clone(), cap.avatar.clone()));
        }
        next_chat.is_mission_chat = true;
        next_chat.model_catalog.clone_from(&self.model_catalog);
        next_chat
            .default_model_id
            .clone_from(&self.default_model_id);
        for m in prev_models {
            next_chat.record_known_model(Some(&m));
        }
        if self.inbox_reply_states.get(thread_id) == Some(&AskReplyState::RefreshingAfterReply) {
            next_chat.ask_reply_state = AskReplyState::RefreshingAfterReply;
        }

        self.active_thread_id = Some(thread_id.to_owned());
        self.chat = Some(next_chat);
        self.dirty = true;
        effects.push(MissionEffect::FocusThread(thread_id.to_owned()));
    }

    /// Resolves the Captain ID relevant to the current cursor or active chat thread.
    pub fn target_captain_for_digest(&self) -> Option<(String, String)> {
        if self.view == MissionView::Map {
            return self.map_topology().selected_captain_target();
        }
        if self.focus == MissionFocus::Sidebar
            && let Some(row) = self.tree.selected_row()
            && let Some(cap_id) = row.captain_id()
        {
            let name = self
                .tree
                .captain_name(cap_id)
                .unwrap_or("Captain")
                .to_owned();
            return Some((cap_id.to_owned(), name));
        }
        if let Some(chat) = &self.chat {
            if let Some(name) = self.tree.captain_name(&chat.thread_id) {
                return Some((chat.thread_id.clone(), name.to_owned()));
            }
            if let Some(cap) = chat.thread.as_ref().and_then(|t| t.captain.as_ref()) {
                return Some((cap.jam_id.clone(), cap.name.clone()));
            }
        }
        if let Some(row) = self.tree.selected_row()
            && let Some(cap_id) = row.captain_id()
        {
            let name = self
                .tree
                .captain_name(cap_id)
                .unwrap_or("Captain")
                .to_owned();
            return Some((cap_id.to_owned(), name));
        }
        None
    }

    /// Returns the filtered model IDs for the Model Picker modal.
    pub fn filtered_models(&self, query: &str) -> Vec<String> {
        if self.model_catalog.is_empty() {
            let known: Vec<String> = self.chat.as_ref().map_or_else(
                || DEFAULT_MODELS.iter().map(|s| (*s).to_owned()).collect(),
                |c| c.known_models.clone(),
            );
            filtered_models(&known, query)
        } else {
            self.filtered_model_items(query)
                .into_iter()
                .map(|m| m.id)
                .collect()
        }
    }

    /// Returns rich, fuzzy-filtered model entries for the Model Picker modal.
    pub fn filtered_model_items(&self, query: &str) -> Vec<ModelPickerItem> {
        let fallback_default: Vec<String>;
        let known: &[String] = if let Some(chat) = &self.chat {
            &chat.known_models
        } else {
            fallback_default = DEFAULT_MODELS.iter().map(|s| (*s).to_owned()).collect();
            &fallback_default
        };
        filtered_model_items(
            &self.model_catalog,
            known,
            self.default_model_id.as_deref(),
            query,
        )
    }

    /// Returns `true` when the active chat composer's `/` slash popup is visible.
    pub fn has_slash_popup_open(&self) -> bool {
        self.view == MissionView::Captains
            && self.focus == MissionFocus::Composer
            && self
                .chat
                .as_ref()
                .is_some_and(AttachState::is_slash_popup_open)
    }

    pub(crate) fn clamp_inbox_cursor(&mut self) {
        let count = self.inbox_items().len();
        if count == 0 {
            self.inbox_cursor = 0;
        } else if self.inbox_cursor >= count {
            self.inbox_cursor = count - 1;
        }
    }

    pub(crate) fn open_modal(&mut self, modal: MissionModal, effects: &mut Vec<MissionEffect>) {
        if self.focus != MissionFocus::Modal {
            self.prev_focus = self.focus;
        }
        self.modal = Some(modal);
        self.focus = MissionFocus::Modal;
        self.dirty = true;
        effects.push(MissionEffect::TriggerModalMotion);
    }

    pub(crate) fn close_modal(&mut self, effects: &mut Vec<MissionEffect>) {
        self.modal = None;
        self.focus = self.prev_focus;
        self.dirty = true;
        effects.push(MissionEffect::ClearModalMotion);
    }

    pub(crate) fn cycle_delivery(&mut self) {
        self.delivery = match self.delivery {
            DeliveryMode::Steer => DeliveryMode::Interrupt,
            DeliveryMode::Interrupt => DeliveryMode::Queue,
            DeliveryMode::Queue | DeliveryMode::Unknown(_) => DeliveryMode::Steer,
        };
        if let Some(chat) = &mut self.chat {
            chat.delivery = self.delivery.clone();
        }
        self.status_toast = Some(format!("Delivery mode: {}", delivery_label(&self.delivery)));
        self.dirty = true;
    }
}

/// Pure TEA reducer for `capy tui` Mission Control.
#[allow(clippy::too_many_lines)]
pub fn reduce(state: &mut MissionState, action: MissionAction) -> Vec<MissionEffect> {
    let mut effects = Vec::new();

    if state.splash.active {
        match &action {
            MissionAction::Key(key) if key.kind == KeyEventKind::Press => {
                state.splash.dismiss();
                state.dirty = true;
                return effects;
            }
            MissionAction::Mouse(mouse) if matches!(mouse.kind, MouseEventKind::Down(_)) => {
                state.splash.dismiss();
                state.dirty = true;
                return effects;
            }
            _ => {}
        }
    }

    match action {
        MissionAction::Key(key) => {
            let mapped =
                map_mission_key(state.focus, state.view, key, state.has_unconfirmed_chip());
            apply_key_action(state, mapped, &mut effects);
        }
        MissionAction::Paste(raw) => apply_paste(state, raw),
        MissionAction::Mouse(mouse) => apply_mouse(state, mouse, &mut effects),
        MissionAction::MouseScrollUp(lines) => {
            apply_mouse_scroll(state, true, lines, &mut effects);
        }
        MissionAction::MouseScrollDown(lines) => {
            apply_mouse_scroll(state, false, lines, &mut effects);
        }
        MissionAction::ModelsLoaded(resp) => {
            state.default_model_id = resp.default_model_id().map(str::to_owned);
            state.model_catalog.clone_from(&resp.items);
            if let Some(chat) = &mut state.chat {
                chat.apply_models_loaded(resp);
            }
            state.dirty = true;
        }
        MissionAction::FocusChanged(focused) => {
            state.window_focused = focused;
            state.dirty = true;
        }
        MissionAction::Resize(w, h) => {
            state.viewport_width = w;
            if let Some(chat) = &mut state.chat {
                let _ = reduce_attach(chat, AttachAction::Resize(w, h));
            }
            state.dirty = true;
        }
        MissionAction::SnapshotLoaded { captains, threads } => {
            state.refreshing_snapshot = false;
            state.refreshed_secs_ago = 0;
            if let Some(auto_cap_id) = state.tree.apply_snapshot(captains, threads)
                && state.tree.expand_captain(&auto_cap_id)
            {
                effects.push(MissionEffect::LoadCaptainCrew(auto_cap_id));
            }
            let cleared: Vec<String> = state
                .inbox_reply_states
                .keys()
                .filter(|id| state.tree.find_thread(id).is_some_and(|t| !t.needs_you))
                .cloned()
                .collect();
            for id in cleared {
                state.inbox_reply_states.remove(&id);
            }
            if let Some(cap_id) = state.digest.captain_id.as_deref()
                && let Some(cap) = state.tree.captains.iter().find(|c| c.id == cap_id)
            {
                state.digest.captain_avatar.clone_from(&cap.avatar);
            }
            if let Some(active_id) = state.active_thread_id.clone() {
                if let Some(cap) = state.tree.captains.iter().find(|c| c.id == active_id)
                    && let Some(chat) = &mut state.chat
                {
                    chat.captain_badge = Some((cap.name.clone(), cap.avatar.clone()));
                }
                if let Some(fresh) = state.tree.find_thread(&active_id) {
                    forward_attach(
                        state,
                        &active_id,
                        AttachAction::ThreadRefreshed(Box::new(fresh)),
                        &mut effects,
                    );
                }
            }
            state.clamp_inbox_cursor();
            let topo = state.map_topology();
            state.map.clamp(&topo);
            state.dirty = true;
            effects.push(MissionEffect::SyncOsc7501);
        }
        MissionAction::SnapshotFailed(err) => {
            state.refreshing_snapshot = false;
            state.status_toast = Some(format!("Snapshot refresh failed: {err}"));
            state.dirty = true;
        }
        MissionAction::CrewLoaded { captain_id, crew } => {
            state.tree.apply_captain_crew(&captain_id, crew);
            state.clamp_inbox_cursor();
            let topo = state.map_topology();
            state.map.clamp(&topo);
            state.dirty = true;
            effects.push(MissionEffect::SyncOsc7501);
        }
        MissionAction::CrewLoadFailed { captain_id, error } => {
            state.tree.mark_crew_load_failed(&captain_id);
            state.status_toast = Some(format!("Crew load failed: {error}"));
            state.dirty = true;
        }
        MissionAction::DigestLoaded { captain_id, digest } => {
            state
                .digest
                .cache
                .insert(captain_id, DigestLoadStatus::Loaded(digest));
            state.dirty = true;
        }
        MissionAction::DigestLoadFailed { captain_id, error } => {
            state
                .digest
                .cache
                .insert(captain_id, DigestLoadStatus::Failed(error));
            state.dirty = true;
        }
        MissionAction::ThreadLoaded {
            thread_id,
            thread,
            messages,
            subagents,
            before_cursor,
        } => {
            state.tree.update_thread(&thread);
            if !thread.needs_you {
                state.inbox_reply_states.remove(&thread_id);
            }
            forward_attach(
                state,
                &thread_id,
                AttachAction::InitialLoaded {
                    thread,
                    messages,
                    subagents,
                    before_cursor,
                },
                &mut effects,
            );
            state.clamp_inbox_cursor();
            effects.push(MissionEffect::SyncOsc7501);
        }
        MissionAction::OlderMessagesLoaded {
            thread_id,
            messages,
            before_cursor,
        } => {
            forward_attach(
                state,
                &thread_id,
                AttachAction::OlderMessagesLoaded {
                    messages,
                    before_cursor,
                },
                &mut effects,
            );
        }
        MissionAction::OlderMessagesFailed { thread_id, error } => {
            forward_attach(
                state,
                &thread_id,
                AttachAction::OlderMessagesFailed(error),
                &mut effects,
            );
        }
        MissionAction::ThreadRefreshed { thread_id, thread } => {
            state.tree.update_thread(&thread);
            if !thread.needs_you {
                state.inbox_reply_states.remove(&thread_id);
            }
            forward_attach(
                state,
                &thread_id,
                AttachAction::ThreadRefreshed(thread),
                &mut effects,
            );
            state.clamp_inbox_cursor();
            state.dirty = true;
            effects.push(MissionEffect::SyncOsc7501);
        }
        MissionAction::SubagentsRefreshed {
            thread_id,
            subagents,
        } => {
            forward_attach(
                state,
                &thread_id,
                AttachAction::SubagentsRefreshed(subagents),
                &mut effects,
            );
        }
        MissionAction::ThreadStreamFrames { thread_id, frames } => {
            forward_attach(
                state,
                &thread_id,
                AttachAction::StreamFrames(frames),
                &mut effects,
            );
        }
        MissionAction::ThreadStreamHealth { thread_id, health } => {
            forward_attach(
                state,
                &thread_id,
                AttachAction::StreamHealthChanged(health),
                &mut effects,
            );
        }
        MissionAction::SubagentLoaded {
            thread_id,
            subagent_id,
            messages,
        } => {
            forward_attach(
                state,
                &thread_id,
                AttachAction::SubagentLoaded {
                    subagent_id,
                    messages,
                },
                &mut effects,
            );
        }
        MissionAction::SubagentStreamFrames {
            thread_id,
            subagent_id,
            frames,
        } => {
            forward_attach(
                state,
                &thread_id,
                AttachAction::SubagentStreamFrames {
                    subagent_id,
                    frames,
                },
                &mut effects,
            );
        }
        MissionAction::ChipUploaded {
            thread_id,
            chip_id,
            file,
        } => {
            forward_attach(
                state,
                &thread_id,
                AttachAction::ChipUploaded { chip_id, file },
                &mut effects,
            );
        }
        MissionAction::ChipUploadFailed {
            thread_id,
            chip_id,
            error,
        } => {
            forward_attach(
                state,
                &thread_id,
                AttachAction::ChipUploadFailed { chip_id, error },
                &mut effects,
            );
        }
        MissionAction::MessageSent {
            thread_id,
            receipt_id,
            deduped,
            was_conversation_ask,
        } => {
            if was_conversation_ask {
                state
                    .inbox_reply_states
                    .insert(thread_id.clone(), AskReplyState::RefreshingAfterReply);
            }
            forward_attach(
                state,
                &thread_id,
                AttachAction::MessageSent {
                    receipt_id,
                    deduped,
                    was_conversation_ask,
                },
                &mut effects,
            );
        }
        MissionAction::MessageSendFailed { thread_id, error } => {
            forward_attach(
                state,
                &thread_id,
                AttachAction::MessageSendFailed(error),
                &mut effects,
            );
        }
        MissionAction::InboxReplySent {
            thread_id,
            receipt_id,
        } => {
            state.inbox_sending = false;
            state
                .inbox_reply_states
                .insert(thread_id.clone(), AskReplyState::RefreshingAfterReply);
            if let Some(chat) = &mut state.chat
                && chat.thread_id == thread_id
            {
                chat.ask_reply_state = AskReplyState::RefreshingAfterReply;
            }
            state.status_toast = Some(format!(
                "Reply sent ({}) — refreshing…",
                short_id(&receipt_id)
            ));
            state.dirty = true;
            effects.push(MissionEffect::RefreshThread(thread_id));
        }
        MissionAction::InboxReplyFailed { error, .. } => {
            state.inbox_sending = false;
            state.status_toast = Some(format!("Reply failed: {error}"));
            state.dirty = true;
        }
        MissionAction::InterruptSent(thread_id) => {
            state.status_toast = Some("Interrupt requested".to_owned());
            state.dirty = true;
            effects.push(MissionEffect::RefreshThread(thread_id));
        }
        MissionAction::InterruptFailed(err) => {
            state.status_toast = Some(format!("Interrupt failed: {err}"));
            state.dirty = true;
        }
        MissionAction::ImageLoaded {
            thread_id,
            file_id,
            image,
        } => {
            forward_attach(
                state,
                &thread_id,
                AttachAction::ImageLoaded { file_id, image },
                &mut effects,
            );
        }
        MissionAction::ImageFailed {
            thread_id,
            file_id,
            error,
        } => {
            forward_attach(
                state,
                &thread_id,
                AttachAction::ImageFailed { file_id, error },
                &mut effects,
            );
        }
        MissionAction::ImageTooLarge { thread_id, file_id } => {
            forward_attach(
                state,
                &thread_id,
                AttachAction::ImageTooLarge { file_id },
                &mut effects,
            );
        }
        MissionAction::AvatarImageLoaded { key, image } => {
            state.avatar_cache.insert_decoded(key, image);
            state.dirty = true;
        }
        MissionAction::AvatarImageFailed { key, error } => {
            state.avatar_cache.mark_failed(key, error);
            state.dirty = true;
        }
        MissionAction::AvatarImageTooLarge { key } => {
            state.avatar_cache.mark_too_large(key);
            state.dirty = true;
        }
        MissionAction::OverviewLoaded {
            projects,
            issue_states,
            open_issues,
            balance,
        } => {
            state
                .overview
                .apply_loaded(projects, issue_states, open_issues, balance);
            let topo = state.map_topology();
            state.map.clamp(&topo);
            state.dirty = true;
        }
        MissionAction::OverviewFailed(err) => {
            state.overview.apply_failed(err.clone());
            state.status_toast = Some(format!("Overview load failed: {err}"));
            state.dirty = true;
        }
        MissionAction::Tick => {
            if let Some(chat) = &mut state.chat
                && chat.is_streaming()
            {
                chat.spinner_tick = chat.spinner_tick.wrapping_add(1);
            }
            if state.splash.active {
                let _ = state.splash.advance(125, state.reduced_motion);
                if !state.reduced_motion || !state.splash.active {
                    state.dirty = true;
                }
            } else if state.has_ambient_backdrop() && !state.reduced_motion {
                state.backdrop_phase = (state.backdrop_phase + 0.125) % 1024.0;
                if let Some(chat) = &mut state.chat {
                    chat.backdrop_phase = state.backdrop_phase;
                }
                state.dirty = true;
            }
        }
        MissionAction::FreshnessUpdated(secs) => {
            if state.refreshed_secs_ago != secs {
                state.refreshed_secs_ago = secs;
                state.dirty = true;
            }
        }
    }

    effects
}

pub(crate) fn forward_attach(
    state: &mut MissionState,
    thread_id: &str,
    action: AttachAction,
    effects: &mut Vec<MissionEffect>,
) {
    let Some(chat) = &mut state.chat else {
        return;
    };
    if chat.thread_id != thread_id {
        return;
    }
    let attach_effects = reduce_attach(chat, action);
    if let Some(toast) = chat.status_toast.take() {
        state.status_toast = Some(toast);
    }
    if chat.dirty {
        state.dirty = true;
        chat.dirty = false;
    }
    let mut passthrough = Vec::new();
    let mut slash_cmds = Vec::new();
    for eff in attach_effects {
        match eff {
            AttachEffect::MissionSlash { cmd, arg } => slash_cmds.push((cmd, arg)),
            other => passthrough.push(other),
        }
    }
    map_attach_effects(thread_id, passthrough, effects);
    for (cmd, arg) in slash_cmds {
        execute_slash_command(state, cmd, arg, effects);
    }
}

pub(crate) fn map_attach_effects(
    thread_id: &str,
    attach_effects: Vec<AttachEffect>,
    out: &mut Vec<MissionEffect>,
) {
    for eff in attach_effects {
        match eff {
            AttachEffect::SendMessage {
                text,
                files,
                delivery,
                model,
                client_key,
                was_conversation_ask,
            } => out.push(MissionEffect::SendMessage {
                thread_id: thread_id.to_owned(),
                text,
                files,
                delivery,
                model,
                client_key,
                was_conversation_ask,
            }),
            AttachEffect::UploadFile { chip_id, path } => out.push(MissionEffect::UploadFile {
                thread_id: thread_id.to_owned(),
                chip_id,
                path,
            }),
            AttachEffect::FocusSubagentStream(subagent_id) => {
                out.push(MissionEffect::FocusSubagentStream {
                    thread_id: thread_id.to_owned(),
                    subagent_id,
                });
            }
            AttachEffect::RefreshThread => {
                out.push(MissionEffect::RefreshThread(thread_id.to_owned()));
            }
            AttachEffect::RefreshAll => {
                out.push(MissionEffect::RefreshActiveAll(thread_id.to_owned()));
            }
            AttachEffect::InterruptThread => {
                out.push(MissionEffect::InterruptThread(thread_id.to_owned()));
            }
            AttachEffect::SetMouseCapture(enabled) => {
                out.push(MissionEffect::SetMouseCapture(enabled));
            }
            AttachEffect::OpenUrl(url) => out.push(MissionEffect::OpenUrl(url)),
            AttachEffect::CopyToClipboard(text) => out.push(MissionEffect::CopyToClipboard(text)),
            AttachEffect::LoadOlderMessages { thread_id, before } => {
                out.push(MissionEffect::LoadOlderMessages { thread_id, before });
            }
            AttachEffect::MissionSlash { .. } => {}
            AttachEffect::TriggerModalMotion => out.push(MissionEffect::TriggerModalMotion),
            AttachEffect::TriggerDrawerMotion => out.push(MissionEffect::TriggerDrawerMotion),
            AttachEffect::ClearModalMotion => out.push(MissionEffect::ClearModalMotion),
            AttachEffect::SyncOsc7501 => out.push(MissionEffect::SyncOsc7501),
        }
    }
}

fn blocked_kind_for_thread(thread: &Thread) -> BlockedKind {
    match thread.ask.as_ref().map(|a| &a.kind) {
        Some(ThreadAskKind::Environment | ThreadAskKind::Mcp | ThreadAskKind::Credits) => {
            BlockedKind::Auth
        }
        Some(ThreadAskKind::Desktop | ThreadAskKind::Terminal) => BlockedKind::Permission,
        _ => BlockedKind::Question,
    }
}

/// Synchronizes the embedded `AttachState.focus` for widgets inspecting focus directly.
pub(crate) fn sync_chat_focus(state: &mut MissionState) {
    let Some(chat) = &mut state.chat else {
        return;
    };
    chat.focus = match state.focus {
        MissionFocus::Composer => Focus::Composer,
        MissionFocus::Subagents => Focus::Subagents,
        MissionFocus::Modal => Focus::Modal,
        MissionFocus::Transcript | MissionFocus::Sidebar | MissionFocus::Digest => {
            Focus::Transcript
        }
    };
}
