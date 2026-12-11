//! Synchronous key, paste, and mouse action handlers for `capy tui` Mission Control.

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::style::Style;
use ratatui_textarea::TextArea;

use crate::term::sanitize::{sanitize_single_line, validate_http_url};
use crate::tui::keymap::KeyAction;
use crate::tui::mission::MissionView;
use crate::tui::mission::digest::DigestLoadStatus;
use crate::tui::mission::inbox::InboxItem;
use crate::tui::mission::keymap::{MissionFocus, MissionKeyAction};
use crate::tui::mission::map::{MapColumn, MapNodeKind};
use crate::tui::mission::modal::{
    MissionModal, confirm_modal, handle_modal_input, move_modal_selection,
};
use crate::tui::mission::state::{
    MissionEffect, MissionState, NarrowPane, forward_attach, map_attach_effects, sync_chat_focus,
};
use crate::tui::mission::tree::TreeRow;
use crate::tui::modal::step_lightbox_index;
use crate::tui::slash::SlashCommand;
use crate::tui::state::{
    AttachAction, AttachEffect, AttachState, apply_delivery_arg, apply_density_arg,
    apply_images_arg, apply_splash_arg, apply_theme_arg, rect_contains, reset_composer,
    select_subagent_row, try_backslash_newline,
};

pub(crate) fn apply_paste(state: &mut MissionState, raw: String) {
    if raw.is_empty() {
        return;
    }
    match &mut state.modal {
        Some(
            MissionModal::CommandPalette { query, selected }
            | MissionModal::ModelPicker { query, selected },
        ) => {
            let clean = sanitize_single_line(&raw);
            if !clean.is_empty() {
                query.push_str(&clean);
                *selected = 0;
                state.dirty = true;
            }
            return;
        }
        Some(MissionModal::Help | MissionModal::ImageLightbox { .. }) => return,
        None => {}
    }

    if state.view == MissionView::Inbox && state.focus == MissionFocus::Composer {
        state.inbox_composer.insert_str(&raw);
        state.dirty = true;
        return;
    }

    if state.view == MissionView::Captains
        && let Some(active_id) = state.active_thread_id.clone()
    {
        state.focus = MissionFocus::Composer;
        state.narrow_pane = NarrowPane::Chat;
        let mut ignored = Vec::new();
        forward_attach(state, &active_id, AttachAction::Paste(raw), &mut ignored);
    }
}

#[allow(clippy::too_many_lines)]
pub(crate) fn apply_mouse(
    state: &mut MissionState,
    mouse: MouseEvent,
    effects: &mut Vec<MissionEffect>,
) {
    let col = mouse.column;
    let row = mouse.row;

    match mouse.kind {
        MouseEventKind::Down(MouseButton::Left) => {
            if state.modal.is_some() {
                if let Some(MissionModal::ImageLightbox { attachments, index }) = &mut state.modal {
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
                        MissionModal::CommandPalette { selected, .. }
                        | MissionModal::ModelPicker { selected, .. },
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

            if rect_contains(state.layout.tab_captains, col, row) {
                apply_key_action(
                    state,
                    MissionKeyAction::SwitchView(MissionView::Captains),
                    effects,
                );
                return;
            }
            if rect_contains(state.layout.tab_inbox, col, row) {
                apply_key_action(
                    state,
                    MissionKeyAction::SwitchView(MissionView::Inbox),
                    effects,
                );
                return;
            }
            if rect_contains(state.layout.tab_overview, col, row) {
                apply_key_action(
                    state,
                    MissionKeyAction::SwitchView(MissionView::Overview),
                    effects,
                );
                return;
            }
            if rect_contains(state.layout.tab_map, col, row) {
                apply_key_action(
                    state,
                    MissionKeyAction::SwitchView(MissionView::Map),
                    effects,
                );
                return;
            }

            match state.view {
                MissionView::Captains => {
                    if state.has_slash_popup_open()
                        && let Some(chat) = &mut state.chat
                    {
                        if let Some(&(_, match_idx)) = chat
                            .layout
                            .slash_rows
                            .iter()
                            .find(|(r, _)| rect_contains(*r, col, row))
                        {
                            let matches = chat.slash_matches();
                            if let Some(&cmd) = matches.get(match_idx) {
                                reset_composer(&mut chat.composer);
                                chat.slash_dismissed = false;
                                chat.slash_selected = 0;
                                execute_slash_command(state, cmd, None, effects);
                            }
                            return;
                        }
                        if rect_contains(chat.layout.slash_popup_area, col, row) {
                            return;
                        }
                    }

                    if let Some(hit) = state
                        .layout
                        .tree_rows
                        .iter()
                        .find(|h| rect_contains(h.rect, col, row))
                        .copied()
                    {
                        handle_tree_click(
                            state,
                            hit.row_idx,
                            rect_contains(hit.glyph_rect, col, row),
                            effects,
                        );
                        return;
                    }

                    if let Some((_, url)) = state
                        .layout
                        .links
                        .iter()
                        .find(|(r, _)| rect_contains(*r, col, row))
                        .cloned()
                    {
                        if let Ok(valid) = validate_http_url(&url) {
                            effects.push(MissionEffect::OpenUrl(valid.to_owned()));
                            state.status_toast = Some(format!("Opening {valid}"));
                            state.dirty = true;
                        }
                        return;
                    }

                    if state.digest.open && rect_contains(state.layout.digest_area, col, row) {
                        state.focus = MissionFocus::Digest;
                        state.dirty = true;
                        return;
                    }

                    if let Some(chat) = &mut state.chat {
                        let thread_id = chat.thread_id.clone();
                        if chat.subagents_open
                            && let Some(&(_, sub_idx)) = chat
                                .layout
                                .subagent_rows
                                .iter()
                                .find(|(r, _)| rect_contains(*r, col, row))
                        {
                            chat.subagent_cursor = sub_idx;
                            let mut attach_effects = Vec::new();
                            select_subagent_row(chat, &mut attach_effects);
                            map_attach_effects(&thread_id, attach_effects, effects);
                            state.focus = MissionFocus::Transcript;
                            state.narrow_pane = NarrowPane::Chat;
                            state.dirty = true;
                            return;
                        }
                        if chat.subagents_open
                            && rect_contains(chat.layout.subagents_area, col, row)
                        {
                            state.focus = MissionFocus::Subagents;
                            state.narrow_pane = NarrowPane::Chat;
                            state.dirty = true;
                            return;
                        }
                        if rect_contains(chat.layout.composer_area, col, row) {
                            chat.selection = None;
                            state.focus = MissionFocus::Composer;
                            state.narrow_pane = NarrowPane::Chat;
                            state.dirty = true;
                            return;
                        }
                        if rect_contains(chat.layout.transcript_area, col, row) {
                            if let Some((attachments, index)) = chat.hit_image_thumbnail(col, row) {
                                chat.selection = None;
                                state.open_modal(
                                    MissionModal::ImageLightbox { attachments, index },
                                    effects,
                                );
                                state.dirty = true;
                                return;
                            }
                            let mut attach_effects = Vec::new();
                            if chat.handle_transcript_mouse(mouse, &mut attach_effects) {
                                if let Some(toast) = chat.status_toast.take() {
                                    state.status_toast = Some(toast);
                                }
                                map_attach_effects(&thread_id, attach_effects, effects);
                            }
                            state.focus = MissionFocus::Transcript;
                            state.narrow_pane = NarrowPane::Chat;
                            state.dirty = true;
                        }
                    }
                }
                MissionView::Inbox => {
                    if let Some(&(_, item_idx)) = state
                        .layout
                        .inbox_rows
                        .iter()
                        .find(|(r, _)| rect_contains(*r, col, row))
                    {
                        state.inbox_cursor = item_idx;
                        state.focus = MissionFocus::Sidebar;
                        state.dirty = true;
                        return;
                    }
                    if rect_contains(state.layout.inbox_composer_area, col, row) {
                        focus_composer(state);
                        state.dirty = true;
                        return;
                    }
                    if rect_contains(state.layout.inbox_detail_area, col, row) {
                        state.focus = MissionFocus::Transcript;
                        state.dirty = true;
                    }
                }
                MissionView::Overview => {
                    if rect_contains(state.layout.overview_area, col, row) {
                        state.focus = MissionFocus::Sidebar;
                        state.dirty = true;
                    }
                }
                MissionView::Map => {
                    if state.digest.open && rect_contains(state.layout.digest_area, col, row) {
                        state.focus = MissionFocus::Digest;
                        state.dirty = true;
                        return;
                    }
                    if let Some(hit) = state
                        .layout
                        .map_nodes
                        .iter()
                        .find(|n| rect_contains(n.rect, col, row))
                        .cloned()
                    {
                        handle_map_node_click(state, hit.kind, effects);
                        return;
                    }
                    if rect_contains(state.layout.map_area, col, row) {
                        state.focus = MissionFocus::Sidebar;
                        state.dirty = true;
                    }
                }
            }
        }
        MouseEventKind::Drag(MouseButton::Left) | MouseEventKind::Up(MouseButton::Left) => {
            if state.modal.is_none()
                && state.view == MissionView::Captains
                && let Some(chat) = &mut state.chat
            {
                let thread_id = chat.thread_id.clone();
                let mut attach_effects = Vec::new();
                if chat.handle_transcript_mouse(mouse, &mut attach_effects) {
                    if let Some(toast) = chat.status_toast.take() {
                        state.status_toast = Some(toast);
                    }
                    if chat.dirty {
                        state.dirty = true;
                        chat.dirty = false;
                    }
                    map_attach_effects(&thread_id, attach_effects, effects);
                }
            }
        }
        MouseEventKind::ScrollUp => apply_mouse_scroll_at(state, col, row, true, 3, effects),
        MouseEventKind::ScrollDown => apply_mouse_scroll_at(state, col, row, false, 3, effects),
        _ => {}
    }
}

fn handle_tree_click(
    state: &mut MissionState,
    row_idx: usize,
    glyph_clicked: bool,
    effects: &mut Vec<MissionEffect>,
) {
    let was_selected = state.tree.cursor == row_idx;
    let rows = state.tree.rows();
    let Some(row) = rows.get(row_idx).cloned() else {
        return;
    };
    state.tree.cursor = row_idx;

    match row {
        TreeRow::Captain {
            captain_id,
            expanded,
            ..
        } => {
            state.activate_thread(&captain_id, effects);
            if glyph_clicked || was_selected {
                if expanded {
                    state.tree.collapse_captain(&captain_id);
                } else if state.tree.expand_captain(&captain_id) {
                    effects.push(MissionEffect::LoadCaptainCrew(captain_id));
                }
                state.focus = MissionFocus::Sidebar;
                state.narrow_pane = NarrowPane::List;
            } else {
                state.focus = MissionFocus::Transcript;
                state.narrow_pane = NarrowPane::Chat;
            }
        }
        TreeRow::CrewThread { thread_id, .. } | TreeRow::StandaloneThread { thread_id, .. } => {
            state.activate_thread(&thread_id, effects);
            state.focus = MissionFocus::Transcript;
            state.narrow_pane = NarrowPane::Chat;
        }
        TreeRow::StandaloneHeader { expanded, .. } => {
            state.tree.standalone_expanded = !expanded;
            state.tree.clamp_cursor();
            state.focus = MissionFocus::Sidebar;
        }
        TreeRow::CrewPlaceholder { .. } => {
            state.focus = MissionFocus::Sidebar;
        }
    }
    state.dirty = true;
}

fn apply_mouse_scroll_at(
    state: &mut MissionState,
    col: u16,
    row: u16,
    up: bool,
    lines: u16,
    effects: &mut Vec<MissionEffect>,
) {
    if state.modal.is_some() {
        if rect_contains(state.layout.modal_area, col, row) {
            move_modal_selection(state, if up { -1 } else { 1 });
            state.dirty = true;
        }
        return;
    }

    match state.view {
        MissionView::Captains => {
            if let Some(chat) = &mut state.chat
                && chat.is_slash_popup_open()
                && rect_contains(chat.layout.slash_popup_area, col, row)
            {
                let count = chat.slash_matches().len();
                if up {
                    chat.slash_selected = chat.slash_selected.saturating_sub(1);
                } else if count > 0 {
                    chat.slash_selected = (chat.slash_selected + 1).min(count - 1);
                }
                state.dirty = true;
                return;
            }

            if state.digest.open && rect_contains(state.layout.digest_area, col, row) {
                if up {
                    state.digest.scroll_up(lines);
                } else {
                    state.digest.scroll_down(lines);
                }
                state.dirty = true;
                return;
            }

            if rect_contains(state.layout.sidebar_area, col, row) {
                let count = state.tree.rows().len();
                if count > 0 {
                    state.tree.cursor =
                        step_cursor(state.tree.cursor, if up { -1 } else { 1 }, count);
                    state.dirty = true;
                }
                return;
            }

            if let Some(chat) = &mut state.chat
                && chat.subagents_open
                && rect_contains(chat.layout.subagents_area, col, row)
            {
                if up {
                    chat.subagent_cursor = chat.subagent_cursor.saturating_sub(1);
                } else if chat.subagent_cursor < chat.subagents.len() {
                    chat.subagent_cursor += 1;
                }
                state.dirty = true;
                return;
            }

            if let Some(active_id) = state.active_thread_id.clone() {
                let act = if up {
                    AttachAction::MouseScrollUp(lines)
                } else {
                    AttachAction::MouseScrollDown(lines)
                };
                forward_attach(state, &active_id, act, effects);
            }
        }
        MissionView::Inbox => {
            if rect_contains(state.layout.inbox_list_area, col, row) {
                let count = state.inbox_items().len();
                if count > 0 {
                    state.inbox_cursor =
                        step_cursor(state.inbox_cursor, if up { -1 } else { 1 }, count);
                    state.dirty = true;
                }
            }
        }
        MissionView::Overview => {
            if up {
                state.overview.scroll_up(lines);
            } else {
                state.overview.scroll_down(lines);
            }
            state.dirty = true;
        }
        MissionView::Map => scroll_map_at(state, col, row, up, lines, effects),
    }
}

fn scroll_map_at(
    state: &mut MissionState,
    col: u16,
    row: u16,
    up: bool,
    lines: u16,
    effects: &mut Vec<MissionEffect>,
) {
    if state.digest.open && rect_contains(state.layout.digest_area, col, row) {
        if up {
            state.digest.scroll_up(lines);
        } else {
            state.digest.scroll_down(lines);
        }
        state.dirty = true;
        return;
    }
    let target_col = if rect_contains(state.layout.map_col_rects[0], col, row) {
        MapColumn::Projects
    } else if rect_contains(state.layout.map_col_rects[1], col, row) {
        MapColumn::Captains
    } else if rect_contains(state.layout.map_col_rects[2], col, row) {
        MapColumn::Crew
    } else {
        state.map.focused_col
    };
    let topo = state.map_topology();
    state
        .map
        .step_column(target_col, if up { -1 } else { 1 }, &topo);
    state.sync_map_and_lazy_load(effects);
    state.dirty = true;
}

pub(crate) fn apply_mouse_scroll(
    state: &mut MissionState,
    up: bool,
    lines: u16,
    effects: &mut Vec<MissionEffect>,
) {
    if state.focus == MissionFocus::Modal {
        return;
    }
    if state.focus == MissionFocus::Digest && state.digest.open {
        if up {
            state.digest.scroll_up(lines);
        } else {
            state.digest.scroll_down(lines);
        }
        state.dirty = true;
        return;
    }
    if state.view == MissionView::Overview {
        if up {
            state.overview.scroll_up(lines);
        } else {
            state.overview.scroll_down(lines);
        }
        state.dirty = true;
        return;
    }
    if state.view == MissionView::Map {
        let topo = state.map_topology();
        state
            .map
            .step_column(state.map.focused_col, if up { -1 } else { 1 }, &topo);
        state.sync_map_and_lazy_load(effects);
        state.dirty = true;
        return;
    }
    if state.view == MissionView::Captains
        && let Some(active_id) = state.active_thread_id.clone()
    {
        let act = if up {
            AttachAction::MouseScrollUp(lines)
        } else {
            AttachAction::MouseScrollDown(lines)
        };
        forward_attach(state, &active_id, act, effects);
    }
}

#[allow(clippy::too_many_lines)]
pub(crate) fn apply_key_action(
    state: &mut MissionState,
    action: MissionKeyAction,
    effects: &mut Vec<MissionEffect>,
) {
    if action == MissionKeyAction::Noop {
        return;
    }

    match action {
        MissionKeyAction::Noop => return,
        MissionKeyAction::Quit => state.should_quit = true,
        MissionKeyAction::ToggleMouseCapture => {
            state.mouse_captured = !state.mouse_captured;
            if let Some(chat) = &mut state.chat {
                chat.mouse_captured = state.mouse_captured;
            }
            state.status_toast = Some(if state.mouse_captured {
                "Mouse capture enabled".to_owned()
            } else {
                "Mouse released — drag to copy text (Alt+X to restore)".to_owned()
            });
            effects.push(MissionEffect::SetMouseCapture(state.mouse_captured));
        }
        MissionKeyAction::CycleDelivery => state.cycle_delivery(),
        MissionKeyAction::OpenModelPicker => {
            if state.chat.is_some() {
                state.open_modal(
                    MissionModal::ModelPicker {
                        query: String::new(),
                        selected: 0,
                    },
                    effects,
                );
            } else {
                state.status_toast = Some("Select a thread first to pick a model".to_owned());
            }
        }
        MissionKeyAction::OpenCommandPalette => {
            state.open_modal(
                MissionModal::CommandPalette {
                    query: String::new(),
                    selected: 0,
                },
                effects,
            );
        }
        MissionKeyAction::ToggleHelp => {
            if matches!(state.modal, Some(MissionModal::Help)) {
                state.close_modal(effects);
            } else {
                state.open_modal(MissionModal::Help, effects);
            }
        }
        MissionKeyAction::Refresh => {
            state.refreshing_snapshot = true;
            state.status_toast = Some("Refreshing snapshot…".to_owned());
            effects.push(MissionEffect::RefreshSnapshot);
            if let Some(active_id) = state.active_thread_id.clone() {
                effects.push(MissionEffect::RefreshActiveAll(active_id));
            }
            if state.digest.open
                && let Some(cap_id) = state.digest.captain_id.clone()
            {
                state
                    .digest
                    .cache
                    .insert(cap_id.clone(), DigestLoadStatus::Loading);
                effects.push(MissionEffect::LoadCaptainDigest(cap_id));
            }
            if matches!(state.view, MissionView::Overview | MissionView::Map) {
                state.overview.mark_loading();
                effects.push(MissionEffect::LoadOverview);
            }
            if state.view == MissionView::Map
                && let Some((cap_id, _)) = state.map_topology().selected_captain_target()
            {
                state.tree.crew_loading.insert(cap_id.clone());
                effects.push(MissionEffect::LoadCaptainCrew(cap_id));
            }
        }
        MissionKeyAction::SwitchView(view) => {
            if state.view != view {
                state.view = view;
                state.focus = MissionFocus::Sidebar;
                state.narrow_pane = NarrowPane::List;
                state.clamp_inbox_cursor();
                if matches!(view, MissionView::Overview | MissionView::Map)
                    && state.overview.should_lazy_load()
                {
                    state.overview.mark_loading();
                    effects.push(MissionEffect::LoadOverview);
                }
                if view == MissionView::Map {
                    state.sync_map_and_lazy_load(effects);
                }
            }
        }
        MissionKeyAction::ToggleDigest => toggle_digest(state, effects),
        MissionKeyAction::ToggleSubagents => toggle_subagents(state, effects),
        MissionKeyAction::ToggleToolCalls => {
            dispatch_chat_key(state, KeyAction::ToggleToolCalls, effects);
        }
        MissionKeyAction::CopySelection => {
            dispatch_chat_key(state, KeyAction::CopySelection, effects);
        }
        MissionKeyAction::CycleImageMode => state.cycle_image_mode(),
        MissionKeyAction::OpenExternalUrl => open_selected_url(state, effects),
        MissionKeyAction::FocusComposer => focus_composer(state),
        MissionKeyAction::FocusSidebar => {
            state.focus = MissionFocus::Sidebar;
            state.narrow_pane = NarrowPane::List;
        }
        MissionKeyAction::FocusChat => {
            if state.chat.is_some() {
                state.focus = MissionFocus::Transcript;
                state.narrow_pane = NarrowPane::Chat;
            }
        }
        MissionKeyAction::MoveUp => apply_move(state, -1, effects),
        MissionKeyAction::MoveDown => apply_move(state, 1, effects),
        MissionKeyAction::MoveLeft => apply_map_horizontal(state, false, effects),
        MissionKeyAction::MoveRight => apply_map_horizontal(state, true, effects),
        MissionKeyAction::PageUp => apply_page(state, true, effects),
        MissionKeyAction::PageDown => apply_page(state, false, effects),
        MissionKeyAction::ScrollTop => apply_jump(state, true, effects),
        MissionKeyAction::ScrollBottom => apply_jump(state, false, effects),
        MissionKeyAction::Select => apply_select(state, effects),
        MissionKeyAction::ToggleExpand => toggle_tree_expand(state, None, effects),
        MissionKeyAction::Expand => toggle_tree_expand(state, Some(true), effects),
        MissionKeyAction::Collapse => toggle_tree_expand(state, Some(false), effects),
        MissionKeyAction::ConfirmAttachChip => {
            dispatch_chat_key(state, KeyAction::ConfirmAttachChip, effects);
        }
        MissionKeyAction::ComposerNewline => {
            if state.view == MissionView::Inbox {
                state.inbox_composer.insert_newline();
            } else {
                dispatch_chat_key(state, KeyAction::ComposerNewline, effects);
            }
        }
        MissionKeyAction::ComposerSubmit => {
            if state.view == MissionView::Inbox {
                if !try_backslash_newline(&mut state.inbox_composer) {
                    submit_inbox_reply(state, effects);
                }
            } else {
                dispatch_chat_key(state, KeyAction::ComposerSubmit, effects);
            }
        }
        MissionKeyAction::ComposerInput(key) => {
            if state.view == MissionView::Inbox {
                let _ = state.inbox_composer.input(key);
            } else {
                dispatch_chat_key(state, KeyAction::ComposerInput(key), effects);
            }
        }
        MissionKeyAction::CancelOrEscape => apply_escape(state, effects),
        MissionKeyAction::ModalUp => move_modal_selection(state, -1),
        MissionKeyAction::ModalDown => move_modal_selection(state, 1),
        MissionKeyAction::ModalConfirm => confirm_modal(state, effects),
        MissionKeyAction::ModalInput(key) => handle_modal_input(state, key, effects),
    }

    state.dirty = true;
}

pub(crate) fn dispatch_chat_key(
    state: &mut MissionState,
    key_action: KeyAction,
    effects: &mut Vec<MissionEffect>,
) {
    sync_chat_focus(state);
    let Some(chat) = &mut state.chat else {
        return;
    };
    let thread_id = chat.thread_id.clone();
    let mut attach_effects = Vec::new();
    chat.apply_key_action(key_action, &mut attach_effects);
    if let Some(toast) = chat.status_toast.take() {
        state.status_toast = Some(toast);
    }
    let mut passthrough = Vec::new();
    let mut slash_cmds = Vec::new();
    for eff in attach_effects {
        match eff {
            AttachEffect::MissionSlash { cmd, arg } => slash_cmds.push((cmd, arg)),
            other => passthrough.push(other),
        }
    }
    map_attach_effects(&thread_id, passthrough, effects);
    for (cmd, arg) in slash_cmds {
        execute_slash_command(state, cmd, arg, effects);
    }
}

pub(crate) fn execute_slash_command(
    state: &mut MissionState,
    cmd: SlashCommand,
    arg: Option<String>,
    effects: &mut Vec<MissionEffect>,
) {
    match cmd {
        SlashCommand::Model => {
            if state.chat.is_some() {
                state.open_modal(
                    MissionModal::ModelPicker {
                        query: arg.unwrap_or_default(),
                        selected: 0,
                    },
                    effects,
                );
            } else {
                state.status_toast = Some("Select a thread first to pick a model".to_owned());
            }
        }
        SlashCommand::Theme => {
            apply_theme_arg(
                &mut state.theme_preset,
                arg.as_deref(),
                &mut state.status_toast,
            );
            if let Some(chat) = &mut state.chat {
                chat.theme_preset = state.theme_preset;
            }
        }
        SlashCommand::Splash => {
            apply_splash_arg(&mut state.splash, arg.as_deref(), &mut state.status_toast);
        }
        SlashCommand::Compact => state.toggle_density(),
        SlashCommand::Density => {
            apply_density_arg(&mut state.density, arg.as_deref(), &mut state.status_toast);
            if let Some(chat) = &mut state.chat {
                chat.density = state.density;
            }
        }
        SlashCommand::Images => {
            apply_images_arg(
                &mut state.image_mode,
                arg.as_deref(),
                &mut state.status_toast,
            );
            if let Some(chat) = &mut state.chat {
                chat.image_mode = state.image_mode;
            }
        }
        SlashCommand::Delivery => {
            apply_delivery_arg(&mut state.delivery, arg.as_deref(), &mut state.status_toast);
            if let Some(chat) = &mut state.chat {
                chat.delivery = state.delivery.clone();
            }
        }
        SlashCommand::Subagents => toggle_subagents(state, effects),
        SlashCommand::Tools => dispatch_chat_key(state, KeyAction::ToggleToolCalls, effects),
        SlashCommand::Digest => toggle_digest(state, effects),
        SlashCommand::Captains => {
            apply_key_action(
                state,
                MissionKeyAction::SwitchView(MissionView::Captains),
                effects,
            );
        }
        SlashCommand::Inbox => {
            apply_key_action(
                state,
                MissionKeyAction::SwitchView(MissionView::Inbox),
                effects,
            );
        }
        SlashCommand::Overview => {
            apply_key_action(
                state,
                MissionKeyAction::SwitchView(MissionView::Overview),
                effects,
            );
        }
        SlashCommand::Map => {
            apply_key_action(
                state,
                MissionKeyAction::SwitchView(MissionView::Map),
                effects,
            );
        }
        SlashCommand::Refresh => apply_key_action(state, MissionKeyAction::Refresh, effects),
        SlashCommand::Interrupt => {
            if let Some(active_id) = state.active_thread_id.clone() {
                state.status_toast = Some("Requesting interrupt…".to_owned());
                effects.push(MissionEffect::InterruptThread(active_id));
            }
        }
        SlashCommand::Open => open_selected_url(state, effects),
        SlashCommand::Mouse => {
            apply_key_action(state, MissionKeyAction::ToggleMouseCapture, effects);
        }
        SlashCommand::Help => state.open_modal(MissionModal::Help, effects),
        SlashCommand::Quit => state.should_quit = true,
    }
    state.dirty = true;
}

pub(crate) fn toggle_digest(state: &mut MissionState, effects: &mut Vec<MissionEffect>) {
    if state.digest.open {
        state.digest.open = false;
        if state.focus == MissionFocus::Digest {
            state.focus = if state.view == MissionView::Map
                || (state.is_narrow() && state.narrow_pane == NarrowPane::List)
            {
                MissionFocus::Sidebar
            } else if state.chat.is_some() {
                MissionFocus::Transcript
            } else {
                MissionFocus::Sidebar
            };
        }
        return;
    }

    let Some((cap_id, cap_name)) = state.target_captain_for_digest() else {
        state.status_toast = Some("Select a Captain or crew thread to inspect digest".to_owned());
        return;
    };

    state.digest.open = true;
    state.digest.captain_id = Some(cap_id.clone());
    state.digest.captain_name = Some(cap_name);
    state.digest.captain_avatar = state
        .tree
        .captains
        .iter()
        .find(|c| c.id == cap_id)
        .and_then(|c| c.avatar.clone());
    state.digest.scroll = 0;
    state.focus = MissionFocus::Digest;
    effects.push(MissionEffect::TriggerDrawerMotion);

    if !state.digest.cache.contains_key(&cap_id) {
        state
            .digest
            .cache
            .insert(cap_id.clone(), DigestLoadStatus::Loading);
        effects.push(MissionEffect::LoadCaptainDigest(cap_id));
    }
}

pub(crate) fn toggle_subagents(state: &mut MissionState, effects: &mut Vec<MissionEffect>) {
    let Some(chat) = &mut state.chat else {
        return;
    };
    chat.subagents_open = !chat.subagents_open;
    if chat.subagents_open {
        state.focus = MissionFocus::Subagents;
        state.narrow_pane = NarrowPane::Chat;
        effects.push(MissionEffect::TriggerDrawerMotion);
    } else if state.focus == MissionFocus::Subagents {
        state.focus = MissionFocus::Transcript;
    }
}

pub(crate) fn focus_composer(state: &mut MissionState) {
    match state.view {
        MissionView::Captains => {
            if state.chat.is_some() {
                state.focus = MissionFocus::Composer;
                state.narrow_pane = NarrowPane::Chat;
            }
        }
        MissionView::Inbox => {
            let items = state.inbox_items();
            if let Some(item) = items.get(state.inbox_cursor) {
                if item.refreshing_after_reply {
                    state.status_toast = Some("Reply sent — waiting for refresh…".to_owned());
                } else if item.is_conversation_ask() {
                    state.focus = MissionFocus::Composer;
                } else {
                    state.status_toast = Some(
                        "Non-conversation gate — press o to open in capy.ai or Enter for chat"
                            .to_owned(),
                    );
                }
            }
        }
        MissionView::Overview | MissionView::Map => {}
    }
}

pub(crate) fn open_selected_url(state: &mut MissionState, effects: &mut Vec<MissionEffect>) {
    let url = match state.view {
        MissionView::Inbox => state
            .inbox_items()
            .get(state.inbox_cursor)
            .map(InboxItem::web_url),
        MissionView::Captains => {
            if state.focus == MissionFocus::Sidebar {
                state.tree.selected_row().and_then(|r| {
                    r.thread_id()
                        .map(|id| format!("https://capy.ai/thread/{id}"))
                })
            } else {
                state.chat.as_ref().map(AttachState::thread_web_url)
            }
        }
        MissionView::Map => state
            .map_topology()
            .focused_thread_id(state.map.focused_col)
            .map(|id| format!("https://capy.ai/thread/{id}")),
        MissionView::Overview => None,
    };
    if let Some(url) = url {
        state.status_toast = Some(format!("Opening {url}"));
        effects.push(MissionEffect::OpenUrl(url));
    }
}

pub(crate) fn step_cursor(current: usize, delta: isize, len: usize) -> usize {
    if delta < 0 {
        current.saturating_sub(delta.unsigned_abs())
    } else {
        current.saturating_add(delta.unsigned_abs()).min(len - 1)
    }
}

fn apply_move(state: &mut MissionState, delta: isize, effects: &mut Vec<MissionEffect>) {
    match state.focus {
        MissionFocus::Sidebar => match state.view {
            MissionView::Captains => {
                let count = state.tree.rows().len();
                if count > 0 {
                    state.tree.cursor = step_cursor(state.tree.cursor, delta, count);
                }
            }
            MissionView::Inbox => {
                let count = state.inbox_items().len();
                if count > 0 {
                    state.inbox_cursor = step_cursor(state.inbox_cursor, delta, count);
                }
            }
            MissionView::Overview => {
                let steps = u16::try_from(delta.unsigned_abs()).unwrap_or(1);
                if delta < 0 {
                    state.overview.scroll_up(steps);
                } else {
                    state.overview.scroll_down(steps);
                }
            }
            MissionView::Map => {
                let topo = state.map_topology();
                state.map.step_column(state.map.focused_col, delta, &topo);
                state.sync_map_and_lazy_load(effects);
            }
        },
        MissionFocus::Transcript => {
            let act = if delta < 0 {
                KeyAction::ScrollUp(1)
            } else {
                KeyAction::ScrollDown(1)
            };
            dispatch_chat_key(state, act, effects);
        }
        MissionFocus::Subagents => {
            let act = if delta < 0 {
                KeyAction::SubagentUp
            } else {
                KeyAction::SubagentDown
            };
            dispatch_chat_key(state, act, effects);
        }
        MissionFocus::Digest => {
            if delta < 0 {
                state.digest.scroll_up(1);
            } else {
                state.digest.scroll_down(1);
            }
        }
        MissionFocus::Composer | MissionFocus::Modal => {}
    }
}

fn apply_page(state: &mut MissionState, up: bool, effects: &mut Vec<MissionEffect>) {
    match state.focus {
        MissionFocus::Transcript => {
            dispatch_chat_key(
                state,
                if up {
                    KeyAction::PageUp
                } else {
                    KeyAction::PageDown
                },
                effects,
            );
        }
        MissionFocus::Digest => {
            let page = state.digest.last_viewport_height.saturating_sub(2).max(1);
            if up {
                state.digest.scroll_up(page);
            } else {
                state.digest.scroll_down(page);
            }
        }
        MissionFocus::Sidebar if state.view == MissionView::Overview => {
            let page = state.overview.last_viewport_height.saturating_sub(2).max(1);
            if up {
                state.overview.scroll_up(page);
            } else {
                state.overview.scroll_down(page);
            }
        }
        MissionFocus::Sidebar => apply_move(state, if up { -5 } else { 5 }, effects),
        MissionFocus::Composer | MissionFocus::Subagents | MissionFocus::Modal => {}
    }
}

fn apply_jump(state: &mut MissionState, top: bool, effects: &mut Vec<MissionEffect>) {
    match state.focus {
        MissionFocus::Sidebar => match state.view {
            MissionView::Captains => {
                let count = state.tree.rows().len();
                state.tree.cursor = if top { 0 } else { count.saturating_sub(1) };
            }
            MissionView::Inbox => {
                let count = state.inbox_items().len();
                state.inbox_cursor = if top { 0 } else { count.saturating_sub(1) };
            }
            MissionView::Overview => {
                if top {
                    state.overview.scroll_top();
                } else {
                    state.overview.scroll_bottom();
                }
            }
            MissionView::Map => {
                let topo = state.map_topology();
                state.map.jump_focused(top, &topo);
                state.sync_map_and_lazy_load(effects);
            }
        },
        MissionFocus::Transcript => {
            dispatch_chat_key(
                state,
                if top {
                    KeyAction::ScrollTop
                } else {
                    KeyAction::ScrollBottom
                },
                effects,
            );
        }
        MissionFocus::Digest => {
            if top {
                state.digest.scroll_top();
            } else {
                state.digest.scroll_bottom();
            }
        }
        MissionFocus::Composer | MissionFocus::Subagents | MissionFocus::Modal => {}
    }
}

fn apply_select(state: &mut MissionState, effects: &mut Vec<MissionEffect>) {
    match state.focus {
        MissionFocus::Sidebar => match state.view {
            MissionView::Captains => {
                let Some(row) = state.tree.selected_row() else {
                    return;
                };
                match row {
                    TreeRow::StandaloneHeader { .. } => {
                        state.tree.standalone_expanded = !state.tree.standalone_expanded;
                        state.tree.clamp_cursor();
                    }
                    TreeRow::CrewPlaceholder { .. } => {}
                    TreeRow::Captain { captain_id, .. } => {
                        state.activate_thread(&captain_id, effects);
                        state.focus = MissionFocus::Transcript;
                        state.narrow_pane = NarrowPane::Chat;
                    }
                    TreeRow::CrewThread { thread_id, .. }
                    | TreeRow::StandaloneThread { thread_id, .. } => {
                        state.activate_thread(&thread_id, effects);
                        state.focus = MissionFocus::Transcript;
                        state.narrow_pane = NarrowPane::Chat;
                    }
                }
            }
            MissionView::Inbox => {
                let items = state.inbox_items();
                if let Some(item) = items.get(state.inbox_cursor) {
                    let thread_id = item.thread.id.clone();
                    if let Some(cap) = item.thread.captain.as_ref() {
                        if state.tree.expand_captain(&cap.jam_id) {
                            effects.push(MissionEffect::LoadCaptainCrew(cap.jam_id.clone()));
                        }
                    } else {
                        state.tree.standalone_expanded = true;
                    }
                    state.view = MissionView::Captains;
                    state.tree.focus_thread_row(&thread_id);
                    state.activate_thread(&thread_id, effects);
                    state.focus = MissionFocus::Transcript;
                    state.narrow_pane = NarrowPane::Chat;
                }
            }
            MissionView::Overview => {}
            MissionView::Map => apply_map_select(state, effects),
        },
        MissionFocus::Subagents => {
            dispatch_chat_key(state, KeyAction::SubagentSelect, effects);
            state.focus = MissionFocus::Transcript;
        }
        _ => {}
    }
}

fn apply_map_horizontal(state: &mut MissionState, right: bool, effects: &mut Vec<MissionEffect>) {
    if state.view != MissionView::Map || state.focus != MissionFocus::Sidebar {
        return;
    }
    state.map.focused_col = if right {
        state.map.focused_col.next()
    } else {
        state.map.focused_col.prev()
    };
    state.sync_map_and_lazy_load(effects);
}

fn apply_map_select(state: &mut MissionState, effects: &mut Vec<MissionEffect>) {
    let topo = state.map_topology();
    match state.map.focused_col {
        MapColumn::Projects => {
            if !topo.captains.is_empty() {
                state.map.focused_col = MapColumn::Captains;
                state.sync_map_and_lazy_load(effects);
            }
        }
        MapColumn::Captains => {
            if let Some(cap) = topo.captains.get(topo.selected_captain) {
                if let Some(cap_id) = cap.captain_id.as_deref() {
                    open_map_thread_in_chat(state, cap_id, Some(cap_id), effects);
                } else if !topo.crew.is_empty() {
                    state.map.focused_col = MapColumn::Crew;
                }
            }
        }
        MapColumn::Crew => {
            if let Some(crew) = topo.crew.get(topo.selected_crew) {
                open_map_thread_in_chat(
                    state,
                    &crew.thread_id,
                    crew.captain_id.as_deref(),
                    effects,
                );
            }
        }
    }
}

fn handle_map_node_click(
    state: &mut MissionState,
    kind: MapNodeKind,
    effects: &mut Vec<MissionEffect>,
) {
    state.focus = MissionFocus::Sidebar;
    match kind {
        MapNodeKind::Project { index } => {
            state.map.focused_col = MapColumn::Projects;
            if state.map.project_idx != index {
                state.map.project_idx = index;
                state.map.captain_idx = 0;
                state.map.captain_scroll = 0;
                state.map.crew_idx = 0;
                state.map.crew_scroll = 0;
            }
            state.sync_map_and_lazy_load(effects);
        }
        MapNodeKind::Captain { index, captain_id } => {
            let already_selected =
                state.map.focused_col == MapColumn::Captains && state.map.captain_idx == index;
            if already_selected && let Some(cap_id) = captain_id.as_deref() {
                open_map_thread_in_chat(state, cap_id, Some(cap_id), effects);
                return;
            }
            state.map.focused_col = MapColumn::Captains;
            if state.map.captain_idx != index {
                state.map.captain_idx = index;
                state.map.crew_idx = 0;
                state.map.crew_scroll = 0;
            }
            state.sync_map_and_lazy_load(effects);
        }
        MapNodeKind::Crew { index, thread_id } => {
            let already_selected =
                state.map.focused_col == MapColumn::Crew && state.map.crew_idx == index;
            let cap_id = state
                .map_topology()
                .crew
                .get(index)
                .and_then(|c| c.captain_id.clone());
            if already_selected {
                open_map_thread_in_chat(state, &thread_id, cap_id.as_deref(), effects);
                return;
            }
            state.map.focused_col = MapColumn::Crew;
            state.map.crew_idx = index;
        }
    }
    state.dirty = true;
}

fn open_map_thread_in_chat(
    state: &mut MissionState,
    thread_id: &str,
    captain_id: Option<&str>,
    effects: &mut Vec<MissionEffect>,
) {
    if let Some(cap_id) = captain_id {
        if state.tree.expand_captain(cap_id) {
            effects.push(MissionEffect::LoadCaptainCrew(cap_id.to_owned()));
        }
    } else {
        state.tree.standalone_expanded = true;
    }
    state.digest.open = false;
    state.view = MissionView::Captains;
    state.tree.focus_thread_row(thread_id);
    state.activate_thread(thread_id, effects);
    state.focus = MissionFocus::Transcript;
    state.narrow_pane = NarrowPane::Chat;
    state.dirty = true;
}

fn toggle_tree_expand(
    state: &mut MissionState,
    force_expand: Option<bool>,
    effects: &mut Vec<MissionEffect>,
) {
    let Some(row) = state.tree.selected_row() else {
        return;
    };
    match row {
        TreeRow::Captain {
            captain_id,
            expanded,
            ..
        } => {
            let target = force_expand.unwrap_or(!expanded);
            if target {
                if state.tree.expand_captain(&captain_id) {
                    effects.push(MissionEffect::LoadCaptainCrew(captain_id));
                }
            } else {
                state.tree.collapse_captain(&captain_id);
            }
        }
        TreeRow::CrewThread { captain_id, .. } | TreeRow::CrewPlaceholder { captain_id, .. } => {
            if force_expand == Some(false) {
                state.tree.collapse_captain(&captain_id);
                state.tree.focus_thread_row(&captain_id);
            }
        }
        TreeRow::StandaloneHeader { expanded, .. } => {
            state.tree.standalone_expanded = force_expand.unwrap_or(!expanded);
            state.tree.clamp_cursor();
        }
        TreeRow::StandaloneThread { .. } => {
            if force_expand == Some(false) {
                state.tree.standalone_expanded = false;
                state.tree.clamp_cursor();
            }
        }
    }
}

fn apply_escape(state: &mut MissionState, effects: &mut Vec<MissionEffect>) {
    match state.focus {
        MissionFocus::Modal => state.close_modal(effects),
        MissionFocus::Composer => {
            if state.view == MissionView::Inbox {
                state.focus = MissionFocus::Sidebar;
            } else if state.has_slash_popup_open() || state.has_unconfirmed_chip() {
                dispatch_chat_key(state, KeyAction::CancelOrEscape, effects);
            } else {
                state.focus = MissionFocus::Transcript;
            }
        }
        MissionFocus::Subagents => state.focus = MissionFocus::Transcript,
        MissionFocus::Digest => toggle_digest(state, effects),
        MissionFocus::Transcript => {
            if state
                .chat
                .as_mut()
                .and_then(|c| c.selection.take())
                .is_some()
            {
                return;
            }
            if state
                .chat
                .as_ref()
                .is_some_and(|c| c.focused_subagent_id.is_some())
            {
                dispatch_chat_key(state, KeyAction::CancelOrEscape, effects);
            } else {
                state.focus = MissionFocus::Sidebar;
                state.narrow_pane = NarrowPane::List;
            }
        }
        MissionFocus::Sidebar => {
            if state.status_toast.is_some() {
                state.status_toast = None;
            }
        }
    }
}

fn submit_inbox_reply(state: &mut MissionState, effects: &mut Vec<MissionEffect>) {
    if state.inbox_sending {
        return;
    }
    let items = state.inbox_items();
    let Some(item) = items.get(state.inbox_cursor) else {
        return;
    };
    if !item.is_conversation_ask() {
        state.status_toast = Some("Non-conversation gate — open in capy.ai with o".to_owned());
        return;
    }
    let text = state.inbox_composer.lines().join("\n");
    if text.trim().is_empty() {
        return;
    }
    let mut fresh = TextArea::default();
    fresh.set_cursor_line_style(Style::default());
    state.inbox_composer = fresh;
    state.inbox_sending = true;
    state.focus = MissionFocus::Sidebar;
    state.status_toast = Some("Sending reply…".to_owned());

    effects.push(MissionEffect::SendInboxReply {
        thread_id: item.thread.id.clone(),
        text,
        delivery: state.delivery.clone(),
        client_key: uuid::Uuid::new_v4().to_string(),
    });
}
