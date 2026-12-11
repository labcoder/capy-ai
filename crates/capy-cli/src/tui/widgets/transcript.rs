//! Borderless Markdown transcript, Capy-web user bubbles, syntax-highlighted code cards,
//! active streaming rail, quiet tool pills, and honest ask banner.

use capy_api::models::{Message, MessageSource, Thread, ThreadAsk, ThreadAskKind};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect, Size};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use tui_markdown::{Options, from_str_with_options};

use crate::config::UiDensity;
use crate::output::format_bytes;
use crate::term::osc8::LinkSpan;
use crate::term::sanitize::sanitize_single_line;
use crate::tui::images::{
    ImageLoadRequest, ImageMode, ImageProtocol, ImageStatus, MIN_PREVIEW_INNER_COLS,
    is_supported_image_attachment, render_sliced_image, select_image_protocol,
};
use crate::tui::modal::ImageThumbnailHit;
use crate::tui::selection::{RenderedViewport, apply_selection_highlight};
use crate::tui::state::{AskReplyState, AttachState};
use crate::tui::theme::Theme;
use crate::tui::widgets::code_block::{
    MarkdownBlock, parse_markdown_blocks, render_code_card, render_code_card_with_meta,
};
use crate::tui::widgets::links::{
    LINK_END, LINK_START, RowLink, display_width, extract_plain_line_links, preprocess_prose_links,
};

const BRAILLE_SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// Fixed outer width (columns) of a uniform framed image thumbnail card.
pub const THUMB_CARD_WIDTH: u16 = 22;

/// Fixed outer height (rows) of a uniform framed image thumbnail card
/// (1 top border + 4 preview rows + 1 caption row + 1 bottom border).
pub const THUMB_CARD_HEIGHT: u16 = 7;

const THUMB_PREVIEW_ROWS: u16 = 4;
const THUMB_GAP_X: u16 = 2;

pub struct TranscriptRenderOutput {
    pub streaming_rail: Option<Rect>,
    pub links: Vec<LinkSpan>,
    pub hit_links: Vec<(Rect, String)>,
    pub code_copy_buttons: Vec<(Rect, String)>,
    pub tool_pills: Vec<(Rect, String)>,
    pub image_thumbnails: Vec<ImageThumbnailHit>,
    pub viewport: RenderedViewport,
    pub excluded_rects: Vec<Rect>,
    pub image_requests: Vec<ImageLoadRequest>,
    pub viewport_height: u16,
    pub max_scroll: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpeakerKind {
    User,
    Assistant,
    Unknown,
}

struct RenderedRow {
    line: Line<'static>,
    is_streaming_rail: bool,
    links: Vec<RowLink>,
    extract_plain_links: bool,
    code_copy: Option<(u16, u16, String)>,
    tool_pill_id: Option<String>,
}

struct ImagePlacement {
    file_id: String,
    row_start: usize,
    size: Size,
    x_offset: u16,
}

struct ThumbnailCardPlacement {
    row_start: usize,
    row_count: usize,
    x_offset: u16,
    width: u16,
    file_id: String,
    filename: String,
    size_bytes: u64,
}

struct AttachmentRow {
    file_id: String,
    size_bytes: f64,
    row_start: usize,
    row_end: usize,
}

struct BuiltTranscript {
    rows: Vec<RenderedRow>,
    placements: Vec<ImagePlacement>,
    thumbnail_cards: Vec<ThumbnailCardPlacement>,
    attachment_rows: Vec<AttachmentRow>,
}

/// Computes the full-width responsive content rectangle for the chat column:
/// subtle 2-col left / 2–3-col right padding in `Comfortable` mode, 1-col padding in `Compact`.
pub(crate) fn chat_content_rect(area: Rect, density: UiDensity) -> Rect {
    match density {
        UiDensity::Comfortable => {
            let (pad_left, pad_right) = if area.width >= 100 {
                (2_u16, 3_u16)
            } else if area.width >= 20 {
                (2_u16, 2_u16)
            } else {
                let p = u16::from(area.width >= 10);
                (p, p)
            };
            let width = area
                .width
                .saturating_sub(pad_left.saturating_add(pad_right));
            Rect::new(area.x.saturating_add(pad_left), area.y, width, area.height)
        }
        UiDensity::Compact => {
            let pad_x = u16::from(area.width >= 20);
            let width = area.width.saturating_sub(pad_x.saturating_mul(2));
            Rect::new(area.x.saturating_add(pad_x), area.y, width, area.height)
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &mut AttachState,
    theme: Theme,
    reduced_motion: bool,
    viewport_cols: u16,
    occluding_rects: &[Rect],
) -> TranscriptRenderOutput {
    render_with_focus(
        frame,
        area,
        state,
        theme,
        reduced_motion,
        true,
        viewport_cols,
        occluding_rects,
    )
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(crate) fn render_with_focus(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &mut AttachState,
    theme: Theme,
    reduced_motion: bool,
    _focused: bool,
    viewport_cols: u16,
    occluding_rects: &[Rect],
) -> TranscriptRenderOutput {
    let mut links = Vec::new();
    let mut hit_links = Vec::new();
    let content_col = chat_content_rect(area, state.density);
    if content_col.width == 0 || content_col.height == 0 {
        return TranscriptRenderOutput {
            streaming_rail: None,
            links,
            hit_links,
            code_copy_buttons: Vec::new(),
            tool_pills: Vec::new(),
            image_thumbnails: Vec::new(),
            viewport: RenderedViewport::default(),
            excluded_rects: Vec::new(),
            image_requests: Vec::new(),
            viewport_height: 0,
            max_scroll: 0,
        };
    }

    let show_banner = should_show_ask_banner(state);
    let show_subagent_bar = state.focused_subagent().is_some();

    let mut cursor_y = content_col.y;
    let mut rem_h = content_col.height;

    if show_subagent_bar && rem_h >= 4 {
        let bar_area = Rect::new(content_col.x, cursor_y, content_col.width, 1);
        if let Some(sa) = state.focused_subagent() {
            let line = Line::from(vec![
                Span::styled("▎ ", theme.accent_style()),
                Span::styled(
                    format!("Subagent {}", sanitize_single_line(&sa.subagent_path)),
                    theme.accent_style().add_modifier(Modifier::BOLD),
                ),
                Span::styled("  ·  Esc to return to root thread", theme.dim()),
            ]);
            frame.render_widget(Paragraph::new(line), bar_area);
        }
        cursor_y = cursor_y.saturating_add(1);
        rem_h = rem_h.saturating_sub(1);
    }

    let (banner_area, inner) = if show_banner && rem_h >= 5 {
        let split = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(2), Constraint::Min(3)])
            .split(Rect::new(content_col.x, cursor_y, content_col.width, rem_h));
        (Some(split[0]), split[1])
    } else {
        (
            None,
            Rect::new(content_col.x, cursor_y, content_col.width, rem_h),
        )
    };

    if let Some(b_area) = banner_area {
        render_ask_banner(frame, b_area, state, theme, &mut links, &mut hit_links);
    }

    if inner.width == 0 || inner.height == 0 {
        return TranscriptRenderOutput {
            streaming_rail: None,
            links,
            hit_links,
            code_copy_buttons: Vec::new(),
            tool_pills: Vec::new(),
            image_thumbnails: Vec::new(),
            viewport: RenderedViewport::default(),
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
        inner.height,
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
    let mut code_copy_buttons = Vec::new();
    let mut tool_pills = Vec::new();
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
        if let Some((col_off, btn_w, raw_code)) = &row.code_copy
            && *col_off < inner.width
        {
            let clamped_w = (*btn_w).min(inner.width.saturating_sub(*col_off));
            if clamped_w > 0 {
                code_copy_buttons.push((
                    Rect::new(inner.x.saturating_add(*col_off), screen_y, clamped_w, 1),
                    raw_code.clone(),
                ));
            }
        }
        if let Some(tool_id) = &row.tool_pill_id {
            tool_pills.push((
                Rect::new(inner.x, screen_y, inner.width, 1),
                tool_id.clone(),
            ));
        }
        if !row.links.is_empty() {
            for rl in &row.links {
                if rl.col_offset < inner.width {
                    let clamped_w = rl.width.min(inner.width.saturating_sub(rl.col_offset));
                    if clamped_w > 0 {
                        let link_x = inner.x.saturating_add(rl.col_offset);
                        if let Ok(span) = LinkSpan::new(link_x, screen_y, clamped_w, &rl.url) {
                            hit_links
                                .push((Rect::new(link_x, screen_y, clamped_w, 1), rl.url.clone()));
                            links.push(span.with_id(&rl.id));
                        }
                    }
                }
            }
        } else if row.extract_plain_links {
            let before_len = links.len();
            extract_line_links(&row.line, inner.x, screen_y, inner.width, &mut links);
            for span in &links[before_len..] {
                hit_links.push((Rect::new(span.x, span.y, span.width, 1), span.url.clone()));
            }
        }
        visible_lines.push(row.line.clone());
    }

    let is_empty_transcript = state.active_reducer().messages().is_empty()
        && state.active_reducer().assistant_previews().is_empty()
        && state.active_reducer().tool_call_previews().is_empty();
    if is_empty_transcript {
        crate::tui::dither::render_fabric(frame, inner, state.backdrop_phase, theme);
    }

    frame.render_widget(Paragraph::new(visible_lines), inner);
    let viewport = RenderedViewport::capture(frame.buffer_mut(), inner);

    let excluded_rects = if can_preview_images {
        render_visible_images(
            frame,
            inner,
            state,
            &built.placements,
            start_idx,
            end_idx,
            protocol,
            theme,
            occluding_rects,
        )
    } else {
        Vec::new()
    };

    if let Some(sel) = state.selection
        && sel.is_non_empty()
    {
        apply_selection_highlight(
            frame.buffer_mut(),
            inner,
            sel,
            &excluded_rects,
            theme.selection(),
        );
    }

    let image_requests =
        collect_visible_image_requests(state, &built.attachment_rows, start_idx, end_idx, protocol);

    let image_thumbnails = collect_visible_thumbnail_hits(
        &built.thumbnail_cards,
        inner,
        start_idx,
        end_idx,
        occluding_rects,
    );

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
        hit_links,
        code_copy_buttons,
        tool_pills,
        image_thumbnails,
        viewport,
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
    theme: Theme,
    occluding_rects: &[Rect],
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
        if occluding_rects.iter().any(|rect| rect.intersects(img_rect)) {
            continue;
        }

        if protocol == ImageProtocol::Dither {
            if let Some(decoded) = state.image_cache.get_decoded(&placement.file_id) {
                crate::tui::dither::render_bayer_braille_image(frame, img_rect, &decoded, theme);
                excluded_rects.push(img_rect);
            }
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

fn collect_visible_thumbnail_hits(
    cards: &[ThumbnailCardPlacement],
    inner: Rect,
    start_idx: usize,
    end_idx: usize,
    occluding_rects: &[Rect],
) -> Vec<ImageThumbnailHit> {
    let mut hits = Vec::new();
    for card in cards {
        let row_end = card.row_start.saturating_add(card.row_count);
        if row_end <= start_idx || card.row_start >= end_idx {
            continue;
        }
        let vis_top = card.row_start.max(start_idx);
        let vis_bot = row_end.min(end_idx);
        let vis_h = u16::try_from(vis_bot.saturating_sub(vis_top)).unwrap_or(0);
        let vis_w = card.width.min(inner.width.saturating_sub(card.x_offset));
        if vis_h == 0 || vis_w == 0 {
            continue;
        }
        let screen_x = inner.x.saturating_add(card.x_offset);
        let screen_y = inner
            .y
            .saturating_add(u16::try_from(vis_top.saturating_sub(start_idx)).unwrap_or(0));
        let rect = Rect::new(screen_x, screen_y, vis_w, vis_h);
        if occluding_rects.iter().any(|occ| occ.intersects(rect)) {
            continue;
        }
        hits.push(ImageThumbnailHit {
            rect,
            file_id: card.file_id.clone(),
            filename: card.filename.clone(),
            size_bytes: card.size_bytes,
        });
    }
    hits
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
        if att_row.row_end > start_idx
            && att_row.row_start < end_idx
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
    hit_links: &mut Vec<(Rect, String)>,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let text_row = Rect::new(area.x, area.y, area.width, 1);
    let rule_row = (area.height >= 2).then(|| Rect::new(area.x, area.y + 1, area.width, 1));

    if state.ask_reply_state == AskReplyState::RefreshingAfterReply {
        let line = Line::from(vec![
            Span::styled("▎ ", theme.accent_style()),
            Span::styled(
                "Needs You",
                theme.accent_style().add_modifier(Modifier::BOLD),
            ),
            Span::styled(" · ", theme.dim()),
            Span::styled("Reply sent — refreshing…", theme.text()),
        ]);
        frame.render_widget(Paragraph::new(line), text_row);
        if let Some(r) = rule_row {
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    "─".repeat(usize::from(r.width)),
                    theme.hairline(),
                ))),
                r,
            );
        }
        return;
    }

    let Some(thread) = state.thread.as_ref() else {
        return;
    };
    let (badge, style, is_conversation, body) = describe_ask(thread, theme);

    let mut spans = vec![
        Span::styled("▎ ", style),
        Span::styled(badge, style.add_modifier(Modifier::BOLD)),
        Span::styled(" · ", theme.dim()),
        Span::styled(body, theme.text()),
    ];

    if is_conversation {
        spans.push(Span::styled("  [i to reply]", theme.dim()));
    } else {
        let open_label = "Open in capy.ai [o]";
        spans.push(Span::raw("  "));
        let prefix_width: usize = spans.iter().map(|s| s.content.chars().count()).sum();
        spans.push(Span::styled(open_label, theme.link()));

        if let Ok(prefix_u16) = u16::try_from(prefix_width)
            && prefix_u16 < text_row.width
        {
            let link_x = text_row.x.saturating_add(prefix_u16);
            let avail = text_row.width.saturating_sub(prefix_u16);
            let link_w = u16::try_from(open_label.chars().count())
                .unwrap_or(0)
                .min(avail);
            if link_w > 0
                && let Ok(span) = LinkSpan::new(link_x, text_row.y, link_w, &state.thread_web_url())
            {
                hit_links.push((Rect::new(link_x, text_row.y, link_w, 1), span.url.clone()));
                links.push(span.with_id("ask-open"));
            }
        }
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), text_row);
    if let Some(r) = rule_row {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "─".repeat(usize::from(r.width)),
                theme.hairline(),
            ))),
            r,
        );
    }
}

pub(crate) fn describe_ask(thread: &Thread, theme: Theme) -> (String, Style, bool, String) {
    describe_ask_opt(thread.ask.as_ref(), theme)
}

pub(crate) fn describe_ask_opt(
    ask: Option<&ThreadAsk>,
    theme: Theme,
) -> (String, Style, bool, String) {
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

#[allow(clippy::too_many_lines)]
fn build_transcript_rows(
    state: &AttachState,
    theme: Theme,
    width: u16,
    height: u16,
    reduced_motion: bool,
    can_preview_images: bool,
) -> BuiltTranscript {
    let reducer = state.active_reducer();
    let mut rows = Vec::new();
    let mut placements = Vec::new();
    let mut thumbnail_cards = Vec::new();
    let mut attachment_rows = Vec::new();
    let max_cols = usize::from(width.max(8));
    let comfortable = state.density == UiDensity::Comfortable;
    let turn_gap: usize = if comfortable && height >= 12 { 2 } else { 1 };

    if reducer.messages().is_empty()
        && reducer.assistant_previews().is_empty()
        && reducer.tool_call_previews().is_empty()
    {
        if comfortable && height >= 12 {
            rows.push(blank_row());
        }
        rows.push(plain_row(Line::from(Span::styled(
            "No messages yet.",
            theme.dim(),
        ))));
        return BuiltTranscript {
            rows,
            placements,
            thumbnail_cards,
            attachment_rows,
        };
    }

    if state.focused_subagent_id.is_none() {
        let top_banner = if state.loading_older {
            "↑ Loading earlier messages…"
        } else if state.has_more_older {
            "↑ Earlier messages available"
        } else {
            "· Beginning of conversation ·"
        };
        rows.push(plain_row(Line::from(Span::styled(top_banner, theme.dim()))));
        rows.push(blank_row());
    } else if comfortable && height >= 16 {
        rows.push(blank_row());
    }

    let messages = reducer.messages();
    let mut last_speaker: Option<SpeakerKind> = None;
    for (idx, msg) in messages.iter().enumerate() {
        let next_source = messages.get(idx + 1).map(|n| &n.source);
        append_committed_message(
            &mut rows,
            &mut placements,
            &mut thumbnail_cards,
            &mut attachment_rows,
            idx,
            msg,
            &mut last_speaker,
            next_source,
            state,
            theme,
            width,
            max_cols,
            turn_gap,
            comfortable,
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
        rows.push(plain_row(Line::from(Span::styled(
            text,
            theme.accent_style(),
        ))));
    }

    if !reducer.tool_call_previews().is_empty() && !reducer.assistant_previews().is_empty() {
        rows.push(blank_row());
    }

    let (speaker_name, speaker_rgb) = state.assistant_speaker();
    let speaker_theme = theme.with_captain_tint(speaker_rgb);
    let speaker_style = speaker_theme
        .effective_accent_style()
        .add_modifier(Modifier::BOLD);

    for preview in reducer.assistant_previews() {
        if last_speaker != Some(SpeakerKind::Assistant) {
            rows.push(RenderedRow {
                line: Line::from(vec![
                    Span::styled("▍ ", speaker_theme.effective_accent_style()),
                    Span::styled(format!("● {speaker_name}"), speaker_style),
                    Span::styled(" · streaming", theme.dim()),
                ]),
                is_streaming_rail: true,
                links: Vec::new(),
                extract_plain_links: false,
                code_copy: None,
                tool_pill_id: None,
            });
            last_speaker = Some(SpeakerKind::Assistant);
        }
        append_markdown_blocks(
            &mut rows,
            &preview.text,
            Some(("▍ ", speaker_theme.effective_accent_style())),
            true,
            theme,
            width,
            comfortable,
        );
    }

    BuiltTranscript {
        rows,
        placements,
        thumbnail_cards,
        attachment_rows,
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn append_committed_message(
    rows: &mut Vec<RenderedRow>,
    placements: &mut Vec<ImagePlacement>,
    thumbnail_cards: &mut Vec<ThumbnailCardPlacement>,
    attachment_rows: &mut Vec<AttachmentRow>,
    msg_idx: usize,
    msg: &Message,
    last_speaker: &mut Option<SpeakerKind>,
    next_source: Option<&MessageSource>,
    state: &AttachState,
    theme: Theme,
    width: u16,
    max_cols: usize,
    turn_gap: usize,
    comfortable: bool,
    can_preview_images: bool,
) {
    match &msg.source {
        MessageSource::User => {
            if msg_idx > 0 && comfortable && max_cols >= 16 {
                // Ensure exactly 1 blank row above the hairline divider and 1 blank row below.
                normalize_trailing_blanks(rows, 1);
                rows.push(plain_row(Line::from(Span::styled(
                    "─".repeat(max_cols),
                    theme.hairline(),
                ))));
                rows.push(blank_row());
            }
            let author = msg
                .author_name
                .as_deref()
                .map(sanitize_single_line)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "You".to_owned());
            append_user_bubble(rows, &author, &msg.text, max_cols, theme);
            append_attachments(
                rows,
                placements,
                thumbnail_cards,
                attachment_rows,
                msg,
                state,
                theme,
                width,
                max_cols,
                can_preview_images,
            );
            push_blank_rows(rows, turn_gap);
            *last_speaker = Some(SpeakerKind::User);
        }
        MessageSource::Assistant => {
            if *last_speaker != Some(SpeakerKind::Assistant) {
                let (speaker_name, speaker_rgb) = state.assistant_speaker();
                let speaker_theme = theme.with_captain_tint(speaker_rgb);
                let speaker_style = speaker_theme
                    .effective_accent_style()
                    .add_modifier(Modifier::BOLD);
                rows.push(plain_row(build_assistant_header_line(
                    &speaker_name,
                    speaker_style,
                    msg,
                    max_cols,
                    theme,
                )));
            }
            *last_speaker = Some(SpeakerKind::Assistant);
            append_markdown_blocks(rows, &msg.text, None, false, theme, width, comfortable);
            append_attachments(
                rows,
                placements,
                thumbnail_cards,
                attachment_rows,
                msg,
                state,
                theme,
                width,
                max_cols,
                can_preview_images,
            );
            let gap = if matches!(
                next_source,
                Some(MessageSource::Tool | MessageSource::Assistant)
            ) {
                1
            } else {
                turn_gap
            };
            push_blank_rows(rows, gap);
        }
        MessageSource::Tool => {
            let tool_id = if msg.id.is_empty() {
                format!("tool-{msg_idx}")
            } else {
                msg.id.clone()
            };
            let expanded = state.is_tool_expanded(&tool_id);
            let tool_name = msg
                .tool
                .as_deref()
                .map(sanitize_single_line)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "tool".to_owned());
            let first_line = msg
                .text
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or(&msg.text);
            let summary = sanitize_single_line(first_line);
            let glyph = if expanded { "▾" } else { "▸" };
            let glyph_style = if expanded {
                theme.accent_style()
            } else {
                theme.dim()
            };
            let name_style = if expanded {
                theme.text().add_modifier(Modifier::BOLD)
            } else {
                theme.subtle_text()
            };
            let mut pill_spans = vec![
                Span::styled("┆ ", theme.hairline()),
                Span::styled(format!("{glyph} "), glyph_style),
                Span::styled(tool_name.clone(), name_style),
            ];
            if !summary.is_empty() {
                let avail = max_cols.saturating_sub(tool_name.chars().count() + 7);
                if avail > 2 {
                    pill_spans.push(Span::styled(" · ", theme.dim()));
                    pill_spans.push(Span::styled(clip(&summary, avail), theme.dim()));
                }
            }
            rows.push(RenderedRow {
                line: Line::from(pill_spans),
                is_streaming_rail: false,
                links: Vec::new(),
                extract_plain_links: false,
                code_copy: None,
                tool_pill_id: Some(tool_id),
            });
            let showed_body = expanded && !msg.text.trim().is_empty();
            if showed_body {
                append_plain_wrapped(
                    rows,
                    &msg.text,
                    "┆   ▎ ",
                    theme.hairline(),
                    theme.dim(),
                    max_cols,
                );
            }
            append_attachments(
                rows,
                placements,
                thumbnail_cards,
                attachment_rows,
                msg,
                state,
                theme,
                width,
                max_cols,
                can_preview_images,
            );
            if showed_body || !matches!(next_source, Some(MessageSource::Tool)) {
                rows.push(blank_row());
            }
        }
        MessageSource::Unknown(kind) => {
            let label = sanitize_single_line(kind);
            rows.push(plain_row(Line::from(Span::styled(
                format!("[{label}]"),
                theme.dim(),
            ))));
            append_plain_wrapped(rows, &msg.text, "  ", theme.dim(), theme.text(), max_cols);
            append_attachments(
                rows,
                placements,
                thumbnail_cards,
                attachment_rows,
                msg,
                state,
                theme,
                width,
                max_cols,
                can_preview_images,
            );
            push_blank_rows(rows, turn_gap);
            *last_speaker = Some(SpeakerKind::Unknown);
        }
    }
}

/// Builds a scannable assistant speaker header row: `● Falcon` (left, bold, Captain-tinted)
/// plus quiet right-aligned model tag and/or `HH:MM` timestamp when available and space allows.
fn build_assistant_header_line(
    speaker_name: &str,
    speaker_style: Style,
    msg: &Message,
    max_cols: usize,
    theme: Theme,
) -> Line<'static> {
    let left_label = format!("● {speaker_name}");
    let left_len = left_label.chars().count();

    let time_tag = format_hhmm(&msg.created_at);
    let model_tag = msg
        .model
        .as_deref()
        .map(sanitize_single_line)
        .filter(|s| !s.is_empty())
        .map(|m| m.rsplit('/').next().unwrap_or(&m).to_owned());

    let meta = match (model_tag, time_tag) {
        (Some(m), Some(t)) if max_cols >= left_len + m.chars().count() + t.chars().count() + 6 => {
            Some(format!("{m} · {t}"))
        }
        (_, Some(t)) if max_cols >= left_len + t.chars().count() + 3 => Some(t),
        (Some(m), None) if max_cols >= left_len + m.chars().count() + 3 => Some(m),
        _ => None,
    };

    let mut spans = vec![Span::styled(left_label, speaker_style)];
    if let Some(meta_text) = meta {
        let meta_len = meta_text.chars().count();
        let gap = max_cols.saturating_sub(left_len + meta_len);
        if gap >= 2 {
            spans.push(Span::raw(" ".repeat(gap)));
            spans.push(Span::styled(meta_text, theme.dim()));
        }
    }
    Line::from(spans)
}

/// Extracts a compact `HH:MM` time label from an ISO-8601 timestamp string (e.g. `2026-12-11T02:24:06Z`).
fn format_hhmm(iso: &str) -> Option<String> {
    let t_pos = iso.find('T')?;
    let time_part = iso.get(t_pos + 1..t_pos + 6)?;
    let bytes = time_part.as_bytes();
    if bytes.len() == 5
        && bytes[0].is_ascii_digit()
        && bytes[1].is_ascii_digit()
        && bytes[2] == b':'
        && bytes[3].is_ascii_digit()
        && bytes[4].is_ascii_digit()
    {
        Some(time_part.to_owned())
    } else {
        None
    }
}

/// Renders a user message inside a Capy-web tinted rounded bubble with a right-aligned `You` title.
fn append_user_bubble(
    rows: &mut Vec<RenderedRow>,
    author: &str,
    raw_text: &str,
    max_cols: usize,
    theme: Theme,
) {
    let clean = sanitize_multiline(raw_text);
    let max_bubble_w = if max_cols <= 28 {
        max_cols.max(10)
    } else {
        (max_cols * 78 / 100).max(24).min(max_cols)
    };
    let h_pad: usize = if max_bubble_w >= 36 { 2 } else { 1 };
    let chrome = 2 + h_pad * 2;
    let inner_cap = max_bubble_w.saturating_sub(chrome).max(4);

    let mut wrapped_lines: Vec<String> = Vec::new();
    for raw_line in clean.split('\n') {
        if raw_line.is_empty() {
            wrapped_lines.push(String::new());
        } else {
            wrapped_lines.extend(wrap_words(raw_line, inner_cap));
        }
    }
    if wrapped_lines.is_empty() {
        wrapped_lines.push(String::new());
    }

    let label = clip(author, inner_cap.saturating_sub(2).max(3));
    let label_len = label.chars().count();
    let max_line_len = wrapped_lines
        .iter()
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0);
    let min_inner = (label_len + 3).min(inner_cap);
    let actual_inner = max_line_len.max(min_inner).min(inner_cap);
    let bubble_w = actual_inner + chrome;
    let left_pad = max_cols.saturating_sub(bubble_w);
    let pad_str = " ".repeat(left_pad);
    let inner_pad = " ".repeat(h_pad);

    let border_style = theme.user_bubble_border();
    let label_style = theme.user_bubble_label();
    let body_style = theme.user_bubble_text();

    // Right-aligned top border: ╭────────────────── You ─╮
    let top_fill = bubble_w.saturating_sub(label_len + 5);
    let mut top_spans = Vec::new();
    if left_pad > 0 {
        top_spans.push(Span::raw(pad_str.clone()));
    }
    top_spans.push(Span::styled(
        format!("╭{}", "─".repeat(top_fill)),
        border_style,
    ));
    top_spans.push(Span::styled(format!(" {label} "), label_style));
    top_spans.push(Span::styled("─╮", border_style));
    rows.push(plain_row(Line::from(top_spans)));

    // Body rows: │  <text padded to actual_inner>  │
    for line_text in wrapped_lines {
        let used = line_text.chars().count();
        let right_pad = actual_inner.saturating_sub(used);
        let mut spans = Vec::new();
        if left_pad > 0 {
            spans.push(Span::raw(pad_str.clone()));
        }
        spans.push(Span::styled("│", border_style));
        spans.push(Span::styled(inner_pad.clone(), body_style));
        spans.push(Span::styled(line_text, body_style));
        if right_pad > 0 {
            spans.push(Span::styled(" ".repeat(right_pad), body_style));
        }
        spans.push(Span::styled(inner_pad.clone(), body_style));
        spans.push(Span::styled("│", border_style));
        rows.push(linkable_plain_row(Line::from(spans)));
    }

    // Bottom border: ╰────────────────────────╯
    let mut bot_spans = Vec::new();
    if left_pad > 0 {
        bot_spans.push(Span::raw(pad_str));
    }
    bot_spans.push(Span::styled(
        format!("╰{}╯", "─".repeat(bubble_w.saturating_sub(2))),
        border_style,
    ));
    rows.push(plain_row(Line::from(bot_spans)));
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn append_attachments(
    rows: &mut Vec<RenderedRow>,
    placements: &mut Vec<ImagePlacement>,
    thumbnail_cards: &mut Vec<ThumbnailCardPlacement>,
    attachment_rows: &mut Vec<AttachmentRow>,
    msg: &Message,
    state: &AttachState,
    theme: Theme,
    inner_width: u16,
    max_cols: usize,
    can_preview_images: bool,
) {
    if msg.attachments.is_empty() {
        return;
    }

    let align_right = msg.source == MessageSource::User;
    let mut gallery_images = Vec::new();
    let mut chip_attachments = Vec::new();

    for att in &msg.attachments {
        let is_img = is_supported_image_attachment(&att.file);
        if is_img
            && state.image_mode != ImageMode::Off
            && !matches!(
                state.image_cache.status(&att.file.file_id),
                ImageStatus::TooLarge | ImageStatus::Failed(_)
            )
        {
            gallery_images.push(att);
        } else {
            chip_attachments.push((att, is_img));
        }
    }

    if !gallery_images.is_empty() {
        if !align_right && !rows.is_empty() && !is_blank_row(rows.last()) {
            rows.push(blank_row());
        }

        let card_w = THUMB_CARD_WIDTH.min(inner_width.max(12));
        let card_w_usize = usize::from(card_w);
        let gap_usize = usize::from(THUMB_GAP_X);
        let per_row = ((max_cols + gap_usize) / (card_w_usize + gap_usize)).max(1);

        for (chunk_idx, chunk) in gallery_images.chunks(per_row).enumerate() {
            if chunk_idx > 0 {
                rows.push(blank_row());
            }
            append_thumbnail_gallery_row(
                rows,
                placements,
                thumbnail_cards,
                attachment_rows,
                chunk,
                state,
                theme,
                card_w,
                max_cols,
                align_right,
                can_preview_images,
            );
        }
    }

    for (att, is_img) in chip_attachments {
        let name = sanitize_single_line(&att.file.name);
        let mime = sanitize_single_line(&att.file.media_type);
        let size = format_bytes(att.file.size_bytes);
        let suffix = if is_img {
            match state.image_cache.status(&att.file.file_id) {
                ImageStatus::TooLarge => " · preview skipped (>10 MiB)".to_owned(),
                ImageStatus::Failed(reason) => {
                    format!(" · preview unavailable: {}", sanitize_single_line(reason))
                }
                ImageStatus::Idle | ImageStatus::Loading | ImageStatus::Ready { .. } => {
                    if state.image_mode == ImageMode::Off {
                        " [images: off]".to_owned()
                    } else {
                        String::new()
                    }
                }
            }
        } else {
            String::new()
        };
        let chip = format!("📎 {name} ({size}, {mime}){suffix}");
        append_aligned_chip(rows, &chip, align_right, max_cols, theme);
    }
}

#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn append_thumbnail_gallery_row(
    rows: &mut Vec<RenderedRow>,
    placements: &mut Vec<ImagePlacement>,
    thumbnail_cards: &mut Vec<ThumbnailCardPlacement>,
    attachment_rows: &mut Vec<AttachmentRow>,
    chunk: &[&capy_api::models::MessageAttachment],
    state: &AttachState,
    theme: Theme,
    card_w: u16,
    max_cols: usize,
    align_right: bool,
    can_preview_images: bool,
) {
    let card_w_usize = usize::from(card_w);
    let inner_w = card_w.saturating_sub(2);
    let inner_w_usize = usize::from(inner_w);
    let gap_usize = usize::from(THUMB_GAP_X);
    let row_total_w = chunk.len() * card_w_usize + chunk.len().saturating_sub(1) * gap_usize;
    let start_x = if align_right {
        max_cols.saturating_sub(row_total_w)
    } else {
        0
    };
    let lead_pad = " ".repeat(start_x);
    let card_gap = " ".repeat(gap_usize);
    let border_style = theme.hairline();
    let caption_style = theme.dim();
    let card_row_start = rows.len();
    let card_rows = usize::from(THUMB_CARD_HEIGHT);

    // Row 0: top rounded hairline borders.
    let mut top_spans = Vec::new();
    if start_x > 0 {
        top_spans.push(Span::raw(lead_pad.clone()));
    }
    let horiz = "─".repeat(inner_w_usize);
    for (idx, _) in chunk.iter().enumerate() {
        if idx > 0 {
            top_spans.push(Span::raw(card_gap.clone()));
        }
        top_spans.push(Span::styled(format!("╭{horiz}╮"), border_style));
    }
    rows.push(plain_row(Line::from(top_spans)));

    // Rows 1..=4: 4-row preview interior (image cells rendered over this area when Ready).
    for preview_row in 0..THUMB_PREVIEW_ROWS {
        let mut mid_spans = Vec::new();
        if start_x > 0 {
            mid_spans.push(Span::raw(lead_pad.clone()));
        }
        for (idx, att) in chunk.iter().enumerate() {
            if idx > 0 {
                mid_spans.push(Span::raw(card_gap.clone()));
            }
            mid_spans.push(Span::styled("│", border_style));
            let status = state.image_cache.status(&att.file.file_id);
            let show_loading =
                preview_row == 1 && matches!(status, ImageStatus::Idle | ImageStatus::Loading);
            if show_loading {
                let label = clip("loading…", inner_w_usize);
                let label_w = display_width(&label);
                let left = inner_w_usize.saturating_sub(label_w) / 2;
                let right = inner_w_usize.saturating_sub(label_w + left);
                if left > 0 {
                    mid_spans.push(Span::raw(" ".repeat(left)));
                }
                mid_spans.push(Span::styled(label, caption_style));
                if right > 0 {
                    mid_spans.push(Span::raw(" ".repeat(right)));
                }
            } else {
                mid_spans.push(Span::raw(" ".repeat(inner_w_usize)));
            }
            mid_spans.push(Span::styled("│", border_style));
        }
        rows.push(plain_row(Line::from(mid_spans)));
    }

    // Row 5: 1-line clipped caption footer (image.png · 330KB).
    let mut cap_spans = Vec::new();
    if start_x > 0 {
        cap_spans.push(Span::raw(lead_pad.clone()));
    }
    let cap_budget = inner_w_usize.saturating_sub(2).max(1);
    for (idx, att) in chunk.iter().enumerate() {
        if idx > 0 {
            cap_spans.push(Span::raw(card_gap.clone()));
        }
        let caption = format_thumbnail_caption(&att.file.name, att.file.size_bytes, cap_budget);
        let cap_w = display_width(&caption);
        let pad_right = inner_w_usize.saturating_sub(1 + cap_w);
        cap_spans.push(Span::styled("│", border_style));
        cap_spans.push(Span::raw(" "));
        cap_spans.push(Span::styled(caption, caption_style));
        if pad_right > 0 {
            cap_spans.push(Span::raw(" ".repeat(pad_right)));
        }
        cap_spans.push(Span::styled("│", border_style));
    }
    rows.push(plain_row(Line::from(cap_spans)));

    // Row 6: bottom rounded hairline borders.
    let mut bot_spans = Vec::new();
    if start_x > 0 {
        bot_spans.push(Span::raw(lead_pad));
    }
    for (idx, _) in chunk.iter().enumerate() {
        if idx > 0 {
            bot_spans.push(Span::raw(card_gap.clone()));
        }
        bot_spans.push(Span::styled(format!("╰{horiz}╯"), border_style));
    }
    rows.push(plain_row(Line::from(bot_spans)));

    // Record clickable hit boxes, lazy download requests, and fitted image placements.
    for (idx, att) in chunk.iter().enumerate() {
        let card_x = u16::try_from(start_x + idx * (card_w_usize + gap_usize)).unwrap_or(0);
        let size_u64 = if att.file.size_bytes.is_finite() && att.file.size_bytes > 0.0 {
            att.file.size_bytes.round() as u64
        } else {
            0
        };
        let filename = sanitize_single_line(&att.file.name);
        thumbnail_cards.push(ThumbnailCardPlacement {
            row_start: card_row_start,
            row_count: card_rows,
            x_offset: card_x,
            width: card_w,
            file_id: att.file.file_id.clone(),
            filename,
            size_bytes: size_u64,
        });

        match state.image_cache.status(&att.file.file_id) {
            ImageStatus::Idle => {
                attachment_rows.push(AttachmentRow {
                    file_id: att.file.file_id.clone(),
                    size_bytes: att.file.size_bytes,
                    row_start: card_row_start,
                    row_end: card_row_start + card_rows,
                });
            }
            ImageStatus::Ready { .. } if can_preview_images && inner_w > 0 => {
                if let Some(fitted) = state.image_cache.fitted_cell_size(
                    &att.file.file_id,
                    inner_w,
                    THUMB_PREVIEW_ROWS,
                    state.image_config.font_size,
                ) {
                    let pad_x = inner_w.saturating_sub(fitted.width) / 2;
                    let pad_y = THUMB_PREVIEW_ROWS.saturating_sub(fitted.height) / 2;
                    placements.push(ImagePlacement {
                        file_id: att.file.file_id.clone(),
                        row_start: card_row_start + 1 + usize::from(pad_y),
                        size: fitted,
                        x_offset: card_x.saturating_add(1).saturating_add(pad_x),
                    });
                }
            }
            ImageStatus::Ready { .. }
            | ImageStatus::Loading
            | ImageStatus::TooLarge
            | ImageStatus::Failed(_) => {}
        }
    }
}

fn format_thumbnail_caption(raw_name: &str, size_bytes: f64, budget: usize) -> String {
    let name = sanitize_single_line(raw_name);
    let size = format_bytes(size_bytes).replace(' ', "");
    let sep = " · ";
    let suffix = format!("{sep}{size}");
    let suffix_w = display_width(&suffix);
    if budget > suffix_w + 3 {
        let name_budget = budget - suffix_w;
        format!("{}{}", clip_display(&name, name_budget), suffix)
    } else {
        clip_display(&name, budget)
    }
}

fn clip_display(s: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    if display_width(s) <= max_width {
        return s.to_owned();
    }
    if max_width == 1 {
        return "…".to_owned();
    }
    let mut out = String::new();
    let mut acc = 0usize;
    for ch in s.chars() {
        let cw = char_display_width(ch);
        if acc + cw + 1 > max_width {
            break;
        }
        out.push(ch);
        acc += cw;
    }
    out.push('…');
    out
}

fn append_aligned_chip(
    rows: &mut Vec<RenderedRow>,
    text: &str,
    align_right: bool,
    max_cols: usize,
    theme: Theme,
) {
    let clipped = clip_display(text, max_cols);
    let used = display_width(&clipped);
    let mut spans = Vec::new();
    if align_right {
        let pad = max_cols.saturating_sub(used);
        if pad > 0 {
            spans.push(Span::raw(" ".repeat(pad)));
        }
    }
    spans.push(Span::styled(clipped, theme.dim()));
    rows.push(plain_row(Line::from(spans)));
}

/// Renders Markdown prose + syntax-highlighted fenced code cards, with an optional left rail
/// (used only while actively streaming).
fn append_markdown_blocks(
    rows: &mut Vec<RenderedRow>,
    raw: &str,
    rail: Option<(&'static str, Style)>,
    is_streaming_rail: bool,
    theme: Theme,
    width: u16,
    comfortable: bool,
) {
    let clean = sanitize_multiline(raw);
    let rail_cols = rail.map_or(0, |(r, _)| u16::try_from(r.chars().count()).unwrap_or(2));
    let content_width = width.saturating_sub(rail_cols).max(10);
    let blocks = parse_markdown_blocks(&clean);

    if blocks.is_empty() {
        if let Some((r, st)) = rail {
            rows.push(RenderedRow {
                line: Line::from(Span::styled(r, st)),
                is_streaming_rail,
                links: Vec::new(),
                extract_plain_links: false,
                code_copy: None,
                tool_pill_id: None,
            });
        }
        return;
    }

    for (block_idx, block) in blocks.into_iter().enumerate() {
        if block_idx > 0 {
            push_prefixed_line(
                rows,
                Line::default(),
                Vec::new(),
                None,
                rail,
                is_streaming_rail,
            );
        }
        match block {
            MarkdownBlock::Prose(prose) => {
                let prose_lines =
                    render_prose_segment_with_links(&prose, theme, content_width, comfortable);
                for (line, row_links) in prose_lines {
                    push_prefixed_line(rows, line, row_links, None, rail, is_streaming_rail);
                }
            }
            MarkdownBlock::CodeFence { lang, code, closed } => {
                let card = render_code_card_with_meta(&lang, &code, closed, content_width, theme);
                for (row_idx, line) in card.lines.into_iter().enumerate() {
                    let row_copy = card
                        .copy_button
                        .filter(|(btn_row, _, _)| *btn_row == row_idx)
                        .map(|(_, col, w)| (col, w, code.clone()));
                    push_prefixed_line(rows, line, Vec::new(), row_copy, rail, is_streaming_rail);
                }
            }
        }
    }
}

fn push_prefixed_line(
    rows: &mut Vec<RenderedRow>,
    line: Line<'static>,
    mut row_links: Vec<RowLink>,
    mut code_copy: Option<(u16, u16, String)>,
    rail: Option<(&'static str, Style)>,
    is_streaming_rail: bool,
) {
    let final_line = if let Some((r, st)) = rail {
        let rail_w = u16::try_from(display_width(r)).unwrap_or(2);
        for rl in &mut row_links {
            rl.col_offset = rl.col_offset.saturating_add(rail_w);
        }
        if let Some((col, _, _)) = &mut code_copy {
            *col = col.saturating_add(rail_w);
        }
        let mut spans = Vec::with_capacity(line.spans.len() + 1);
        spans.push(Span::styled(r, st));
        spans.extend(line.spans);
        Line::from(spans)
    } else {
        line
    };
    rows.push(RenderedRow {
        line: final_line,
        is_streaming_rail,
        links: row_links,
        extract_plain_links: false,
        code_copy,
        tool_pill_id: None,
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MdLineKind {
    Empty,
    Heading,
    ListItem,
    Blockquote,
    Rule,
    Prose,
}

#[derive(Debug, Clone, Copy)]
enum ContinuationPrefix {
    None,
    Spaces(usize),
    Quote(Style),
}

fn classify_markdown_line(
    cells: &[(char, Style, Option<usize>)],
    theme: Theme,
) -> (MdLineKind, ContinuationPrefix) {
    let plain: String = cells.iter().map(|&(ch, _, _)| ch).collect();
    let trimmed = plain.trim();
    if trimmed.is_empty() {
        return (MdLineKind::Empty, ContinuationPrefix::None);
    }
    if trimmed.chars().all(|c| c == '─') && trimmed.chars().count() >= 3 {
        return (MdLineKind::Rule, ContinuationPrefix::None);
    }
    if trimmed.starts_with('#') {
        return (MdLineKind::Heading, ContinuationPrefix::None);
    }
    if trimmed.starts_with('▎') {
        return (
            MdLineKind::Blockquote,
            ContinuationPrefix::Quote(theme.accent_style()),
        );
    }
    let leading_spaces = plain.chars().take_while(|&c| c == ' ').count();
    let rest = &plain[leading_spaces..];
    if rest.starts_with("• ") {
        return (
            MdLineKind::ListItem,
            ContinuationPrefix::Spaces(leading_spaces + 2),
        );
    }
    let digit_count = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digit_count > 0 && rest[digit_count..].starts_with(". ") {
        return (
            MdLineKind::ListItem,
            ContinuationPrefix::Spaces(leading_spaces + digit_count + 2),
        );
    }
    (MdLineKind::Prose, ContinuationPrefix::None)
}

fn render_prose_segment_with_links(
    prose: &str,
    theme: Theme,
    content_width: u16,
    comfortable: bool,
) -> Vec<(Line<'static>, Vec<RowLink>)> {
    let (transformed, urls) = preprocess_prose_links(prose);
    let opts = Options::new(theme.markdown_style_sheet()).table_width(content_width);
    let md_text = from_str_with_options(&transformed, &opts);
    let max_content = usize::from(content_width);

    let mut out: Vec<(Line<'static>, Vec<RowLink>)> = Vec::new();
    let mut url_cursor = 0usize;
    let mut active_link: Option<usize> = None;
    let mut prev_kind: Option<MdLineKind> = None;
    let mut prev_wrapped_rows: usize = 0;

    for line in md_text.lines {
        let polished = polish_markdown_line(line, max_content, theme);
        let cells = decode_line_cells(&polished, theme, &urls, &mut url_cursor, &mut active_link);
        let (kind, cont_prefix) = classify_markdown_line(&cells, theme);
        let wrapped = wrap_styled_cells(&cells, max_content, &urls, cont_prefix);

        let last_is_blank = out.last().is_some_and(|(l, _)| l.spans.is_empty());
        if comfortable && kind != MdLineKind::Empty && !out.is_empty() && !last_is_blank {
            let block_transition = matches!(
                (prev_kind, kind),
                (Some(MdLineKind::Heading | MdLineKind::Rule), _)
                    | (Some(_), MdLineKind::Heading | MdLineKind::Rule)
                    | (
                        Some(MdLineKind::Prose),
                        MdLineKind::ListItem | MdLineKind::Blockquote
                    )
                    | (
                        Some(MdLineKind::ListItem | MdLineKind::Blockquote),
                        MdLineKind::Prose
                    )
                    | (Some(MdLineKind::ListItem), MdLineKind::Blockquote)
                    | (Some(MdLineKind::Blockquote), MdLineKind::ListItem)
            );
            let wrapped_list_gap = prev_kind == Some(MdLineKind::ListItem)
                && kind == MdLineKind::ListItem
                && (prev_wrapped_rows > 1 || wrapped.len() > 1);
            if block_transition || wrapped_list_gap {
                out.push((Line::default(), Vec::new()));
            }
        }

        let wrapped_count = wrapped.len();
        out.extend(wrapped);
        if kind == MdLineKind::Empty {
            prev_kind = None;
            prev_wrapped_rows = 0;
        } else {
            prev_kind = Some(kind);
            prev_wrapped_rows = wrapped_count;
        }
    }
    out
}

fn decode_line_cells(
    line: &Line<'_>,
    theme: Theme,
    urls: &[String],
    url_cursor: &mut usize,
    active_link: &mut Option<usize>,
) -> Vec<(char, Style, Option<usize>)> {
    let link_style = theme.link();
    let mut cells = Vec::new();
    for span in &line.spans {
        for ch in span.content.chars() {
            if ch == LINK_START {
                if *url_cursor < urls.len() {
                    *active_link = Some(*url_cursor);
                    *url_cursor += 1;
                } else {
                    *active_link = None;
                }
                continue;
            }
            if ch == LINK_END {
                *active_link = None;
                continue;
            }
            let style = if active_link.is_some() {
                span.style.patch(link_style)
            } else {
                span.style
            };
            cells.push((ch, style, *active_link));
        }
    }
    cells
}

/// Polishes `tui-markdown` lines: upgrades `>` blockquotes to `▎ ` accent rails,
/// `- ` unordered bullets to `• `, and `---` horizontal rules to muted hairlines.
fn polish_markdown_line(line: Line<'_>, max_content: usize, theme: Theme) -> Line<'static> {
    let plain_full: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    if plain_full.trim() == "---" {
        let rule_w = max_content.clamp(3, 48);
        return Line::from(Span::styled("─".repeat(rule_w), theme.hairline()));
    }

    let line_style = line.style;
    let mut owned_spans: Vec<Span<'static>> = line
        .spans
        .into_iter()
        .map(|s| Span::styled(s.content.into_owned(), line_style.patch(s.style)))
        .collect();

    let second_has_leading_space = owned_spans
        .get(1)
        .is_some_and(|s| s.content.starts_with(' '));
    if let Some(first) = owned_spans.first_mut() {
        // Blockquote `>` prefix -> crisp `▎ ` accent rail without doubling spaces.
        if first.content == ">" || first.content == "> " {
            let rail = if first.content == ">" && second_has_leading_space {
                "▎"
            } else {
                "▎ "
            };
            *first = Span::styled(rail, theme.accent_style());
            return Line::from(owned_spans);
        }
        // Unordered list marker `"  - "` -> `"  • "`.
        let trimmed_start = first.content.trim_start_matches(' ');
        if trimmed_start == "- " {
            let indent = first.content.len() - trimmed_start.len();
            *first = Span::styled(format!("{}• ", " ".repeat(indent)), theme.accent_style());
            return Line::from(owned_spans);
        }
    }

    Line::from(owned_spans)
}

fn append_plain_wrapped(
    rows: &mut Vec<RenderedRow>,
    raw: &str,
    prefix: &'static str,
    prefix_style: Style,
    body_style: Style,
    max_cols: usize,
) {
    let clean = sanitize_multiline(raw);
    let content_cols = max_cols.saturating_sub(prefix.chars().count()).max(8);
    for raw_line in clean.split('\n') {
        if raw_line.is_empty() {
            rows.push(plain_row(Line::from(Span::styled(prefix, prefix_style))));
            continue;
        }
        for chunk in wrap_words(raw_line, content_cols) {
            rows.push(plain_row(Line::from(vec![
                Span::styled(prefix, prefix_style),
                Span::styled(chunk, body_style),
            ])));
        }
    }
}

/// Word-aware styled line wrapper that preserves per-character link provenance,
/// applies clean hanging indents on wrapped list items & blockquotes, and emits
/// exact cell-width `RowLink` coordinates for every wrapped segment.
fn wrap_styled_cells(
    cells: &[(char, Style, Option<usize>)],
    max_cols: usize,
    urls: &[String],
    cont_prefix: ContinuationPrefix,
) -> Vec<(Line<'static>, Vec<RowLink>)> {
    if cells.is_empty() {
        return vec![(Line::default(), Vec::new())];
    }

    let widths: Vec<usize> = cells
        .iter()
        .map(|&(ch, _, _)| char_display_width(ch))
        .collect();
    let total_width: usize = widths.iter().sum();
    if total_width <= max_cols {
        return vec![cells_to_line_with_links(cells, &widths, urls)];
    }

    let cont_w = match cont_prefix {
        ContinuationPrefix::None => 0,
        ContinuationPrefix::Spaces(n) => n.min(max_cols.saturating_sub(8)),
        ContinuationPrefix::Quote(_) => 2.min(max_cols.saturating_sub(8)),
    };

    let mut out = Vec::new();
    let mut start = 0usize;
    let mut is_continuation = false;
    while start < cells.len() {
        let line_budget = if is_continuation {
            max_cols.saturating_sub(cont_w).max(4)
        } else {
            max_cols
        };
        let mut acc_w = 0usize;
        let mut hard_end = start;
        while hard_end < cells.len() {
            let cw = widths[hard_end];
            if acc_w + cw > line_budget && hard_end > start {
                break;
            }
            acc_w += cw;
            hard_end += 1;
        }

        let (slice_end, next_start) = if hard_end >= cells.len() {
            (cells.len(), cells.len())
        } else {
            let split_at = (start..hard_end)
                .rev()
                .find(|&idx| cells[idx].0.is_whitespace())
                .filter(|&idx| idx > start);
            if let Some(ws_idx) = split_at {
                (ws_idx, ws_idx + 1)
            } else {
                (hard_end, hard_end)
            }
        };

        let (mut line, mut row_links) =
            cells_to_line_with_links(&cells[start..slice_end], &widths[start..slice_end], urls);
        if is_continuation && cont_w > 0 {
            let prefix_span = match cont_prefix {
                ContinuationPrefix::Spaces(_) => Span::raw(" ".repeat(cont_w)),
                ContinuationPrefix::Quote(st) => Span::styled("▎ ", st),
                ContinuationPrefix::None => Span::raw(String::new()),
            };
            let shift = u16::try_from(cont_w).unwrap_or(0);
            for rl in &mut row_links {
                rl.col_offset = rl.col_offset.saturating_add(shift);
            }
            let mut spans = Vec::with_capacity(line.spans.len() + 1);
            spans.push(prefix_span);
            spans.extend(line.spans);
            line = Line::from(spans);
        }
        out.push((line, row_links));
        start = next_start;
        is_continuation = true;
    }

    if out.is_empty() {
        out.push((Line::default(), Vec::new()));
    }
    out
}

fn char_display_width(ch: char) -> usize {
    let mut buf = [0u8; 4];
    display_width(ch.encode_utf8(&mut buf))
}

fn cells_to_line_with_links(
    cells: &[(char, Style, Option<usize>)],
    widths: &[usize],
    urls: &[String],
) -> (Line<'static>, Vec<RowLink>) {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut buf = String::new();
    let mut cur_style: Option<Style> = None;

    let mut row_links: Vec<RowLink> = Vec::new();
    let mut col = 0usize;
    let mut active_run: Option<(usize, usize, usize)> = None; // (link_idx, start_col, width)

    for (i, &(ch, style, link_idx)) in cells.iter().enumerate() {
        let cw = widths[i];
        if cur_style == Some(style) {
            buf.push(ch);
        } else {
            if let Some(st) = cur_style.take() {
                spans.push(Span::styled(std::mem::take(&mut buf), st));
            }
            cur_style = Some(style);
            buf.push(ch);
        }

        match (active_run, link_idx) {
            (Some((cur_id, start_col, run_w)), Some(next_id)) if cur_id == next_id => {
                active_run = Some((cur_id, start_col, run_w + cw));
            }
            (Some((cur_id, start_col, run_w)), next) => {
                push_row_link(&mut row_links, urls, cur_id, start_col, run_w);
                active_run = next.map(|id| (id, col, cw));
            }
            (None, Some(next_id)) => {
                active_run = Some((next_id, col, cw));
            }
            (None, None) => {}
        }
        col += cw;
    }

    if let Some((cur_id, start_col, run_w)) = active_run {
        push_row_link(&mut row_links, urls, cur_id, start_col, run_w);
    }
    if let Some(st) = cur_style {
        spans.push(Span::styled(buf, st));
    }
    (Line::from(spans), row_links)
}

fn push_row_link(
    row_links: &mut Vec<RowLink>,
    urls: &[String],
    link_idx: usize,
    start_col: usize,
    run_w: usize,
) {
    if run_w > 0
        && let Some(url) = urls.get(link_idx)
        && let (Ok(col_offset), Ok(width)) = (u16::try_from(start_col), u16::try_from(run_w))
    {
        row_links.push(RowLink {
            col_offset,
            width,
            url: url.clone(),
            id: format!("md-{link_idx}"),
        });
    }
}

fn wrap_words(text: &str, max_cols: usize) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_cols {
        return vec![text.to_owned()];
    }
    let mut out = Vec::new();
    let mut start = 0usize;
    while start < chars.len() {
        if chars.len() - start <= max_cols {
            out.push(chars[start..].iter().collect());
            break;
        }
        let hard_end = start + max_cols;
        let split_at = (start..hard_end)
            .rev()
            .find(|&idx| chars[idx].is_whitespace())
            .filter(|&idx| idx > start);
        if let Some(ws_idx) = split_at {
            out.push(chars[start..ws_idx].iter().collect());
            start = ws_idx + 1;
        } else {
            out.push(chars[start..hard_end].iter().collect());
            start = hard_end;
        }
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

/// Renders sanitized Markdown (including syntax-highlighted code cards) into wrapped styled lines
/// for drawers and inspectors (e.g. Captain Digest).
pub(crate) fn render_markdown_lines(raw: &str, theme: Theme, width: u16) -> Vec<Line<'static>> {
    let clean = sanitize_multiline(raw);
    let content_width = width.max(10);
    let mut out = Vec::new();
    for (idx, block) in parse_markdown_blocks(&clean).into_iter().enumerate() {
        if idx > 0 {
            out.push(Line::default());
        }
        match block {
            MarkdownBlock::Prose(prose) => {
                out.extend(
                    render_prose_segment_with_links(&prose, theme, content_width, true)
                        .into_iter()
                        .map(|(line, _)| line),
                );
            }
            MarkdownBlock::CodeFence { lang, code, closed } => {
                out.extend(render_code_card(&lang, &code, closed, content_width, theme));
            }
        }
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
    extract_plain_line_links(line, base_x, y, max_width, links);
}

fn sanitize_multiline(input: &str) -> String {
    input
        .chars()
        .filter(|&c| {
            c != LINK_START && c != LINK_END && (c == '\n' || c == '\t' || !c.is_control())
        })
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

fn plain_row(line: Line<'static>) -> RenderedRow {
    RenderedRow {
        line,
        is_streaming_rail: false,
        links: Vec::new(),
        extract_plain_links: false,
        code_copy: None,
        tool_pill_id: None,
    }
}

fn linkable_plain_row(line: Line<'static>) -> RenderedRow {
    RenderedRow {
        line,
        is_streaming_rail: false,
        links: Vec::new(),
        extract_plain_links: true,
        code_copy: None,
        tool_pill_id: None,
    }
}

fn blank_row() -> RenderedRow {
    plain_row(Line::default())
}

fn is_blank_row(row: Option<&RenderedRow>) -> bool {
    row.is_some_and(|r| r.line.spans.is_empty())
}

fn normalize_trailing_blanks(rows: &mut Vec<RenderedRow>, desired: usize) {
    while rows.len() > desired && is_blank_row(rows.last()) {
        let trailing = rows
            .iter()
            .rev()
            .take_while(|r| r.line.spans.is_empty())
            .count();
        if trailing <= desired {
            break;
        }
        rows.pop();
    }
    let trailing = rows
        .iter()
        .rev()
        .take_while(|r| r.line.spans.is_empty())
        .count();
    for _ in trailing..desired {
        rows.push(blank_row());
    }
}

fn push_blank_rows(rows: &mut Vec<RenderedRow>, count: usize) {
    for _ in 0..count {
        rows.push(blank_row());
    }
}
