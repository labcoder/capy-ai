//! Rounded-pill multiline `ratatui-textarea` composer with delivery badge, model, and attach chips.

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};

use crate::output::format_bytes;
use crate::term::sanitize::sanitize_single_line;
use crate::tui::keymap::Focus;
use crate::tui::state::{AttachChipStatus, AttachState, delivery_label};
use crate::tui::theme::Theme;
use crate::tui::widgets::NARROW_BREAKPOINT;
use crate::tui::widgets::transcript::chat_content_rect;

pub fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &AttachState,
    theme: Theme,
    reduced_motion: bool,
) {
    render_with_focus(
        frame,
        area,
        state,
        theme,
        reduced_motion,
        state.focus == Focus::Composer,
    );
}

pub(crate) fn render_with_focus(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &AttachState,
    theme: Theme,
    reduced_motion: bool,
    focused: bool,
) {
    let aligned = chat_content_rect(area, state.density);
    if aligned.width < 6 || aligned.height < 3 {
        return;
    }

    let (chip_area, box_area) = if state.pending_chips.is_empty() {
        (None, aligned)
    } else {
        let split = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Min(3)])
            .split(aligned);
        (Some(split[0]), split[1])
    };

    if let Some(c_area) = chip_area {
        render_chips(frame, c_area, state, theme, reduced_motion);
    }

    let delivery = delivery_label(&state.delivery);
    let model_suffix = state
        .active_model_label()
        .map(|m| {
            format!(
                " · {}",
                sanitize_single_line(m.rsplit('/').next().unwrap_or(m))
            )
        })
        .unwrap_or_default();
    let sending_suffix = if state.sending { " · sending…" } else { "" };

    let title = if box_area.width < NARROW_BREAKPOINT {
        format!(" [{delivery}]{sending_suffix} ")
    } else {
        format!(" [{delivery}]{model_suffix}{sending_suffix} ")
    };

    let border_style = theme.border(focused);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(border_style)
        .title(Span::styled(
            title,
            if focused {
                theme.accent_style()
            } else {
                theme.dim()
            },
        ));

    let raw_inner = block.inner(box_area);
    frame.render_widget(block, box_area);

    if raw_inner.width == 0 || raw_inner.height == 0 {
        return;
    }

    let inner = if raw_inner.width >= 10 {
        Rect::new(
            raw_inner.x.saturating_add(1),
            raw_inner.y,
            raw_inner.width.saturating_sub(2),
            raw_inner.height,
        )
    } else {
        raw_inner
    };

    let is_empty = state.composer.lines().len() == 1 && state.composer.lines()[0].is_empty();
    if is_empty && !focused {
        let placeholder = if inner.width < 46 {
            "Press i to message Capy…"
        } else {
            "Press i or Tab to message Capy… (Enter send · ^J or \\+Enter newline)"
        };
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(placeholder, theme.dim()))),
            inner,
        );
    } else {
        frame.render_widget(&state.composer, inner);
    }
}

fn render_chips(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &AttachState,
    theme: Theme,
    reduced_motion: bool,
) {
    let mut spans = vec![Span::raw(" ")];
    for (idx, chip) in state.pending_chips.iter().enumerate() {
        if idx > 0 {
            spans.push(Span::raw("  "));
        }
        let name = chip
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .map_or_else(|| chip.path.display().to_string(), sanitize_single_line);
        #[allow(clippy::cast_precision_loss)]
        let size = format_bytes(chip.size_bytes as f64);

        match &chip.status {
            AttachChipStatus::Unconfirmed => {
                spans.push(Span::styled(
                    format!("📎 {name} ({size}) [Enter confirm · Esc paste text]"),
                    theme.warning(),
                ));
            }
            AttachChipStatus::Uploading => {
                let glyph = if reduced_motion { "·" } else { "⠋" };
                spans.push(Span::styled(
                    format!("{glyph} 📎 {name} uploading…"),
                    theme.accent_style(),
                ));
            }
            AttachChipStatus::Uploaded(_) => {
                spans.push(Span::styled(format!("✓ 📎 {name}"), theme.success()));
            }
            AttachChipStatus::Failed(err) => {
                spans.push(Span::styled(
                    format!("✗ 📎 {name}: {}", sanitize_single_line(err)),
                    theme.error(),
                ));
            }
        }
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}
