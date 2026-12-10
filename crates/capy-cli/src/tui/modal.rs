//! Modal state machine: Command Palette, Model Picker, and Help overlay.

use crossterm::event::{KeyCode, KeyEvent};

use crate::tui::keymap::{Focus, KeyAction};
use crate::tui::state::{AttachEffect, AttachState};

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
            Self::ToggleDensity | Self::InterruptRun => "",
            Self::ShowHelp => "?",
            Self::Quit => "q",
        }
    }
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

/// Returns filtered model choices, appending `query` as a custom model entry when needed.
pub fn filtered_models(known_models: &[String], query: &str) -> Vec<String> {
    let trimmed = query.trim();
    let needle = trimmed.to_ascii_lowercase();
    let mut items: Vec<String> = known_models
        .iter()
        .filter(|m| needle.is_empty() || m.to_ascii_lowercase().contains(&needle))
        .cloned()
        .collect();
    if !trimmed.is_empty() && !items.iter().any(|m| m == trimmed) {
        items.push(trimmed.to_owned());
    }
    items
}

pub(crate) fn move_modal_selection(state: &mut AttachState, delta: isize) {
    let count = match &state.modal {
        Some(ModalKind::CommandPalette { query, .. }) => filtered_palette_commands(query).len(),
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
