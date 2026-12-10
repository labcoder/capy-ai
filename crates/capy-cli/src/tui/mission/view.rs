//! Responsive Mission Control renderer (`>= 80 col` 2-column split, `< 80 col` single-column).

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};

use crate::term::osc8::LinkSpan;
use crate::term::sanitize::sanitize_single_line;
use crate::tui::images::ImageLoadRequest;
use crate::tui::mission::MissionView;
use crate::tui::mission::digest::render_digest;
use crate::tui::mission::inbox::{InboxRenderCtx, render_inbox};
use crate::tui::mission::keymap::MissionFocus;
use crate::tui::mission::overview::render_overview;
use crate::tui::mission::state::{
    MissionModal, MissionState, NarrowPane, filtered_mission_commands,
};
use crate::tui::mission::tree::render_tree;
use crate::tui::motion::{MotionController, MotionRegions};
use crate::tui::state::AttachState;
use crate::tui::theme::Theme;
use crate::tui::widgets::{NARROW_BREAKPOINT, composer, header, subagents, transcript};

/// Layout metadata produced by one Mission Control render pass.
#[derive(Debug, Default)]
pub struct MissionFrameRegions {
    pub motion: MotionRegions,
    pub links: Vec<LinkSpan>,
    pub excluded_rects: Vec<Rect>,
    pub image_requests: Vec<ImageLoadRequest>,
    pub chat_viewport_height: u16,
    pub chat_max_scroll: u16,
    pub digest_viewport_height: u16,
    pub digest_max_scroll: u16,
    pub overview_viewport_height: u16,
    pub overview_max_scroll: u16,
}

/// Renders the complete `capy tui` Mission Control frame.
pub fn render(
    frame: &mut Frame<'_>,
    state: &mut MissionState,
    theme: Theme,
    motion: &MotionController,
) -> MissionFrameRegions {
    let area = frame.area();
    let mut regions = MissionFrameRegions::default();
    if area.width < 8 || area.height < 6 {
        return regions;
    }

    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(4),
            Constraint::Length(1),
        ])
        .split(area);

    let occluding_modal = state.modal.as_ref().map(|m| modal_rect(area, m));
    let inbox_items = state.inbox_items();
    render_top_bar(frame, root[0], state, inbox_items.len(), theme);

    match state.view {
        MissionView::Captains => {
            render_captains_view(
                frame,
                root[1],
                state,
                theme,
                motion,
                area.width,
                occluding_modal,
                &mut regions,
            );
        }
        MissionView::Inbox => {
            let ctx = InboxRenderCtx {
                items: &inbox_items,
                cursor: state.inbox_cursor,
                focus: state.focus,
                composer: &state.inbox_composer,
                delivery: &state.delivery,
                sending: state.inbox_sending,
                theme,
            };
            regions.links.extend(render_inbox(frame, root[1], &ctx));
        }
        MissionView::Overview => {
            let (vp_h, max_s) = render_overview(
                frame,
                root[1],
                &state.overview,
                &state.tree,
                state.focus == MissionFocus::Sidebar,
                theme,
            );
            regions.overview_viewport_height = vp_h;
            regions.overview_max_scroll = max_s;
        }
    }

    render_footer(frame, root[2], state, theme);

    if let Some(modal) = &state.modal {
        let modal_rect = render_modal(frame, area, state, modal, theme);
        regions.motion.backdrop = Some(area);
        regions.motion.modal = Some(modal_rect);
    }

    regions
}

fn render_top_bar(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &MissionState,
    inbox_count: usize,
    theme: Theme,
) {
    let narrow = area.width < NARROW_BREAKPOINT;
    let cap_style = if state.view == MissionView::Captains {
        theme.accent_style().add_modifier(Modifier::BOLD)
    } else {
        theme.dim()
    };
    let inbox_style = if state.view == MissionView::Inbox {
        theme.accent_style().add_modifier(Modifier::BOLD)
    } else if inbox_count > 0 {
        theme.warning()
    } else {
        theme.dim()
    };
    let overview_style = if state.view == MissionView::Overview {
        theme.accent_style().add_modifier(Modifier::BOLD)
    } else {
        theme.dim()
    };

    let cap_label = if narrow {
        "[1] Crew"
    } else {
        "[1] Captains & Chat"
    };
    let inbox_label = if inbox_count > 0 {
        format!("[2] Inbox ({inbox_count})")
    } else {
        "[2] Inbox".to_owned()
    };
    let overview_label = if narrow { "[3] Over" } else { "[3] Overview" };

    let mut spans = vec![
        Span::raw(" "),
        Span::styled(cap_label, cap_style),
        Span::raw("  "),
        Span::styled(inbox_label, inbox_style),
        Span::raw("  "),
        Span::styled(overview_label, overview_style),
    ];

    if !narrow && let Some(proj) = state.project_label.as_deref() {
        spans.push(Span::styled("  ·  ", theme.dim()));
        spans.push(Span::styled(sanitize_single_line(proj), theme.text()));
    }

    if narrow && state.view == MissionView::Captains {
        let pane_tag = match state.narrow_pane {
            NarrowPane::List => " [list]",
            NarrowPane::Chat => " [chat]",
        };
        spans.push(Span::styled(pane_tag, theme.dim()));
    }

    spans.push(Span::styled("  · ", theme.dim()));
    spans.push(Span::styled(state.freshness_label(), theme.dim()));

    if !state.mouse_captured {
        spans.push(Span::raw(" "));
        spans.push(Span::styled("[Copy]", theme.warning()));
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn render_captains_view(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &mut MissionState,
    theme: Theme,
    motion: &MotionController,
    viewport_cols: u16,
    occluding_modal: Option<Rect>,
    regions: &mut MissionFrameRegions,
) {
    let narrow = area.width < NARROW_BREAKPOINT;

    if narrow {
        // Single-column Rex iOS / narrow mode: Digest overlay OR Tree list OR active Chat.
        if state.digest.open {
            let out = render_digest(
                frame,
                area,
                &state.digest,
                state.focus == MissionFocus::Digest,
                theme,
            );
            regions.motion.drawer = Some(area);
            regions.links.extend(out.links);
            regions.digest_max_scroll = out.max_scroll;
            regions.digest_viewport_height = out.viewport_height;
            return;
        }

        match state.narrow_pane {
            NarrowPane::List => {
                render_tree(
                    frame,
                    area,
                    &state.tree,
                    state.active_thread_id.as_deref(),
                    state.focus == MissionFocus::Sidebar,
                    theme,
                );
            }
            NarrowPane::Chat => {
                render_chat_pane(
                    frame,
                    area,
                    state,
                    theme,
                    motion,
                    viewport_cols,
                    occluding_modal,
                    regions,
                );
            }
        }
        return;
    }

    // Wide (>= 80 cols): left rail + right chat pane (with optional Digest drawer).
    let rail_w = (area.width * 30 / 100).clamp(26, 38);
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(rail_w), Constraint::Min(40)])
        .split(area);

    render_tree(
        frame,
        cols[0],
        &state.tree,
        state.active_thread_id.as_deref(),
        state.focus == MissionFocus::Sidebar,
        theme,
    );

    if state.digest.open {
        let (chat_area, digest_area) = if cols[1].width >= 76 {
            let dig_w = (cols[1].width * 38 / 100).clamp(28, 44);
            let split = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Min(36), Constraint::Length(dig_w)])
                .split(cols[1]);
            (split[0], split[1])
        } else {
            let dig_h = (cols[1].height * 40 / 100)
                .clamp(5, 12)
                .min(cols[1].height.saturating_sub(6).max(3));
            let split = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Length(dig_h), Constraint::Min(5)])
                .split(cols[1]);
            (split[1], split[0])
        };
        let out = render_digest(
            frame,
            digest_area,
            &state.digest,
            state.focus == MissionFocus::Digest,
            theme,
        );
        regions.motion.drawer = Some(digest_area);
        regions.links.extend(out.links);
        regions.digest_max_scroll = out.max_scroll;
        regions.digest_viewport_height = out.viewport_height;
        render_chat_pane(
            frame,
            chat_area,
            state,
            theme,
            motion,
            viewport_cols,
            occluding_modal,
            regions,
        );
    } else {
        render_chat_pane(
            frame,
            cols[1],
            state,
            theme,
            motion,
            viewport_cols,
            occluding_modal,
            regions,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_chat_pane(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &mut MissionState,
    theme: Theme,
    motion: &MotionController,
    viewport_cols: u16,
    occluding_modal: Option<Rect>,
    regions: &mut MissionFrameRegions,
) {
    let focus = state.focus;
    let Some(chat) = state.chat.as_mut() else {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(theme.border(false))
            .title(Span::styled(" Live Chat ", theme.dim()));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.width > 0 && inner.height > 0 {
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    "Select a Captain or thread and press Enter to open live chat.",
                    theme.dim(),
                )))
                .wrap(Wrap { trim: false }),
                inner,
            );
        }
        return;
    };

    if area.height < 6 {
        header::render(frame, area, chat, theme);
        return;
    }

    let chip_height = u16::from(!chat.pending_chips.is_empty());
    let composer_lines = u16::try_from(chat.composer.lines().len()).unwrap_or(1);
    let max_composer = (area.height / 3).max(3);
    let composer_box_height = composer_lines
        .saturating_add(2)
        .clamp(3, max_composer.min(6));
    let composer_total = composer_box_height.saturating_add(chip_height);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(composer_total),
        ])
        .split(area);

    header::render(frame, rows[0], chat, theme);

    let (tx_area, sa_area) = split_subagents_area(rows[1], chat);
    if let Some(drawer) = sa_area {
        subagents::render_with_focus(frame, drawer, chat, theme, focus == MissionFocus::Subagents);
        regions.motion.drawer = Some(drawer);
    }

    let tx_out = transcript::render_with_focus(
        frame,
        tx_area,
        chat,
        theme,
        motion.is_reduced_motion(),
        focus == MissionFocus::Transcript,
        viewport_cols,
        occluding_modal,
    );
    regions.motion.streaming_rail = tx_out.streaming_rail;
    regions.links.extend(tx_out.links);
    regions.excluded_rects = tx_out.excluded_rects;
    regions.image_requests = tx_out.image_requests;
    regions.chat_viewport_height = tx_out.viewport_height;
    regions.chat_max_scroll = tx_out.max_scroll;

    composer::render_with_focus(
        frame,
        rows[2],
        chat,
        theme,
        motion.is_reduced_motion(),
        focus == MissionFocus::Composer,
    );
}

fn split_subagents_area(main: Rect, chat: &AttachState) -> (Rect, Option<Rect>) {
    if !chat.subagents_open {
        return (main, None);
    }
    if main.width >= NARROW_BREAKPOINT {
        let drawer_w = (main.width / 3).clamp(22, 32);
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(28), Constraint::Length(drawer_w)])
            .split(main);
        (cols[0], Some(cols[1]))
    } else {
        let rows_needed = u16::try_from(chat.subagents.len())
            .unwrap_or(0)
            .saturating_add(3);
        let drawer_h = rows_needed
            .clamp(3, 6)
            .min(main.height.saturating_sub(4).max(3));
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(drawer_h), Constraint::Min(3)])
            .split(main);
        (rows[1], Some(rows[0]))
    }
}

fn render_footer(frame: &mut Frame<'_>, area: Rect, state: &MissionState, theme: Theme) {
    if let Some(toast) = &state.status_toast {
        let line = Line::from(vec![
            Span::styled(" › ", theme.accent_style()),
            Span::styled(sanitize_single_line(toast), theme.text()),
        ]);
        frame.render_widget(Paragraph::new(line), area);
        return;
    }

    let narrow = area.width < NARROW_BREAKPOINT;
    let hint = match (state.view, state.focus, narrow) {
        (_, MissionFocus::Composer, true) => " Enter send · S-Enter nl · Alt+D mode · Esc nav",
        (_, MissionFocus::Composer, false) => {
            " Enter send · Shift+Enter/Alt+Enter nl · Alt+D delivery · Alt+M model · Alt+X mouse · Esc nav"
        }
        (_, MissionFocus::Modal, _) => " ↑/↓ pick · Enter ok · Esc close",
        (_, MissionFocus::Digest, _) => " j/k scroll · d/Esc close digest · r refresh · q quit",
        (_, MissionFocus::Subagents, _) => " j/k move · Enter view · s close · Esc back",
        (MissionView::Captains, MissionFocus::Sidebar, true) => {
            " j/k move · Space fold · Enter chat · d digest · 2 inbox · q quit"
        }
        (MissionView::Captains, MissionFocus::Sidebar, false) => {
            " j/k move · Space/←/→ fold · Enter open · d digest · 2 inbox · r refresh · ? help · q quit"
        }
        (MissionView::Captains, MissionFocus::Transcript, true) => {
            " i compose · j/k scroll · s subagents · d digest · b/Esc list · q quit"
        }
        (MissionView::Captains, MissionFocus::Transcript, false) => {
            " i/Tab compose · j/k scroll · s subagents · d digest · t tools · b tree · Ctrl+P palette · q quit"
        }
        (MissionView::Inbox, MissionFocus::Sidebar, true) => {
            " j/k pick · i reply · o open · Enter chat · 1 crew · q quit"
        }
        (MissionView::Inbox, MissionFocus::Sidebar, false) => {
            " j/k select · i inline reply · o open gate · Enter jump to chat · 1 captains · r refresh · q quit"
        }
        (MissionView::Inbox, MissionFocus::Transcript, _) => {
            " 1 captains · 2 inbox · 3 overview · r refresh · q quit"
        }
        (MissionView::Overview, _, true) => " j/k scroll · 1 crew · 2 inbox · r refresh · q quit",
        (MissionView::Overview, _, false) => {
            " j/k/PgUp/PgDn scroll · 1 captains · 2 inbox · r refresh · ? help · q quit"
        }
    };

    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(hint, theme.dim()))),
        area,
    );
}

fn modal_rect(area: Rect, modal: &MissionModal) -> Rect {
    let (target_w, target_h) = match modal {
        MissionModal::CommandPalette { .. } => (64, 18),
        MissionModal::ModelPicker { .. } => (56, 13),
        MissionModal::Help => (66, 20),
    };
    let width = target_w
        .min(area.width.saturating_sub(4))
        .max(24)
        .min(area.width);
    let height = target_h
        .min(area.height.saturating_sub(2))
        .max(8)
        .min(area.height);
    let x = area.x + area.width.saturating_sub(width) / 2;
    let y = area.y + area.height.saturating_sub(height) / 2;
    Rect::new(x, y, width, height)
}

fn render_modal(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &MissionState,
    modal: &MissionModal,
    theme: Theme,
) -> Rect {
    let rect = modal_rect(area, modal);

    frame.render_widget(Clear, rect);

    match modal {
        MissionModal::CommandPalette { query, selected } => {
            render_palette(frame, rect, query, *selected, theme);
        }
        MissionModal::ModelPicker { query, selected } => {
            render_model_picker(frame, rect, state, query, *selected, theme);
        }
        MissionModal::Help => render_help(frame, rect, theme),
    }

    rect
}

fn render_palette(frame: &mut Frame<'_>, rect: Rect, query: &str, selected: usize, theme: Theme) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme.border(true))
        .title(Span::styled(" Command Palette ", theme.accent_style()));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    if inner.width == 0 || inner.height < 2 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(inner);

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" > ", theme.accent_style()),
            Span::styled(query, theme.text()),
        ])),
        chunks[0],
    );

    let items = filtered_mission_commands(query);
    let mut lines = Vec::new();
    for (idx, cmd) in items.iter().enumerate() {
        let shortcut = cmd.shortcut();
        let line = if shortcut.is_empty() {
            Line::from(format!(" {}", cmd.label()))
        } else {
            Line::from(vec![
                Span::raw(format!(" {} ", cmd.label())),
                Span::styled(format!("[{shortcut}]"), theme.dim()),
            ])
        };
        lines.push(if idx == selected {
            line.style(theme.selected_row())
        } else {
            line
        });
    }
    if lines.is_empty() {
        lines.push(Line::from(Span::styled(
            " No matching commands",
            theme.dim(),
        )));
    }
    frame.render_widget(Paragraph::new(lines), chunks[1]);
}

fn render_model_picker(
    frame: &mut Frame<'_>,
    rect: Rect,
    state: &MissionState,
    query: &str,
    selected: usize,
    theme: Theme,
) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme.border(true))
        .title(Span::styled(
            " Model Picker (Alt+M / F3) ",
            theme.accent_style(),
        ));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    if inner.width == 0 || inner.height < 2 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(inner);

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" filter: ", theme.dim()),
            Span::styled(query, theme.text()),
        ])),
        chunks[0],
    );

    let models = state.filtered_models(query);
    let current = state
        .chat
        .as_ref()
        .and_then(AttachState::active_model_label);
    let lines: Vec<Line<'static>> = models
        .iter()
        .enumerate()
        .map(|(idx, model)| {
            let marker = if current == Some(model.as_str()) {
                "● "
            } else {
                "  "
            };
            let line = Line::from(format!(" {marker}{model}"));
            if idx == selected {
                line.style(theme.selected_row())
            } else {
                line
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), chunks[1]);
}

fn render_help(frame: &mut Frame<'_>, rect: Rect, theme: Theme) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme.border(true))
        .title(Span::styled(
            " Mission Control Keybindings (? / Esc) ",
            theme.accent_style(),
        ));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let entries = [
        ("Views & Navigation", ""),
        (
            "  1 / 2 / 3",
            "Switch Captains / Needs-You Inbox / Overview",
        ),
        ("  j / k / ↑ / ↓", "Move cursor or scroll active pane"),
        (
            "  Space / ← / →",
            "Expand / collapse Captain crew or Standalone",
        ),
        ("  Enter", "Open selected thread in live Chat"),
        ("  b / Esc", "Return to tree / list (or close drawer/modal)"),
        ("  d / s / t", "Digest inspector / Subagents / Tool details"),
        ("  g", "Cycle inline images (auto/halfblocks/off)"),
        ("  o / r", "Open in capy.ai / Refresh snapshot now"),
        ("  Ctrl+P / :", "Command palette"),
        ("  q / Ctrl+C", "Exit cleanly (clears OSC 7501 & 7577)"),
        ("Composer (Chat & Inbox Inline Reply)", ""),
        ("  i / Tab", "Focus composer (Enter sends / confirms chip)"),
        ("  Shift+Enter / Alt+Enter / Ctrl+J", "Insert newline"),
        (
            "  Alt+D / F2  ·  Alt+M / F3",
            "Cycle delivery · Model picker",
        ),
        ("  Alt+X", "Toggle mouse capture (native text copy)"),
    ];

    let lines: Vec<Line<'static>> = entries
        .iter()
        .map(|(k, desc)| {
            if desc.is_empty() {
                Line::from(Span::styled((*k).to_owned(), theme.accent_style()))
            } else {
                Line::from(vec![
                    Span::styled(format!("{k:<34}"), theme.text()),
                    Span::styled((*desc).to_owned(), theme.dim()),
                ])
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}
