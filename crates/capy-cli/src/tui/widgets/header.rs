//! Single-line thread header: title/ID, status dot, model, credits, subagents, badges.

use capy_api::models::ThreadStatus;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::output::format_credits;
use crate::term::sanitize::sanitize_single_line;
use crate::tui::state::{AttachState, StreamHealth, short_id};
use crate::tui::theme::{Theme, captain_avatar_badge, captain_avatar_rgb};
use crate::tui::widgets::NARROW_BREAKPOINT;

pub fn render(frame: &mut Frame<'_>, area: Rect, state: &AttachState, theme: Theme) {
    let narrow = area.width < NARROW_BREAKPOINT;
    let captain_tint = state
        .captain_badge
        .as_ref()
        .and_then(|(_, av)| captain_avatar_rgb(av.as_ref()));
    let header_theme = theme.with_captain_tint(captain_tint);

    let (dot, mut dot_style, title_text, credits_val) = if let Some(thread) = &state.thread {
        let (dot, style) = header_theme.thread_status_dot(&thread.status, thread.needs_you);
        let title = thread
            .title
            .as_deref()
            .map(sanitize_single_line)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| short_id(&thread.id));
        (dot, style, title, Some(thread.usage.total_credits))
    } else {
        let (dot, style) = header_theme.thread_status_dot(&ThreadStatus::Idle, false);
        (dot, style, short_id(&state.thread_id), None)
    };

    if captain_tint.is_some()
        && let Some(thread) = &state.thread
        && !thread.needs_you
        && matches!(thread.status, ThreadStatus::Working | ThreadStatus::Waiting)
    {
        dot_style = header_theme.effective_accent_style();
    }

    let mut spans = vec![Span::raw(" ")];
    if let Some((cap_name, cap_avatar)) = &state.captain_badge {
        let (badge, badge_style) =
            captain_avatar_badge(cap_name, cap_avatar.as_ref(), header_theme);
        spans.push(Span::styled(badge, badge_style));
        spans.push(Span::raw(" "));
    }
    spans.push(Span::styled(dot, dot_style));
    spans.push(Span::raw(" "));
    spans.push(Span::styled(
        truncate_chars(&title_text, if narrow { 22 } else { 42 }),
        theme.text().add_modifier(Modifier::BOLD),
    ));

    if let Some(sa) = state.focused_subagent() {
        spans.push(Span::styled(
            format!(" [subagent {}]", sanitize_single_line(&sa.subagent_path)),
            theme.accent_style(),
        ));
    }

    if !narrow && let Some(model) = state.active_model_label() {
        let short_model = model.rsplit('/').next().unwrap_or(model);
        spans.push(Span::styled(" · ", theme.dim()));
        spans.push(Span::styled(sanitize_single_line(short_model), theme.dim()));
    }

    if let Some(credits) = credits_val {
        spans.push(Span::styled(" · ", theme.dim()));
        spans.push(Span::styled(
            format!("{} credits", format_credits(credits)),
            theme.dim(),
        ));
    }

    if !state.subagents.is_empty() {
        spans.push(Span::styled(" · ", theme.dim()));
        let label = if narrow {
            format!("{} sa", state.subagents.len())
        } else {
            format!("{} subagents", state.subagents.len())
        };
        spans.push(Span::styled(label, theme.dim()));
    }

    if !state.follow {
        spans.push(Span::raw(" "));
        spans.push(Span::styled("[↓ Follow]", theme.accent_style()));
    }

    if !state.mouse_captured {
        spans.push(Span::raw(" "));
        spans.push(Span::styled("[Copy]", theme.warning()));
    }

    match &state.stream_health {
        StreamHealth::PollingFallback { .. } => {
            spans.push(Span::raw(" "));
            spans.push(Span::styled("[poll]", theme.warning()));
        }
        StreamHealth::Reconnecting { .. } => {
            spans.push(Span::raw(" "));
            spans.push(Span::styled("[reconnecting]", theme.dim()));
        }
        StreamHealth::Connecting | StreamHealth::Live => {}
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

pub(crate) fn truncate_chars(input: &str, max_chars: usize) -> String {
    let count = input.chars().count();
    if count <= max_chars {
        return input.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = input.chars().take(keep).collect();
    out.push('…');
    out
}
