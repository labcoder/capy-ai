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

/// Clears `rect` and paints every cell with `theme.modal_surface()` so underlying
/// text never bleeds through centered modals or the floating `/` slash popup.
pub(crate) fn fill_modal_surface(frame: &mut Frame<'_>, rect: Rect, theme: Theme) {
    frame.render_widget(Clear, rect);
    let surface = theme.modal_surface();
    let clipped = rect.intersection(frame.area());
    let buf = frame.buffer_mut();
    for y in clipped.y..clipped.bottom() {
        for x in clipped.x..clipped.right() {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_style(surface);
            }
        }
    }
}

pub fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &AttachState,
    modal: &ModalKind,
    theme: Theme,
) -> (Rect, Vec<(Rect, usize)>) {
    let rect = modal_rect(area, modal);
    fill_modal_surface(frame, rect, theme);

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
    let surface = theme.modal_surface();
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .style(surface)
        .border_style(theme.on_modal_bg(theme.border(true)))
        .title(Span::styled(
            " Command Palette ",
            theme.on_modal_bg(theme.accent_style()),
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

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" > ", theme.on_modal_bg(theme.accent_style())),
            Span::styled(query, theme.on_modal_bg(theme.text())),
        ]))
        .style(surface),
        chunks[0],
    );

    let list_area = chunks[1];
    if items.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                " No matching commands",
                theme.on_modal_bg(theme.dim()),
            )))
            .style(surface),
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

    let row_w = usize::from(list_area.width);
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

        let is_selected = idx == clamped_sel;
        let row_base = if is_selected {
            theme.selected_row()
        } else {
            theme.on_modal_bg(theme.text())
        };
        let sc_style = if is_selected {
            theme.selected_row()
        } else {
            theme.on_modal_bg(theme.dim())
        };

        let mut spans = Vec::with_capacity(3);
        let mut used = 0usize;
        if shortcut.is_empty() {
            let text = truncate_chars(&format!(" {label}"), row_w);
            used += text.chars().count();
            spans.push(Span::styled(text, row_base));
        } else {
            let tag = format!("[{shortcut}]");
            let tag_len = tag.chars().count();
            let label_budget = row_w.saturating_sub(tag_len + 2).max(4);
            let label_text = format!(" {} ", truncate_chars(label, label_budget));
            used += label_text.chars().count() + tag_len;
            spans.push(Span::styled(label_text, row_base));
            spans.push(Span::styled(tag, sc_style));
        }
        if used < row_w {
            spans.push(Span::styled(" ".repeat(row_w - used), row_base));
        }

        lines.push(Line::from(spans).style(row_base));
    }

    frame.render_widget(Paragraph::new(lines).style(surface), list_area);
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
    let surface = theme.modal_surface();
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .style(surface)
        .border_style(theme.on_modal_bg(theme.border(true)))
        .title(Span::styled(
            " Model Picker (Alt+M / F3) ",
            theme.on_modal_bg(theme.accent_style()),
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
        Span::styled(" filter: ", theme.on_modal_bg(theme.dim())),
        Span::styled(query, theme.on_modal_bg(theme.text())),
        Span::styled(format!("  ({count_label})"), theme.on_modal_bg(theme.dim())),
    ]);
    frame.render_widget(Paragraph::new(filter_line).style(surface), filter_area);

    let list_area = chunks[1];
    if items.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                " No matching models",
                theme.on_modal_bg(theme.dim()),
            )))
            .style(surface),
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

        let is_selected = idx == clamped_sel;
        let row_style = if is_selected {
            theme.selected_row()
        } else {
            surface
        };
        let is_active = active_model_id == Some(item.id.as_str());
        let marker = if is_active { "● " } else { "  " };
        let marker_style = if is_selected {
            theme.selected_row()
        } else if is_active {
            theme.on_modal_bg(theme.accent_style())
        } else {
            theme.on_modal_bg(theme.dim())
        };
        let primary_style = if is_selected {
            theme.selected_row()
        } else {
            theme.on_modal_bg(theme.text().add_modifier(Modifier::BOLD))
        };
        let dim_style = if is_selected {
            theme.selected_row()
        } else {
            theme.on_modal_bg(theme.dim())
        };
        let badge_style = if is_selected {
            theme.selected_row()
        } else {
            theme.on_modal_bg(theme.accent_style())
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
        let mut spans = vec![
            Span::styled(" ", row_style),
            Span::styled(marker, marker_style),
        ];

        let primary_chars = primary.chars().count();
        if primary_chars >= left_budget {
            spans.push(Span::styled(
                truncate_chars(&primary, left_budget),
                primary_style,
            ));
        } else {
            spans.push(Span::styled(primary, primary_style));
            let rem = left_budget.saturating_sub(primary_chars);
            if !id_part.is_empty() && rem > 4 {
                spans.push(Span::styled(truncate_chars(&id_part, rem), dim_style));
            }
        }

        if !billing_badge.is_empty() {
            spans.push(Span::styled(billing_badge, badge_style));
        }
        if !default_tag.is_empty() {
            spans.push(Span::styled(default_tag, dim_style));
        }

        let used: usize = spans.iter().map(|s| s.content.chars().count()).sum();
        if used < max_cols {
            spans.push(Span::styled(" ".repeat(max_cols - used), row_style));
        }
        let line = Line::from(spans).style(row_style);
        lines.push(line);
    }

    frame.render_widget(Paragraph::new(lines).style(surface), list_area);
    hit_rows
}

fn render_help(frame: &mut Frame<'_>, rect: Rect, theme: Theme) {
    let surface = theme.modal_surface();
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .style(surface)
        .border_style(theme.on_modal_bg(theme.border(true)))
        .title(Span::styled(
            " Keybindings & Slash Commands (? / Esc to close) ",
            theme.on_modal_bg(theme.accent_style()),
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
                Line::from(Span::styled(
                    (*k).to_owned(),
                    theme.on_modal_bg(theme.accent_style()),
                ))
                .style(surface)
            } else {
                Line::from(vec![
                    Span::styled(format!("{k:<35}"), theme.on_modal_bg(theme.text())),
                    Span::styled((*desc).to_owned(), theme.on_modal_bg(theme.dim())),
                ])
                .style(surface)
            }
        })
        .collect();

    frame.render_widget(Paragraph::new(lines).style(surface), inner);
}
