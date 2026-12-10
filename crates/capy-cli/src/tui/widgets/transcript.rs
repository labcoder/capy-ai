//! Scrollable Markdown transcript, streaming blockquote rail, tool pills, and honest ask banner.

use capy_api::models::{Message, MessageSource, Thread, ThreadAsk, ThreadAskKind};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect, Size};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};
use tui_markdown::{Options, from_str_with_options};

use crate::output::format_bytes;
use crate::term::osc8::LinkSpan;
use crate::term::sanitize::{sanitize_single_line, validate_http_url};
use crate::tui::images::{
    ImageLoadRequest, ImageMode, ImageProtocol, ImageStatus, MAX_IMAGE_ROWS,
    MIN_PREVIEW_INNER_COLS, is_supported_image_attachment, render_sliced_image,
    select_image_protocol,
};
use crate::tui::keymap::Focus;
use crate::tui::state::{AskReplyState, AttachState};
use crate::tui::theme::Theme;

const BRAILLE_SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub struct TranscriptRenderOutput {
    pub streaming_rail: Option<Rect>,
    pub links: Vec<LinkSpan>,
    pub excluded_rects: Vec<Rect>,
    pub image_requests: Vec<ImageLoadRequest>,
    pub viewport_height: u16,
    pub max_scroll: u16,
}

struct RenderedRow {
    line: Line<'static>,
    is_streaming_rail: bool,
}

struct ImagePlacement {
    file_id: String,
    row_start: usize,
    size: Size,
    x_offset: u16,
}

struct AttachmentRow {
    file_id: String,
    size_bytes: f64,
    row_idx: usize,
}

struct BuiltTranscript {
    rows: Vec<RenderedRow>,
    placements: Vec<ImagePlacement>,
    attachment_rows: Vec<AttachmentRow>,
}

#[allow(clippy::too_many_arguments)]
pub fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &mut AttachState,
    theme: Theme,
    reduced_motion: bool,
    viewport_cols: u16,
    occluding_rect: Option<Rect>,
) -> TranscriptRenderOutput {
    let focused = state.focus == Focus::Transcript;
    render_with_focus(
        frame,
        area,
        state,
        theme,
        reduced_motion,
        focused,
        viewport_cols,
        occluding_rect,
    )
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(crate) fn render_with_focus(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &mut AttachState,
    theme: Theme,
    reduced_motion: bool,
    focused: bool,
    viewport_cols: u16,
    occluding_rect: Option<Rect>,
) -> TranscriptRenderOutput {
    let mut links = Vec::new();
    let show_banner = should_show_ask_banner(state);

    let (banner_area, list_area) = if show_banner && area.height >= 6 {
        let split = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(3)])
            .split(area);
        (Some(split[0]), split[1])
    } else {
        (None, area)
    };

    if let Some(b_area) = banner_area {
        render_ask_banner(frame, b_area, state, theme, &mut links);
    }

    let title = match state.focused_subagent() {
        Some(sa) => format!(" Subagent {} ", sanitize_single_line(&sa.subagent_path)),
        None => " Transcript ".to_owned(),
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme.border(focused))
        .title(Span::styled(title, theme.border(focused)));

    let inner = block.inner(list_area);
    frame.render_widget(block, list_area);

    if inner.width == 0 || inner.height == 0 {
        return TranscriptRenderOutput {
            streaming_rail: None,
            links,
            excluded_rects: Vec::new(),
            image_requests: Vec::new(),
            viewport_height: 0,
            max_scroll: 0,
        };
    }

    let protocol = select_image_protocol(
        state.image_mode,
        state.image_config.caps,
        state.image_config.osc_policy,
        viewport_cols,
    );
    let can_preview_images =
        protocol != ImageProtocol::Off && inner.width >= MIN_PREVIEW_INNER_COLS;

    let built = build_transcript_rows(
        state,
        theme,
        inner.width,
        reduced_motion,
        can_preview_images,
    );
    let total_lines = u16::try_from(built.rows.len()).unwrap_or(u16::MAX);
    let max_scroll = total_lines.saturating_sub(inner.height);
    let clamped_offset = if state.follow {
        0
    } else {
        state.scroll_offset.min(max_scroll)
    };
    let start_idx = usize::from(max_scroll.saturating_sub(clamped_offset));
    let end_idx = (start_idx + usize::from(inner.height)).min(built.rows.len());

    let mut visible_lines = Vec::with_capacity(end_idx.saturating_sub(start_idx));
    let mut rail_first_y: Option<u16> = None;
    let mut rail_last_y: Option<u16> = None;

    for (row_offset, row) in built.rows[start_idx..end_idx].iter().enumerate() {
        let screen_y = inner
            .y
            .saturating_add(u16::try_from(row_offset).unwrap_or(0));
        if row.is_streaming_rail {
            rail_first_y.get_or_insert(screen_y);
            rail_last_y = Some(screen_y);
        }
        extract_line_links(&row.line, inner.x, screen_y, inner.width, &mut links);
        visible_lines.push(row.line.clone());
    }

    frame.render_widget(Paragraph::new(visible_lines), inner);

    let excluded_rects = if can_preview_images {
        render_visible_images(
            frame,
            inner,
            state,
            &built.placements,
            start_idx,
            end_idx,
            protocol,
            occluding_rect,
        )
    } else {
        Vec::new()
    };

    let image_requests =
        collect_visible_image_requests(state, &built.attachment_rows, start_idx, end_idx, protocol);

    let streaming_rail = match (rail_first_y, rail_last_y) {
        (Some(top), Some(bottom)) => Some(Rect::new(
            inner.x,
            top,
            1,
            bottom.saturating_sub(top).saturating_add(1),
        )),
        _ => None,
    };

    TranscriptRenderOutput {
        streaming_rail,
        links,
        excluded_rects,
        image_requests,
        viewport_height: inner.height,
        max_scroll,
    }
}

#[allow(clippy::too_many_arguments)]
fn render_visible_images(
    frame: &mut Frame<'_>,
    inner: Rect,
    state: &mut AttachState,
    placements: &[ImagePlacement],
    start_idx: usize,
    end_idx: usize,
    protocol: ImageProtocol,
    occluding_rect: Option<Rect>,
) -> Vec<Rect> {
    let mut excluded_rects = Vec::new();
    let font_size = state.image_config.font_size;
    let is_tmux = state.image_config.caps.is_tmux;

    for placement in placements {
        let row_end = placement
            .row_start
            .saturating_add(usize::from(placement.size.height));
        if row_end <= start_idx || placement.row_start >= end_idx {
            continue;
        }
        let vis_top = placement.row_start.max(start_idx);
        let vis_bot = row_end.min(end_idx);
        let vis_h = u16::try_from(vis_bot.saturating_sub(vis_top)).unwrap_or(0);
        let vis_w = placement
            .size
            .width
            .min(inner.width.saturating_sub(placement.x_offset));
        if vis_h == 0 || vis_w == 0 {
            continue;
        }
        let screen_y = inner
            .y
            .saturating_add(u16::try_from(vis_top.saturating_sub(start_idx)).unwrap_or(0));
        let screen_x = inner.x.saturating_add(placement.x_offset);
        let img_rect = Rect::new(screen_x, screen_y, vis_w, vis_h);

        // Hide overlapping previews cleanly when a modal/overlay intersects them so
        // Clear/overlay drawing never corrupts Kitty U=1 placeholder cells.
        if occluding_rect.is_some_and(|modal| modal.intersects(img_rect)) {
            continue;
        }

        let rel_y = i16::try_from(
            isize::try_from(placement.row_start).unwrap_or(isize::MAX)
                - isize::try_from(start_idx).unwrap_or(0),
        )
        .unwrap_or(0);
        if let Some(sliced) = state.image_cache.get_or_encode_sliced(
            &placement.file_id,
            protocol,
            placement.size,
            font_size,
            is_tmux,
        ) {
            render_sliced_image(frame, inner, sliced, placement.x_offset, rel_y);
            excluded_rects.push(img_rect);
        }
    }

    excluded_rects
}

fn collect_visible_image_requests(
    state: &AttachState,
    attachment_rows: &[AttachmentRow],
    start_idx: usize,
    end_idx: usize,
    protocol: ImageProtocol,
) -> Vec<ImageLoadRequest> {
    let mut requests = Vec::new();
    if protocol == ImageProtocol::Off {
        return requests;
    }
    for att_row in attachment_rows {
        if att_row.row_idx >= start_idx
            && att_row.row_idx < end_idx
            && matches!(
                state.image_cache.status(&att_row.file_id),
                ImageStatus::Idle
            )
            && !requests
                .iter()
                .any(|req: &ImageLoadRequest| req.file_id == att_row.file_id)
        {
            requests.push(ImageLoadRequest {
                file_id: att_row.file_id.clone(),
                size_bytes: att_row.size_bytes,
            });
        }
    }
    requests
}

fn should_show_ask_banner(state: &AttachState) -> bool {
    state.ask_reply_state == AskReplyState::RefreshingAfterReply
        || state.thread.as_ref().is_some_and(|t| t.needs_you)
}

fn render_ask_banner(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &AttachState,
    theme: Theme,
    links: &mut Vec<LinkSpan>,
) {
    if state.ask_reply_state == AskReplyState::RefreshingAfterReply {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(theme.accent_style())
            .title(Span::styled(" Needs You ", theme.accent_style()));
        let line = Line::from(vec![
            Span::styled("● ", theme.accent_style()),
            Span::styled("Reply sent — refreshing…", theme.text()),
        ]);
        frame.render_widget(Paragraph::new(line).block(block), area);
        return;
    }

    let Some(thread) = state.thread.as_ref() else {
        return;
    };
    let (badge, style, is_conversation, body) = describe_ask(thread, theme);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(style)
        .title(Span::styled(format!(" {badge} "), style));

    let inner = block.inner(area);
    let mut spans = vec![Span::styled(body, theme.text())];

    if is_conversation {
        spans.push(Span::styled("  [i to reply]", theme.dim()));
    } else {
        let open_label = "Open in capy.ai [o]";
        spans.push(Span::raw("  "));
        let prefix_width: usize = spans.iter().map(|s| s.content.chars().count()).sum();
        spans.push(Span::styled(open_label, theme.link()));

        if inner.width > 0
            && inner.height > 0
            && let Ok(prefix_u16) = u16::try_from(prefix_width)
            && prefix_u16 < inner.width
        {
            let link_x = inner.x.saturating_add(prefix_u16);
            let avail = inner.width.saturating_sub(prefix_u16);
            let link_w = u16::try_from(open_label.chars().count())
                .unwrap_or(0)
                .min(avail);
            if link_w > 0
                && let Ok(span) = LinkSpan::new(link_x, inner.y, link_w, &state.thread_web_url())
            {
                links.push(span.with_id("ask-open"));
            }
        }
    }

    frame.render_widget(Paragraph::new(Line::from(spans)).block(block), area);
}

pub(crate) fn describe_ask(
    thread: &Thread,
    theme: Theme,
) -> (String, ratatui::style::Style, bool, String) {
    describe_ask_opt(thread.ask.as_ref(), theme)
}

pub(crate) fn describe_ask_opt(
    ask: Option<&ThreadAsk>,
    theme: Theme,
) -> (String, ratatui::style::Style, bool, String) {
    let Some(ask) = ask else {
        return (
            "Needs You".to_owned(),
            theme.warning(),
            false,
            "Waiting for your input".to_owned(),
        );
    };

    let (badge, is_conversation, fallback) = match &ask.kind {
        ThreadAskKind::Conversation => (
            "Needs Reply".to_owned(),
            true,
            "Waiting for your reply in composer".to_owned(),
        ),
        ThreadAskKind::Environment => (
            "Env Gate".to_owned(),
            false,
            "Environment variables required".to_owned(),
        ),
        ThreadAskKind::Mcp => (
            "MCP Gate".to_owned(),
            false,
            "MCP integration approval required".to_owned(),
        ),
        ThreadAskKind::Credits => (
            "Credits Gate".to_owned(),
            false,
            "Credits required to continue".to_owned(),
        ),
        ThreadAskKind::Desktop => (
            "Desktop Gate".to_owned(),
            false,
            "Desktop action required".to_owned(),
        ),
        ThreadAskKind::Feedback => (
            "Feedback Gate".to_owned(),
            false,
            "Feedback review required".to_owned(),
        ),
        ThreadAskKind::Terminal => (
            "Terminal Gate".to_owned(),
            false,
            "Interactive terminal action required".to_owned(),
        ),
        ThreadAskKind::Unknown(other) => (
            format!("Gate ({})", sanitize_single_line(other)),
            false,
            "External approval required".to_owned(),
        ),
    };

    let text = ask
        .text
        .as_deref()
        .map(sanitize_single_line)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback);

    (badge, theme.ask_style(&ask.kind), is_conversation, text)
}

fn build_transcript_rows(
    state: &AttachState,
    theme: Theme,
    width: u16,
    reduced_motion: bool,
    can_preview_images: bool,
) -> BuiltTranscript {
    let reducer = state.active_reducer();
    let mut rows = Vec::new();
    let mut placements = Vec::new();
    let mut attachment_rows = Vec::new();
    let max_cols = usize::from(width.max(8));

    if reducer.messages().is_empty()
        && reducer.assistant_previews().is_empty()
        && reducer.tool_call_previews().is_empty()
    {
        rows.push(RenderedRow {
            line: Line::from(Span::styled("No messages yet.", theme.dim())),
            is_streaming_rail: false,
        });
        return BuiltTranscript {
            rows,
            placements,
            attachment_rows,
        };
    }

    for msg in reducer.messages() {
        append_committed_message(
            &mut rows,
            &mut placements,
            &mut attachment_rows,
            msg,
            state,
            theme,
            width,
            max_cols,
            can_preview_images,
        );
    }

    let spinner = if reduced_motion {
        "·"
    } else {
        BRAILLE_SPINNER[state.spinner_tick % BRAILLE_SPINNER.len()]
    };

    for tc in reducer.tool_call_previews() {
        let name = sanitize_single_line(&tc.name);
        let summary = sanitize_single_line(&tc.text);
        let text = if summary.is_empty() {
            format!("{spinner} {name}")
        } else {
            format!(
                "{spinner} {name} · {}",
                clip(&summary, max_cols.saturating_sub(name.len() + 6))
            )
        };
        rows.push(RenderedRow {
            line: Line::from(Span::styled(text, theme.accent_style())),
            is_streaming_rail: false,
        });
    }

    for preview in reducer.assistant_previews() {
        rows.push(RenderedRow {
            line: Line::from(vec![
                Span::styled("▍ ", theme.streaming_rail()),
                Span::styled("capy", theme.accent_style().add_modifier(Modifier::BOLD)),
                Span::styled(" streaming", theme.dim()),
            ]),
            is_streaming_rail: true,
        });
        append_markdown_with_rail(
            &mut rows,
            &preview.text,
            "▍ ",
            theme.streaming_rail(),
            true,
            theme,
            width,
        );
    }

    BuiltTranscript {
        rows,
        placements,
        attachment_rows,
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn append_committed_message(
    rows: &mut Vec<RenderedRow>,
    placements: &mut Vec<ImagePlacement>,
    attachment_rows: &mut Vec<AttachmentRow>,
    msg: &Message,
    state: &AttachState,
    theme: Theme,
    width: u16,
    max_cols: usize,
    can_preview_images: bool,
) {
    match &msg.source {
        MessageSource::User => {
            let author = msg
                .author_name
                .as_deref()
                .map(sanitize_single_line)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "you".to_owned());
            rows.push(RenderedRow {
                line: Line::from(Span::styled(
                    author,
                    theme.text().add_modifier(Modifier::BOLD),
                )),
                is_streaming_rail: false,
            });
            append_plain_wrapped(
                &mut *rows,
                &msg.text,
                "  ",
                theme.dim(),
                theme.text(),
                max_cols,
            );
            append_attachments(
                rows,
                placements,
                attachment_rows,
                msg,
                state,
                theme,
                width,
                max_cols,
                can_preview_images,
            );
            rows.push(blank_row());
        }
        MessageSource::Assistant => {
            rows.push(RenderedRow {
                line: Line::from(vec![
                    Span::styled("│ ", theme.dim()),
                    Span::styled("capy", theme.text().add_modifier(Modifier::BOLD)),
                ]),
                is_streaming_rail: false,
            });
            append_markdown_with_rail(rows, &msg.text, "│ ", theme.dim(), false, theme, width);
            append_attachments(
                rows,
                placements,
                attachment_rows,
                msg,
                state,
                theme,
                width,
                max_cols,
                can_preview_images,
            );
            rows.push(blank_row());
        }
        MessageSource::Tool => {
            let tool_name = msg
                .tool
                .as_deref()
                .map(sanitize_single_line)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "tool".to_owned());
            let summary = sanitize_single_line(&msg.text);
            let pill = if summary.is_empty() {
                format!("✓ {tool_name}")
            } else {
                format!(
                    "✓ {tool_name} · {}",
                    clip(&summary, max_cols.saturating_sub(tool_name.len() + 6))
                )
            };
            rows.push(RenderedRow {
                line: Line::from(Span::styled(pill, theme.dim())),
                is_streaming_rail: false,
            });
            if state.expand_tools && !msg.text.trim().is_empty() {
                append_plain_wrapped(rows, &msg.text, "  │ ", theme.dim(), theme.dim(), max_cols);
            }
            append_attachments(
                rows,
                placements,
                attachment_rows,
                msg,
                state,
                theme,
                width,
                max_cols,
                can_preview_images,
            );
        }
        MessageSource::Unknown(kind) => {
            let label = sanitize_single_line(kind);
            rows.push(RenderedRow {
                line: Line::from(Span::styled(format!("[{label}]"), theme.dim())),
                is_streaming_rail: false,
            });
            append_plain_wrapped(rows, &msg.text, "  ", theme.dim(), theme.text(), max_cols);
            append_attachments(
                rows,
                placements,
                attachment_rows,
                msg,
                state,
                theme,
                width,
                max_cols,
                can_preview_images,
            );
            rows.push(blank_row());
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn append_attachments(
    rows: &mut Vec<RenderedRow>,
    placements: &mut Vec<ImagePlacement>,
    attachment_rows: &mut Vec<AttachmentRow>,
    msg: &Message,
    state: &AttachState,
    theme: Theme,
    inner_width: u16,
    max_cols: usize,
    can_preview_images: bool,
) {
    for att in &msg.attachments {
        let name = sanitize_single_line(&att.file.name);
        let mime = sanitize_single_line(&att.file.media_type);
        let size = format_bytes(att.file.size_bytes);
        let is_img = is_supported_image_attachment(&att.file);

        if !is_img {
            let card = format!("  📎 {name} ({size}, {mime})");
            rows.push(RenderedRow {
                line: Line::from(Span::styled(clip(&card, max_cols), theme.dim())),
                is_streaming_rail: false,
            });
            continue;
        }

        let card_row_idx = rows.len();
        let status = state.image_cache.status(&att.file.file_id);
        let suffix = match status {
            ImageStatus::Idle => {
                attachment_rows.push(AttachmentRow {
                    file_id: att.file.file_id.clone(),
                    size_bytes: att.file.size_bytes,
                    row_idx: card_row_idx,
                });
                if state.image_mode == ImageMode::Off {
                    " [images: off]".to_owned()
                } else {
                    String::new()
                }
            }
            ImageStatus::Loading => " · loading preview…".to_owned(),
            ImageStatus::TooLarge => " · preview skipped (>10 MiB)".to_owned(),
            ImageStatus::Failed(reason) => {
                format!(" · preview unavailable: {}", sanitize_single_line(reason))
            }
            ImageStatus::Ready { .. } => {
                if state.image_mode == ImageMode::Off {
                    " [images: off]".to_owned()
                } else {
                    String::new()
                }
            }
        };

        let card = format!("  📎 {name} ({size}, {mime}){suffix}");
        rows.push(RenderedRow {
            line: Line::from(Span::styled(clip(&card, max_cols), theme.dim())),
            is_streaming_rail: false,
        });

        if can_preview_images
            && matches!(status, ImageStatus::Ready { .. })
            && let Some(img_size) = state.image_cache.preview_cell_size(
                &att.file.file_id,
                inner_width.saturating_sub(2),
                MAX_IMAGE_ROWS,
                state.image_config.font_size,
            )
        {
            let row_start = rows.len();
            for _ in 0..img_size.height {
                rows.push(blank_row());
            }
            placements.push(ImagePlacement {
                file_id: att.file.file_id.clone(),
                row_start,
                size: img_size,
                x_offset: 2,
            });
        }
    }
}

fn append_markdown_with_rail(
    rows: &mut Vec<RenderedRow>,
    raw: &str,
    rail: &'static str,
    rail_style: ratatui::style::Style,
    is_streaming_rail: bool,
    theme: Theme,
    width: u16,
) {
    let clean = sanitize_multiline(raw);
    let content_width = width.saturating_sub(2).max(8);
    let opts = Options::new(theme.markdown_style_sheet()).table_width(content_width);
    let md_text = from_str_with_options(&clean, &opts);

    let max_content = usize::from(content_width);
    if md_text.lines.is_empty() {
        rows.push(RenderedRow {
            line: Line::from(Span::styled(rail, rail_style)),
            is_streaming_rail,
        });
        return;
    }

    for line in md_text.lines {
        let wrapped = wrap_styled_line(&line, max_content);
        for chunk in wrapped {
            let mut spans = Vec::with_capacity(chunk.spans.len() + 1);
            spans.push(Span::styled(rail, rail_style));
            spans.extend(chunk.spans);
            rows.push(RenderedRow {
                line: Line::from(spans),
                is_streaming_rail,
            });
        }
    }
}

fn append_plain_wrapped(
    rows: &mut Vec<RenderedRow>,
    raw: &str,
    prefix: &'static str,
    prefix_style: ratatui::style::Style,
    body_style: ratatui::style::Style,
    max_cols: usize,
) {
    let clean = sanitize_multiline(raw);
    let content_cols = max_cols.saturating_sub(prefix.chars().count()).max(8);
    for raw_line in clean.split('\n') {
        if raw_line.is_empty() {
            rows.push(RenderedRow {
                line: Line::from(Span::styled(prefix, prefix_style)),
                is_streaming_rail: false,
            });
            continue;
        }
        for chunk in wrap_str(raw_line, content_cols) {
            rows.push(RenderedRow {
                line: Line::from(vec![
                    Span::styled(prefix, prefix_style),
                    Span::styled(chunk, body_style),
                ]),
                is_streaming_rail: false,
            });
        }
    }
}

fn wrap_styled_line(line: &Line<'_>, max_cols: usize) -> Vec<Line<'static>> {
    if line.spans.is_empty() {
        return vec![Line::default()];
    }
    let mut out = Vec::new();
    let mut current: Vec<Span<'static>> = Vec::new();
    let mut col = 0usize;

    for span in &line.spans {
        let style = span.style;
        let mut buf = String::new();
        for ch in span.content.chars() {
            if col >= max_cols {
                if !buf.is_empty() {
                    current.push(Span::styled(std::mem::take(&mut buf), style));
                }
                out.push(Line::from(std::mem::take(&mut current)));
                col = 0;
            }
            buf.push(ch);
            col += 1;
        }
        if !buf.is_empty() {
            current.push(Span::styled(buf, style));
        }
    }

    if !current.is_empty() || out.is_empty() {
        out.push(Line::from(current));
    }
    out
}

fn wrap_str(text: &str, max_cols: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut count = 0usize;
    for ch in text.chars() {
        if count >= max_cols {
            out.push(std::mem::take(&mut current));
            count = 0;
        }
        current.push(ch);
        count += 1;
    }
    if !current.is_empty() || out.is_empty() {
        out.push(current);
    }
    out
}

/// Renders sanitized Markdown into wrapped styled lines for drawers and inspectors.
pub(crate) fn render_markdown_lines(raw: &str, theme: Theme, width: u16) -> Vec<Line<'static>> {
    let clean = sanitize_multiline(raw);
    let content_width = width.max(8);
    let opts = Options::new(theme.markdown_style_sheet()).table_width(content_width);
    let md_text = from_str_with_options(&clean, &opts);
    let max_content = usize::from(content_width);
    let mut out = Vec::new();
    for line in md_text.lines {
        out.extend(wrap_styled_line(&line, max_content));
    }
    out
}

pub(crate) fn extract_line_links(
    line: &Line<'_>,
    base_x: u16,
    y: u16,
    max_width: u16,
    links: &mut Vec<LinkSpan>,
) {
    let mut col = 0usize;
    for span in &line.spans {
        let text = span.content.as_ref();
        let mut idx = 0usize;
        while idx < text.len() {
            let rest = &text[idx..];
            let next_https = rest.find("https://");
            let next_http = rest.find("http://");
            let rel_start = match (next_https, next_http) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            let Some(offset) = rel_start else {
                break;
            };
            let start_byte = idx + offset;
            let url_slice = &text[start_byte..];
            let end_rel = url_slice
                .find(|c: char| c.is_whitespace() || matches!(c, ')' | ']' | '>' | '"' | '\''))
                .unwrap_or(url_slice.len());
            let candidate = url_slice[..end_rel].trim_end_matches(['.', ',', ';']);
            if let Ok(valid) = validate_http_url(candidate) {
                let char_offset = col + text[..start_byte].chars().count();
                let char_len = valid.chars().count();
                if let (Ok(off_u16), Ok(len_u16)) =
                    (u16::try_from(char_offset), u16::try_from(char_len))
                    && off_u16 < max_width
                {
                    let clamped_w = len_u16.min(max_width.saturating_sub(off_u16));
                    if clamped_w > 0
                        && let Ok(link_span) =
                            LinkSpan::new(base_x.saturating_add(off_u16), y, clamped_w, valid)
                    {
                        links.push(link_span);
                    }
                }
            }
            idx = start_byte + end_rel.max(1);
        }
        col += text.chars().count();
    }
}

fn sanitize_multiline(input: &str) -> String {
    input
        .chars()
        .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
        .collect()
}

pub(crate) fn clip(s: &str, max_chars: usize) -> String {
    if max_chars <= 1 {
        return String::new();
    }
    if s.chars().count() <= max_chars {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn blank_row() -> RenderedRow {
    RenderedRow {
        line: Line::default(),
        is_streaming_rail: false,
    }
}
