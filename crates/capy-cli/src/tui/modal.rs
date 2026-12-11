//! Modal state machine: Command Palette, Model Picker, Help overlay, and Image Lightbox.

use capy_api::models::{ModelEntry, ReasoningMode};
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;

use crate::tui::keymap::{Focus, KeyAction};
use crate::tui::state::{AttachEffect, AttachState, DEFAULT_MODELS};

/// Clickable image thumbnail card recorded during transcript rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageThumbnailHit {
    pub rect: Rect,
    pub file_id: String,
    pub filename: String,
    pub size_bytes: u64,
}

/// One image attachment displayed inside the centered Image Lightbox carousel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LightboxItem {
    pub file_id: String,
    pub filename: String,
    pub size_bytes: u64,
}

/// Active modal dialog overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModalKind {
    CommandPalette {
        query: String,
        selected: usize,
    },
    ModelPicker {
        query: String,
        selected: usize,
    },
    Help,
    ImageLightbox {
        attachments: Vec<LightboxItem>,
        index: usize,
    },
}

/// Steps the active lightbox index by `delta` with clean wrap-around across `len` items.
pub(crate) fn step_lightbox_index(index: &mut usize, len: usize, delta: isize) {
    if len <= 1 {
        *index = 0;
        return;
    }
    let cur = *index % len;
    *index = if delta < 0 {
        let step = delta.unsigned_abs() % len;
        (cur + len - step) % len
    } else {
        let step = delta.unsigned_abs() % len;
        (cur + step) % len
    };
}

/// Rich model entry displayed in the scrollable Model Picker modal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelPickerItem {
    pub id: String,
    pub name: String,
    pub billing: String,
    pub reasoning_modes: Vec<ReasoningMode>,
    pub is_default: bool,
    pub is_custom: bool,
}

/// Commands executable from the Command Palette modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteCommand {
    FocusComposer,
    ToggleSubagents,
    CycleDelivery,
    OpenModelPicker,
    CycleTheme,
    ShowSplash,
    ToggleToolCalls,
    ToggleDensity,
    CycleImageMode,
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
        Self::CycleTheme,
        Self::ShowSplash,
        Self::ToggleToolCalls,
        Self::ToggleDensity,
        Self::CycleImageMode,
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
            Self::CycleTheme => "Cycle color theme preset",
            Self::ShowSplash => "Bring up Capy splash",
            Self::ToggleToolCalls => "Toggle expanded tool-call details",
            Self::ToggleDensity => "Toggle density (comfortable / compact)",
            Self::CycleImageMode => "Cycle inline image mode (auto / halfblocks / off)",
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
            Self::CycleImageMode => "g",
            Self::ToggleMouseCapture => "Alt+X",
            Self::OpenExternalUrl => "o",
            Self::RefreshAll => "r",
            Self::CycleTheme | Self::ShowSplash | Self::ToggleDensity | Self::InterruptRun => "",
            Self::ShowHelp => "?",
            Self::Quit => "q",
        }
    }
}

/// Case-insensitive fuzzy scorer prioritizing exact, prefix, word-boundary, and tight matches.
pub(crate) fn fuzzy_score(haystack: &str, needle: &str) -> Option<i32> {
    let ndl = needle.trim().to_ascii_lowercase();
    if ndl.is_empty() {
        return Some(0);
    }
    let hay = haystack.to_ascii_lowercase();
    if hay == ndl {
        return Some(10_000);
    }
    if hay.starts_with(&ndl) {
        let len_pen = i32::try_from(hay.len()).unwrap_or(1_000);
        return Some(5_000 - len_pen);
    }
    if let Some(pos) = hay.find(&ndl) {
        let is_boundary = pos == 0
            || hay
                .as_bytes()
                .get(pos - 1)
                .is_some_and(|b| matches!(b, b'/' | b'-' | b'_' | b' ' | b'.'));
        let pos_i32 = i32::try_from(pos).unwrap_or(500);
        return Some(if is_boundary {
            3_000 - pos_i32
        } else {
            1_500 - pos_i32
        });
    }

    // Ordered subsequence fuzzy match.
    let hay_chars: Vec<char> = hay.chars().collect();
    let mut hi = 0usize;
    let mut score = 500i32;
    let mut prev_match: Option<usize> = None;

    for nc in ndl.chars() {
        let mut found = None;
        while hi < hay_chars.len() {
            if hay_chars[hi] == nc {
                found = Some(hi);
                hi += 1;
                break;
            }
            hi += 1;
        }
        let pos = found?;
        if let Some(prev) = prev_match {
            if pos == prev + 1 {
                score += 20;
            } else {
                let gap = i32::try_from(pos - prev - 1).unwrap_or(100);
                score -= gap.saturating_mul(2);
            }
        }
        let is_boundary =
            pos == 0 || matches!(hay_chars.get(pos - 1), Some('/' | '-' | '_' | ' ' | '.'));
        if is_boundary {
            score += 15;
        }
        prev_match = Some(pos);
    }

    let len_pen = i32::try_from(hay_chars.len()).unwrap_or(500);
    Some((score - len_pen).max(1))
}

/// Returns filtered Command Palette items matching `query`.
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

/// Returns filtered model IDs, appending `query` as a custom entry when needed.
pub fn filtered_models(known_models: &[String], query: &str) -> Vec<String> {
    filtered_model_items(&[], known_models, None, query)
        .into_iter()
        .map(|item| item.id)
        .collect()
}

/// Builds and fuzzy-filters rich `ModelPickerItem`s across both `id` and `name`.
///
/// Uses the live `GET /models` catalog when loaded, falling back gracefully to
/// `known_models` (which includes `DEFAULT_MODELS` and any thread-recorded models).
pub fn filtered_model_items(
    catalog: &[ModelEntry],
    known_models: &[String],
    default_model_id: Option<&str>,
    query: &str,
) -> Vec<ModelPickerItem> {
    let mut base: Vec<ModelPickerItem> = if catalog.is_empty() {
        known_models
            .iter()
            .map(|id| ModelPickerItem {
                id: id.clone(),
                name: String::new(),
                billing: String::new(),
                reasoning_modes: Vec::new(),
                is_default: default_model_id == Some(id.as_str()),
                is_custom: false,
            })
            .collect()
    } else {
        let mut list: Vec<ModelPickerItem> = catalog
            .iter()
            .map(|entry| ModelPickerItem {
                id: entry.id.clone(),
                name: entry.name.clone(),
                billing: entry.billing.clone(),
                reasoning_modes: entry.reasoning_modes.clone(),
                is_default: default_model_id == Some(entry.id.as_str()),
                is_custom: false,
            })
            .collect();
        // Preserve any thread-observed models not present in the catalog.
        for id in known_models {
            if !DEFAULT_MODELS.contains(&id.as_str()) && !list.iter().any(|item| item.id == *id) {
                list.push(ModelPickerItem {
                    id: id.clone(),
                    name: String::new(),
                    billing: String::new(),
                    reasoning_modes: Vec::new(),
                    is_default: default_model_id == Some(id.as_str()),
                    is_custom: false,
                });
            }
        }
        list
    };

    let trimmed = query.trim();
    if !trimmed.is_empty() {
        let mut scored: Vec<(i32, usize, ModelPickerItem)> = base
            .into_iter()
            .enumerate()
            .filter_map(|(idx, item)| {
                let id_score = fuzzy_score(&item.id, trimmed);
                let name_score = (!item.name.is_empty())
                    .then(|| fuzzy_score(&item.name, trimmed))
                    .flatten();
                let best = match (id_score, name_score) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (Some(a), None) | (None, Some(a)) => Some(a),
                    (None, None) => None,
                };
                best.map(|s| (s, idx, item))
            })
            .collect();

        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        base = scored.into_iter().map(|(_, _, item)| item).collect();

        if !base.iter().any(|m| m.id == trimmed) {
            base.push(ModelPickerItem {
                id: trimmed.to_owned(),
                name: "Custom model ID".to_owned(),
                billing: String::new(),
                reasoning_modes: Vec::new(),
                is_default: false,
                is_custom: true,
            });
        }
    }

    base
}

pub(crate) fn move_modal_selection(state: &mut AttachState, delta: isize) {
    if let Some(ModalKind::ImageLightbox { attachments, index }) = &mut state.modal {
        step_lightbox_index(index, attachments.len(), delta);
        return;
    }
    let count = match &state.modal {
        Some(ModalKind::CommandPalette { query, .. }) => filtered_palette_commands(query).len(),
        Some(ModalKind::ModelPicker { query, .. }) => state.filtered_model_items(query).len(),
        Some(ModalKind::Help | ModalKind::ImageLightbox { .. }) | None => return,
    };
    if count == 0 {
        return;
    }
    if let Some(
        ModalKind::CommandPalette { selected, .. } | ModalKind::ModelPicker { selected, .. },
    ) = &mut state.modal
    {
        *selected = if delta < 0 {
            selected.saturating_sub(delta.unsigned_abs())
        } else {
            selected.saturating_add(delta.unsigned_abs()).min(count - 1)
        };
    }
}

pub(crate) fn confirm_modal(state: &mut AttachState, effects: &mut Vec<AttachEffect>) {
    match state.modal.clone() {
        Some(ModalKind::CommandPalette { query, selected }) => {
            let items = filtered_palette_commands(&query);
            state.close_modal(effects);
            if let Some(&cmd) = items.get(selected) {
                execute_palette_command(state, cmd, effects);
            }
        }
        Some(ModalKind::ModelPicker { query, selected }) => {
            let items = state.filtered_model_items(&query);
            state.close_modal(effects);
            if let Some(chosen) = items.get(selected) {
                state.record_known_model(Some(&chosen.id));
                state.selected_model = Some(chosen.id.clone());
                let label = if chosen.name.is_empty() || chosen.is_custom {
                    chosen.id.clone()
                } else {
                    format!("{} ({})", chosen.name, chosen.id)
                };
                state.status_toast = Some(format!("Model: {label}"));
            }
        }
        Some(ModalKind::Help) => state.close_modal(effects),
        Some(ModalKind::ImageLightbox { .. }) | None => {}
    }
}

pub(crate) fn handle_modal_input(
    state: &mut AttachState,
    key: KeyEvent,
    effects: &mut Vec<AttachEffect>,
) {
    match &mut state.modal {
        Some(ModalKind::Help) => {
            if matches!(key.code, KeyCode::Char('?' | 'q')) {
                state.close_modal(effects);
            }
        }
        Some(ModalKind::ImageLightbox { attachments, index }) => match key.code {
            KeyCode::Left | KeyCode::Char('h' | 'H') => {
                step_lightbox_index(index, attachments.len(), -1);
            }
            KeyCode::Right | KeyCode::Char('l' | 'L') => {
                step_lightbox_index(index, attachments.len(), 1);
            }
            KeyCode::Char('q' | 'Q') => state.close_modal(effects),
            KeyCode::Char('o' | 'O') => {
                state.apply_key_action(KeyAction::OpenExternalUrl, effects);
            }
            _ => {}
        },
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

fn execute_palette_command(
    state: &mut AttachState,
    cmd: PaletteCommand,
    effects: &mut Vec<AttachEffect>,
) {
    match cmd {
        PaletteCommand::FocusComposer => state.focus = Focus::Composer,
        PaletteCommand::ToggleSubagents => {
            state.apply_key_action(KeyAction::ToggleSubagents, effects);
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
            state.apply_key_action(KeyAction::ToggleToolCalls, effects);
        }
        PaletteCommand::CycleTheme => state.cycle_theme(),
        PaletteCommand::ShowSplash => state.trigger_splash(),
        PaletteCommand::ToggleDensity => state.toggle_density(),
        PaletteCommand::CycleImageMode => {
            state.apply_key_action(KeyAction::CycleImageMode, effects);
        }
        PaletteCommand::ToggleMouseCapture => {
            state.apply_key_action(KeyAction::ToggleMouseCapture, effects);
        }
        PaletteCommand::OpenExternalUrl => {
            state.apply_key_action(KeyAction::OpenExternalUrl, effects);
        }
        PaletteCommand::RefreshAll => {
            state.apply_key_action(KeyAction::Refresh, effects);
        }
        PaletteCommand::InterruptRun => {
            state.status_toast = Some("Requesting interrupt…".to_owned());
            effects.push(AttachEffect::InterruptThread);
        }
        PaletteCommand::ShowHelp => state.open_modal(ModalKind::Help, effects),
        PaletteCommand::Quit => state.should_quit = true,
    }
}
