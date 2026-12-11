//! Centered modals: Command Palette, live scrollable Model Picker, Help overlay, and Image Lightbox.

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};

use crate::output::format_bytes;
use crate::term::sanitize::sanitize_single_line;
use crate::tui::dither;
use crate::tui::images::{
    ImageCache, ImageConfig, ImageLoadRequest, ImageMode, ImageProtocol, ImageStatus,
    render_sliced_image, select_image_protocol,
};
use crate::tui::modal::{LightboxItem, ModelPickerItem};
use crate::tui::state::{AttachState, ModalKind};
use crate::tui::theme::Theme;
use crate::tui::widgets::header::truncate_chars;

/// Layout, hit-test, Kitty exclusion, and lazy image requests produced by modal rendering.
#[derive(Debug, Default)]
pub struct ModalRenderOutput {
    pub rect: Rect,
    pub rows: Vec<(Rect, usize)>,
    pub lightbox_prev: Rect,
    pub lightbox_next: Rect,
    pub excluded_rects: Vec<Rect>,
    pub image_requests: Vec<ImageLoadRequest>,
}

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
    state: &mut AttachState,
    modal: &ModalKind,
    theme: Theme,
) -> ModalRenderOutput {
    let rect = modal_rect(area, modal);
    fill_modal_surface(frame, rect, theme);

    match modal {
        ModalKind::CommandPalette { query, selected } => {
            let rows = render_command_palette(frame, rect, query, *selected, theme);
            ModalRenderOutput {
                rect,
                rows,
                ..ModalRenderOutput::default()
            }
        }
        ModalKind::ModelPicker { query, selected } => {
            let items = state.filtered_model_items(query);
            let total = if state.model_catalog.is_empty() {
                state.known_models.len()
            } else {
                state.model_catalog.len()
            };
            let rows = render_model_picker_list(
                frame,
                rect,
                query,
                *selected,
                &items,
                total,
                state.active_model_label(),
                theme,
            );
            ModalRenderOutput {
                rect,
                rows,
                ..ModalRenderOutput::default()
            }
        }
        ModalKind::Help => {
            render_help(frame, rect, theme);
            ModalRenderOutput {
                rect,
                ..ModalRenderOutput::default()
            }
        }
        ModalKind::ImageLightbox { attachments, index } => render_image_lightbox(
            frame,
            rect,
            attachments,
            *index,
            &mut state.image_cache,
            state.image_mode,
            state.image_config,
            area.width,
            theme,
        ),
    }
}

pub(crate) fn modal_rect(area: Rect, modal: &ModalKind) -> Rect {
    match modal {
        ModalKind::CommandPalette { .. } => centered_modal_rect(area, 66, 18),
        ModalKind::ModelPicker { .. } => centered_modal_rect(area, 74, 18),
        ModalKind::Help => centered_modal_rect(area, 72, 24),
        ModalKind::ImageLightbox { .. } => lightbox_modal_rect(area),
    }
}

/// Computes the centered Image Lightbox modal frame (~86% of the terminal viewport).
pub(crate) fn lightbox_modal_rect(area: Rect) -> Rect {
    let target_w = u16::try_from((u32::from(area.width) * 86) / 100).unwrap_or(area.width);
    let target_h = u16::try_from((u32::from(area.height) * 86) / 100).unwrap_or(area.height);
    let max_w = area.width.saturating_sub(2).max(1);
    let max_h = area.height.saturating_sub(2).max(1);
    let width = target_w.clamp(24.min(max_w), max_w).min(area.width);
    let height = target_h.clamp(10.min(max_h), max_h).min(area.height);
    let x = area.x + area.width.saturating_sub(width) / 2;
    let y = area.y + area.height.saturating_sub(height) / 2;
    Rect::new(x, y, width, height)
}

/// Renders the centered full-screen Image Lightbox modal (shared by `capy attach` and `capy tui`).
#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::cast_precision_loss
)]
pub(crate) fn render_image_lightbox(
    frame: &mut Frame<'_>,
    rect: Rect,
    attachments: &[LightboxItem],
    index: usize,
    image_cache: &mut ImageCache,
    image_mode: ImageMode,
    image_config: ImageConfig,
    viewport_cols: u16,
    theme: Theme,
) -> ModalRenderOutput {
    let mut out = ModalRenderOutput {
        rect,
        ..ModalRenderOutput::default()
    };
    let surface = theme.modal_surface();

    let total = attachments.len();
    let clamped_idx = if total == 0 { 0 } else { index % total };
    let active_item = attachments.get(clamped_idx);

    let title_text = if let Some(item) = active_item {
        let name = sanitize_single_line(&item.filename);
        let size = format_bytes(item.size_bytes as f64);
        let pos = format!("{}/{total}", clamped_idx + 1);
        let max_title = usize::from(rect.width.saturating_sub(4)).max(8);
        let full = format!("{name} · {size} · {pos}");
        format!(" {} ", truncate_chars(&full, max_title))
    } else {
        " Image Preview ".to_owned()
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .style(surface)
        .border_style(theme.on_modal_bg(theme.border(true)))
        .title(Span::styled(
            title_text,
            theme
                .on_modal_bg(theme.accent_style())
                .add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if inner.width < 4 || inner.height < 3 {
        return out;
    }

    let show_rule = inner.height >= 4;
    let chunks = if show_rule {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(1),
                Constraint::Length(1),
                Constraint::Length(1),
            ])
            .split(inner)
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(1), Constraint::Length(1)])
            .split(inner)
    };

    let canvas_outer = chunks[0];
    let footer_area = if show_rule {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "─".repeat(usize::from(chunks[1].width)),
                theme.on_modal_bg(theme.hairline()),
            )))
            .style(surface),
            chunks[1],
        );
        chunks[2]
    } else {
        chunks[1]
    };

    let pad_x = u16::from(canvas_outer.width >= 10);
    let img_area = Rect::new(
        canvas_outer.x.saturating_add(pad_x),
        canvas_outer.y,
        canvas_outer.width.saturating_sub(pad_x.saturating_mul(2)),
        canvas_outer.height,
    );

    if let Some(item) = active_item {
        let protocol = select_image_protocol(
            image_mode,
            image_config.caps,
            image_config.osc_policy,
            viewport_cols,
        );
        match image_cache.status(&item.file_id) {
            ImageStatus::Idle => {
                if protocol == ImageProtocol::Off {
                    render_centered_lightbox_msg(
                        frame,
                        img_area,
                        "Inline image previews are off (press g to enable)",
                        theme,
                    );
                } else {
                    out.image_requests.push(ImageLoadRequest {
                        file_id: item.file_id.clone(),
                        size_bytes: item.size_bytes as f64,
                    });
                    render_centered_lightbox_msg(frame, img_area, "Loading image…", theme);
                }
            }
            ImageStatus::Loading => {
                render_centered_lightbox_msg(frame, img_area, "Loading image…", theme);
            }
            ImageStatus::TooLarge => {
                render_centered_lightbox_msg(frame, img_area, "Preview skipped (>10 MiB)", theme);
            }
            ImageStatus::Failed(reason) => {
                let msg = format!("Preview unavailable: {}", sanitize_single_line(reason));
                render_centered_lightbox_msg(frame, img_area, &msg, theme);
            }
            ImageStatus::Ready { .. } => {
                if protocol == ImageProtocol::Off {
                    render_centered_lightbox_msg(
                        frame,
                        img_area,
                        "Inline image previews are off (press g to enable)",
                        theme,
                    );
                } else if let Some(fitted) = image_cache.fitted_cell_size(
                    &item.file_id,
                    img_area.width,
                    img_area.height,
                    image_config.font_size,
                ) {
                    let draw_x = img_area
                        .x
                        .saturating_add(img_area.width.saturating_sub(fitted.width) / 2);
                    let draw_y = img_area
                        .y
                        .saturating_add(img_area.height.saturating_sub(fitted.height) / 2);
                    let draw_rect = Rect::new(draw_x, draw_y, fitted.width, fitted.height);

                    if protocol == ImageProtocol::Dither {
                        if let Some(decoded) = image_cache.get_decoded(&item.file_id) {
                            dither::render_bayer_braille_image(frame, draw_rect, &decoded, theme);
                            out.excluded_rects.push(draw_rect);
                        }
                    } else if let Some(sliced) = image_cache.get_or_encode_sliced(
                        &item.file_id,
                        protocol,
                        fitted,
                        image_config.font_size,
                        image_config.caps.is_tmux,
                    ) {
                        render_sliced_image(frame, draw_rect, sliced, 0, 0);
                        out.excluded_rects.push(draw_rect);
                    }
                }
            }
        }
    }

    render_lightbox_footer(frame, footer_area, total, theme, &mut out);
    out
}

fn render_centered_lightbox_msg(frame: &mut Frame<'_>, area: Rect, msg: &str, theme: Theme) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let clipped = truncate_chars(msg, usize::from(area.width));
    let pad_x = usize::from(area.width).saturating_sub(clipped.chars().count()) / 2;
    let mid_y = area.y.saturating_add(area.height / 2);
    let line = Line::from(vec![
        Span::styled(" ".repeat(pad_x), theme.modal_surface()),
        Span::styled(clipped, theme.on_modal_bg(theme.dim())),
    ])
    .style(theme.modal_surface());
    frame.render_widget(
        Paragraph::new(line).style(theme.modal_surface()),
        Rect::new(area.x, mid_y, area.width, 1),
    );
}

fn render_lightbox_footer(
    frame: &mut Frame<'_>,
    area: Rect,
    total: usize,
    theme: Theme,
    out: &mut ModalRenderOutput,
) {
    let surface = theme.modal_surface();
    let w = usize::from(area.width);
    if w < 6 {
        return;
    }

    if total > 1 && w >= 20 {
        let prev_label = " < Prev ";
        let next_label = " Next > ";
        let prev_w = prev_label.chars().count();
        let next_w = next_label.chars().count();
        let mid_budget = w.saturating_sub(prev_w + next_w);
        let hint = if mid_budget >= 36 {
            "[←/→ prev/next · o open · Esc close]"
        } else if mid_budget >= 20 {
            "[←/→ · o · Esc]"
        } else {
            ""
        };
        let hint_len = hint.chars().count();
        let left_gap = mid_budget.saturating_sub(hint_len) / 2;
        let right_gap = mid_budget.saturating_sub(hint_len + left_gap);

        let btn_style = theme
            .on_modal_bg(theme.accent_style())
            .add_modifier(Modifier::BOLD);
        let line = Line::from(vec![
            Span::styled(prev_label, btn_style),
            Span::styled(" ".repeat(left_gap), surface),
            Span::styled(hint, theme.on_modal_bg(theme.dim())),
            Span::styled(" ".repeat(right_gap), surface),
            Span::styled(next_label, btn_style),
        ])
        .style(surface);
        frame.render_widget(Paragraph::new(line).style(surface), area);

        let prev_u16 = u16::try_from(prev_w).unwrap_or(0);
        let next_u16 = u16::try_from(next_w).unwrap_or(0);
        out.lightbox_prev = Rect::new(area.x, area.y, prev_u16, 1);
        out.lightbox_next = Rect::new(
            area.x.saturating_add(area.width.saturating_sub(next_u16)),
            area.y,
            next_u16,
            1,
        );
    } else {
        let hint = if w >= 36 && total > 1 {
            "[←/→ prev/next · o open · Esc close]"
        } else if w >= 22 {
            "[o open · Esc close]"
        } else {
            "[Esc close]"
        };
        let pad = w.saturating_sub(hint.chars().count()) / 2;
        let line = Line::from(vec![
            Span::styled(" ".repeat(pad), surface),
            Span::styled(hint, theme.on_modal_bg(theme.dim())),
        ])
        .style(surface);
        frame.render_widget(Paragraph::new(line).style(surface), area);
    }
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
