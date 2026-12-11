//! Centered modal state machine for `capy tui`: Command Palette, Model Picker, and Help.

use crossterm::event::{KeyCode, KeyEvent};

use crate::tui::keymap::KeyAction;
use crate::tui::mission::MissionView;
use crate::tui::mission::actions::{
    apply_key_action, dispatch_chat_key, focus_composer, open_selected_url, step_cursor,
    toggle_digest, toggle_subagents,
};
use crate::tui::mission::keymap::MissionKeyAction;
use crate::tui::mission::state::{MissionEffect, MissionState};
use crate::tui::modal::{LightboxItem, step_lightbox_index};

/// Active centered modal overlay in `capy tui`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MissionModal {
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

/// Commands exposed in the Mission Control Command Palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissionPaletteCommand {
    ViewCaptains,
    ViewInbox,
    ViewOverview,
    ViewMap,
    FocusComposer,
    ToggleDigest,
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
    RefreshSnapshot,
    InterruptRun,
    ShowHelp,
    Quit,
}

impl MissionPaletteCommand {
    pub const ALL: &'static [Self] = &[
        Self::ViewCaptains,
        Self::ViewInbox,
        Self::ViewOverview,
        Self::ViewMap,
        Self::FocusComposer,
        Self::ToggleDigest,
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
        Self::RefreshSnapshot,
        Self::InterruptRun,
        Self::ShowHelp,
        Self::Quit,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::ViewCaptains => "Switch to Captains & Chat view",
            Self::ViewInbox => "Switch to Needs-You Inbox",
            Self::ViewOverview => "Switch to Project Overview",
            Self::ViewMap => "Switch to Topology Map view",
            Self::FocusComposer => "Focus composer",
            Self::ToggleDigest => "Toggle Captain digest inspector",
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
            Self::RefreshSnapshot => "Refresh captains, threads & active chat",
            Self::InterruptRun => "Interrupt active run",
            Self::ShowHelp => "Show keyboard shortcuts",
            Self::Quit => "Quit capy tui",
        }
    }

    pub const fn shortcut(self) -> &'static str {
        match self {
            Self::ViewCaptains => "1",
            Self::ViewInbox => "2",
            Self::ViewOverview => "3",
            Self::ViewMap => "4",
            Self::FocusComposer => "i",
            Self::ToggleDigest => "d",
            Self::ToggleSubagents => "s",
            Self::CycleDelivery => "Alt+D / F2",
            Self::OpenModelPicker => "Alt+M / F3",
            Self::ToggleToolCalls => "t",
            Self::CycleImageMode => "g",
            Self::ToggleMouseCapture => "Alt+X",
            Self::OpenExternalUrl => "o",
            Self::RefreshSnapshot => "r",
            Self::CycleTheme | Self::ShowSplash | Self::ToggleDensity | Self::InterruptRun => "",
            Self::ShowHelp => "?",
            Self::Quit => "q",
        }
    }
}

/// Filters Mission Command Palette entries by substring match.
pub fn filtered_mission_commands(query: &str) -> Vec<MissionPaletteCommand> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return MissionPaletteCommand::ALL.to_vec();
    }
    MissionPaletteCommand::ALL
        .iter()
        .copied()
        .filter(|cmd| cmd.label().to_ascii_lowercase().contains(&needle))
        .collect()
}

pub(crate) fn move_modal_selection(state: &mut MissionState, delta: isize) {
    if let Some(MissionModal::ImageLightbox { attachments, index }) = &mut state.modal {
        step_lightbox_index(index, attachments.len(), delta);
        return;
    }
    let count = match &state.modal {
        Some(MissionModal::CommandPalette { query, .. }) => filtered_mission_commands(query).len(),
        Some(MissionModal::ModelPicker { query, .. }) => state.filtered_model_items(query).len(),
        Some(MissionModal::Help | MissionModal::ImageLightbox { .. }) | None => return,
    };
    if count == 0 {
        return;
    }
    if let Some(
        MissionModal::CommandPalette { selected, .. } | MissionModal::ModelPicker { selected, .. },
    ) = &mut state.modal
    {
        *selected = step_cursor(*selected, delta, count);
    }
}

pub(crate) fn confirm_modal(state: &mut MissionState, effects: &mut Vec<MissionEffect>) {
    match state.modal.clone() {
        Some(MissionModal::CommandPalette { query, selected }) => {
            let items = filtered_mission_commands(&query);
            state.close_modal(effects);
            if let Some(&cmd) = items.get(selected) {
                execute_palette_command(state, cmd, effects);
            }
        }
        Some(MissionModal::ModelPicker { query, selected }) => {
            let items = state.filtered_model_items(&query);
            state.close_modal(effects);
            if let Some(chosen) = items.get(selected)
                && let Some(chat) = &mut state.chat
            {
                chat.record_known_model(Some(&chosen.id));
                chat.selected_model = Some(chosen.id.clone());
                let label = if chosen.name.is_empty() || chosen.is_custom {
                    chosen.id.clone()
                } else {
                    format!("{} ({})", chosen.name, chosen.id)
                };
                state.status_toast = Some(format!("Model: {label}"));
            }
        }
        Some(MissionModal::Help) => state.close_modal(effects),
        Some(MissionModal::ImageLightbox { .. }) | None => {}
    }
}

pub(crate) fn handle_modal_input(
    state: &mut MissionState,
    key: KeyEvent,
    effects: &mut Vec<MissionEffect>,
) {
    match &mut state.modal {
        Some(MissionModal::Help) => {
            if matches!(key.code, KeyCode::Char('?' | 'q')) {
                state.close_modal(effects);
            }
        }
        Some(MissionModal::ImageLightbox { attachments, index }) => match key.code {
            KeyCode::Left | KeyCode::Char('h' | 'H') => {
                step_lightbox_index(index, attachments.len(), -1);
            }
            KeyCode::Right | KeyCode::Char('l' | 'L') => {
                step_lightbox_index(index, attachments.len(), 1);
            }
            KeyCode::Char('q' | 'Q') => state.close_modal(effects),
            KeyCode::Char('o' | 'O') => open_selected_url(state, effects),
            _ => {}
        },
        Some(
            MissionModal::CommandPalette { query, selected }
            | MissionModal::ModelPicker { query, selected },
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
    state: &mut MissionState,
    cmd: MissionPaletteCommand,
    effects: &mut Vec<MissionEffect>,
) {
    match cmd {
        MissionPaletteCommand::ViewCaptains => {
            apply_key_action(
                state,
                MissionKeyAction::SwitchView(MissionView::Captains),
                effects,
            );
        }
        MissionPaletteCommand::ViewInbox => {
            apply_key_action(
                state,
                MissionKeyAction::SwitchView(MissionView::Inbox),
                effects,
            );
        }
        MissionPaletteCommand::ViewOverview => {
            apply_key_action(
                state,
                MissionKeyAction::SwitchView(MissionView::Overview),
                effects,
            );
        }
        MissionPaletteCommand::ViewMap => {
            apply_key_action(
                state,
                MissionKeyAction::SwitchView(MissionView::Map),
                effects,
            );
        }
        MissionPaletteCommand::FocusComposer => focus_composer(state),
        MissionPaletteCommand::ToggleDigest => toggle_digest(state, effects),
        MissionPaletteCommand::ToggleSubagents => toggle_subagents(state, effects),
        MissionPaletteCommand::CycleDelivery => state.cycle_delivery(),
        MissionPaletteCommand::OpenModelPicker => {
            apply_key_action(state, MissionKeyAction::OpenModelPicker, effects);
        }
        MissionPaletteCommand::ToggleToolCalls => {
            dispatch_chat_key(state, KeyAction::ToggleToolCalls, effects);
        }
        MissionPaletteCommand::CycleTheme => state.cycle_theme(),
        MissionPaletteCommand::ShowSplash => state.trigger_splash(),
        MissionPaletteCommand::ToggleDensity => state.toggle_density(),
        MissionPaletteCommand::CycleImageMode => state.cycle_image_mode(),
        MissionPaletteCommand::ToggleMouseCapture => {
            apply_key_action(state, MissionKeyAction::ToggleMouseCapture, effects);
        }
        MissionPaletteCommand::OpenExternalUrl => open_selected_url(state, effects),
        MissionPaletteCommand::RefreshSnapshot => {
            apply_key_action(state, MissionKeyAction::Refresh, effects);
        }
        MissionPaletteCommand::InterruptRun => {
            if let Some(active_id) = state.active_thread_id.clone() {
                state.status_toast = Some("Requesting interrupt…".to_owned());
                effects.push(MissionEffect::InterruptThread(active_id));
            }
        }
        MissionPaletteCommand::ShowHelp => state.open_modal(MissionModal::Help, effects),
        MissionPaletteCommand::Quit => state.should_quit = true,
    }
}
