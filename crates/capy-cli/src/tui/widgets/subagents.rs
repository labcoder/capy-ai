//! Borderless collapsible subagent drawer listing root thread + child subagents.

use capy_api::models::ThreadStatus;
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::term::sanitize::sanitize_single_line;
use crate::tui::keymap::Focus;
use crate::tui::state::{AttachState, short_id, subagent_status_label};
use crate::tui::theme::Theme;

pub fn render(frame: &mut Frame<'_>, area: Rect, state: &AttachState, theme: Theme) {
    render_with_focus(frame, area, state, theme, state.focus == Focus::Subagents);
}

pub(crate) fn render_with_focus(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &AttachState,
    theme: Theme,
    focused: bool,
) {
    if area.width < 4 || area.height < 2 {
        return;
    }

    let pad_x = u16::from(area.width >= 16);
    let padded = Rect::new(
        area.x.saturating_add(pad_x),
        area.y,
        area.width.saturating_sub(pad_x.saturating_mul(2)),
        area.height,
    );
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(padded);

    let title_style = if focused {
        theme.accent_style().add_modifier(Modifier::BOLD)
    } else {
        theme.subtle_text().add_modifier(Modifier::BOLD)
    };
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!("Subagents ({})", state.subagents.len()),
            title_style,
        ))),
        chunks[0],
    );

    let inner = chunks[1];
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let mut lines = Vec::with_capacity(state.subagents.len() + 1);

    // Row 0: Root thread.
    let (root_dot, root_dot_style) = match &state.thread {
        Some(t) => theme.thread_status_dot(&t.status, t.needs_you),
        None => theme.thread_status_dot(&ThreadStatus::Idle, false),
    };
    let root_active = state.focused_subagent_id.is_none();
    let root_marker = if root_active { "▶ " } else { "  " };
    let root_line = Line::from(vec![
        Span::styled(root_marker, theme.accent_style()),
        Span::styled(root_dot, root_dot_style),
        Span::raw(" Root thread"),
    ]);
    lines.push(apply_selection(
        root_line,
        state.subagent_cursor == 0 && focused,
        theme,
    ));

    // Rows 1..=N: Subagents.
    for (idx, sa) in state.subagents.iter().enumerate() {
        let row_idx = idx + 1;
        let active = state.focused_subagent_id.as_deref() == Some(sa.id.as_str());
        let marker = if active { "▶ " } else { "  " };
        let (dot, dot_style) = theme.subagent_status_dot(&sa.status);
        let path = sanitize_single_line(&sa.subagent_path);
        let label = sa
            .title
            .as_deref()
            .map(sanitize_single_line)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| short_id(&sa.id));
        let status = subagent_status_label(&sa.status).to_owned();

        let line = Line::from(vec![
            Span::styled(marker, theme.accent_style()),
            Span::styled(dot, dot_style),
            Span::raw(format!(" {path} {label} ")),
            Span::styled(status, theme.dim()),
        ]);
        lines.push(apply_selection(
            line,
            state.subagent_cursor == row_idx && focused,
            theme,
        ));
    }

    let visible_height = usize::from(inner.height);
    let scroll_top = if state.subagent_cursor >= visible_height {
        state.subagent_cursor + 1 - visible_height
    } else {
        0
    };
    let slice = &lines[scroll_top.min(lines.len())..];
    frame.render_widget(Paragraph::new(slice.to_vec()), inner);
}

fn apply_selection(line: Line<'static>, selected: bool, theme: Theme) -> Line<'static> {
    if selected {
        line.style(theme.selected_row())
    } else {
        line
    }
}
