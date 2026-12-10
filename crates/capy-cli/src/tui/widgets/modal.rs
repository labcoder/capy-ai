//! Centered modals: Command Palette, live scrollable Model Picker, and Help overlay.

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};

use crate::term::sanitize::sanitize_single_line;
use crate::tui::modal::ModelPickerItem;
use crate::tui::state::{AttachState, ModalKind};
use crate::tui::theme::Theme;
use crate::tui::widgets::header::truncate_chars;

pub fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &AttachState,
    modal: &ModalKind,
    theme: Theme,
) -> (Rect, Vec<(Rect, usize)>) {
    let rect = modal_rect(area, modal);
    frame.render_widget(Clear, rect);

    let rows = match modal {
        ModalKind::CommandPalette { query, selected } => {
            render_command_palette(frame, rect, query, *selected, theme)
        }
        ModalKind::ModelPicker { query, selected } => {
            let items = state.filtered_model_items(query);
            let total = if state.model_catalog.is_empty() {
                state.known_models.len()
            } else {
                state.model_catalog.len()
            };
            render_model_picker_list(
                frame,
                rect,
                query,
                *selected,
                &items,
                total,
                state.active_model_label(),
                theme,
            )
        }
        ModalKind::Help => {
            render_help(frame, rect, theme);
            Vec::new()
        }
    };

    (rect, rows)
}

pub(crate) fn modal_rect(area: Rect, modal: &ModalKind) -> Rect {
    let (target_w, target_h) = match modal {
        ModalKind::CommandPalette { .. } => (66, 18),
        ModalKind::ModelPicker { .. } => (74, 18),
        ModalKind::Help => (72, 24),
    };
    centered_modal_rect(area, target_w, target_h)
}

pub(crate) fn centered_modal_rect(area: Rect, target_w: u16, target_h: u16) -> Rect {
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

fn render_command_palette(
    frame: &mut Frame<'_>,
    rect: Rect,
    query: &str,
    selected: usize,
    theme: Theme,
) -> Vec<(Rect, usize)> {
    let items: Vec<(String, String)> = AttachState::filtered_palette_commands(query)
        .into_iter()
        .map(|cmd| (cmd.label().to_owned(), cmd.shortcut().to_owned()))
        .collect();
    render_palette_list(frame, rect, query, selected, &items, theme)
}

pub(crate) fn render_palette_list(
    frame: &mut Frame<'_>,
    rect: Rect,
    query: &str,
    selected: usize,
    items: &[(String, String)],
    theme: Theme,
) -> Vec<(Rect, usize)> {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme.border(true))
        .title(Span::styled(" Command Palette ", theme.accent_style()));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    if inner.width == 0 || inner.height < 2 {
        return Vec::new();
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

    let list_area = chunks[1];
    if items.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                " No matching commands",
                theme.dim(),
            ))),
            list_area,
        );
        return Vec::new();
    }

    let visible_h = usize::from(list_area.height);
    let clamped_sel = selected.min(items.len().saturating_sub(1));
    let scroll_top = if clamped_sel >= visible_h && visible_h > 0 {
        clamped_sel + 1 - visible_h
    } else {
        0
    };

    let mut lines = Vec::with_capacity(visible_h.min(items.len()));
    let mut hit_rows = Vec::with_capacity(visible_h.min(items.len()));
    for (vis_idx, (idx, (label, shortcut))) in items
        .iter()
        .enumerate()
        .skip(scroll_top)
        .take(visible_h)
        .enumerate()
    {
        let row_y = list_area
            .y
            .saturating_add(u16::try_from(vis_idx).unwrap_or(0));
        hit_rows.push((Rect::new(list_area.x, row_y, list_area.width, 1), idx));

        let line = if shortcut.is_empty() {
            Line::from(format!(" {label}"))
        } else {
            Line::from(vec![
                Span::raw(format!(" {label} ")),
                Span::styled(format!("[{shortcut}]"), theme.dim()),
            ])
        };
        lines.push(if idx == clamped_sel {
            line.style(theme.selected_row())
        } else {
            line
        });
    }

    frame.render_widget(Paragraph::new(lines), list_area);
    hit_rows
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(crate) fn render_model_picker_list(
    frame: &mut Frame<'_>,
    rect: Rect,
    query: &str,
    selected: usize,
    items: &[ModelPickerItem],
    total_catalog: usize,
    active_model_id: Option<&str>,
    theme: Theme,
) -> Vec<(Rect, usize)> {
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
        return Vec::new();
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(inner);

    let count_label = if query.trim().is_empty() {
        format!("{total_catalog} models")
    } else {
        format!("{}/{total_catalog}", items.len())
    };
    let filter_area = chunks[0];
    let filter_line = Line::from(vec![
        Span::styled(" filter: ", theme.dim()),
        Span::styled(query, theme.text()),
        Span::styled(format!("  ({count_label})"), theme.dim()),
    ]);
    frame.render_widget(Paragraph::new(filter_line), filter_area);

    let list_area = chunks[1];
    if items.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(" No matching models", theme.dim()))),
            list_area,
        );
        return Vec::new();
    }

    let visible_h = usize::from(list_area.height);
    let clamped_sel = selected.min(items.len().saturating_sub(1));
    let scroll_top = if clamped_sel >= visible_h && visible_h > 0 {
        clamped_sel + 1 - visible_h
    } else {
        0
    };

    let max_cols = usize::from(list_area.width);
    let mut lines = Vec::with_capacity(visible_h.min(items.len()));
    let mut hit_rows = Vec::with_capacity(visible_h.min(items.len()));

    for (vis_idx, (idx, item)) in items
        .iter()
        .enumerate()
        .skip(scroll_top)
        .take(visible_h)
        .enumerate()
    {
        let row_y = list_area
            .y
            .saturating_add(u16::try_from(vis_idx).unwrap_or(0));
        hit_rows.push((Rect::new(list_area.x, row_y, list_area.width, 1), idx));

        let is_active = active_model_id == Some(item.id.as_str());
        let marker = if is_active { "● " } else { "  " };
        let marker_style = if is_active {
            theme.accent_style()
        } else {
            theme.dim()
        };

        let billing_badge = if item.billing.is_empty() {
            String::new()
        } else {
            format!(" [{}]", sanitize_single_line(&item.billing))
        };
        let default_tag = if item.is_default { " (default)" } else { "" };
        let suffix_len = billing_badge.chars().count() + default_tag.chars().count();

        let primary = if item.name.is_empty() || item.is_custom {
            sanitize_single_line(&item.id)
        } else {
            sanitize_single_line(&item.name)
        };
        let show_id = !item.name.is_empty() && item.name != item.id && !item.is_custom;
        let id_part = if show_id {
            format!("  {}", sanitize_single_line(&item.id))
        } else {
            String::new()
        };

        let left_budget = max_cols.saturating_sub(3 + suffix_len).max(10);
        let mut spans = vec![Span::raw(" "), Span::styled(marker, marker_style)];

        let primary_chars = primary.chars().count();
        if primary_chars >= left_budget {
            spans.push(Span::styled(
                truncate_chars(&primary, left_budget),
                theme.text().add_modifier(Modifier::BOLD),
            ));
        } else {
            spans.push(Span::styled(
                primary,
                theme.text().add_modifier(Modifier::BOLD),
            ));
            let rem = left_budget.saturating_sub(primary_chars);
            if !id_part.is_empty() && rem > 4 {
                spans.push(Span::styled(truncate_chars(&id_part, rem), theme.dim()));
            }
        }

        if !billing_badge.is_empty() {
            spans.push(Span::styled(billing_badge, theme.accent_style()));
        }
        if !default_tag.is_empty() {
            spans.push(Span::styled(default_tag, theme.dim()));
        }

        let line = Line::from(spans);
        lines.push(if idx == clamped_sel {
            line.style(theme.selected_row())
        } else {
            line
        });
    }

    frame.render_widget(Paragraph::new(lines), list_area);
    hit_rows
}

fn render_help(frame: &mut Frame<'_>, rect: Rect, theme: Theme) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme.border(true))
        .title(Span::styled(
            " Keybindings & Slash Commands (? / Esc to close) ",
            theme.accent_style(),
        ));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let entries = [
        ("Navigation & Mouse", ""),
        ("  i / Tab  ·  Click Composer", "Focus composer"),
        (
            "  j / k / ↑ / ↓  ·  Wheel",
            "Scroll transcript (toggles follow)",
        ),
        (
            "  PgUp / PgDn / Home / G",
            "Page scroll / top / follow bottom",
        ),
        (
            "  g / s / t / o / r",
            "Images / Subagents / Tools / Open / Refresh",
        ),
        ("  Ctrl+P / :", "Command palette"),
        ("  q / Ctrl+C", "Exit cleanly"),
        ("Composer & Slash Commands", ""),
        (
            "  /",
            "Open slash popup (/model /theme /splash /compact /quit …)",
        ),
        (
            "  Tab / ↑ / ↓ / Enter / Esc",
            "Complete / move / run / dismiss slash popup",
        ),
        ("  Enter", "Send message (or confirm paste chip)"),
        ("  Ctrl+J / \\ + Enter / Shift+Enter", "Insert newline"),
        (
            "  Alt+D / F2  ·  Alt+M / F3",
            "Cycle delivery · Model picker",
        ),
        ("  Alt+X", "Toggle mouse capture (native copy)"),
    ];

    let lines: Vec<Line<'static>> = entries
        .iter()
        .map(|(k, desc)| {
            if desc.is_empty() {
                Line::from(Span::styled((*k).to_owned(), theme.accent_style()))
            } else {
                Line::from(vec![
                    Span::styled(format!("{k:<35}"), theme.text()),
                    Span::styled((*desc).to_owned(), theme.dim()),
                ])
            }
        })
        .collect();

    frame.render_widget(Paragraph::new(lines), inner);
}
