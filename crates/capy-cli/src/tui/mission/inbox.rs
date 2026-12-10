//! View 2 — Needs-You Inbox queue, honest `ThreadAsk` rendering, and inline reply box.

use std::collections::BTreeMap;

use capy_api::models::{DeliveryMode, Thread, ThreadAskKind};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph, Wrap};
use ratatui_textarea::TextArea;

use crate::output::format_credits;
use crate::term::osc8::LinkSpan;
use crate::term::sanitize::sanitize_single_line;
use crate::tui::mission::keymap::MissionFocus;
use crate::tui::mission::tree::CrewTree;
use crate::tui::state::{AskReplyState, delivery_label, short_id};
use crate::tui::theme::Theme;
use crate::tui::widgets::header::truncate_chars;
use crate::tui::widgets::transcript::{describe_ask_opt, extract_line_links};
use crate::tui::widgets::{NARROW_BREAKPOINT, render_h_hairline, render_v_hairline};

/// One visible thread waiting on the user in View 2 (Needs-You Inbox).
#[derive(Debug, Clone, PartialEq)]
pub struct InboxItem {
    pub thread: Thread,
    pub captain_name: Option<String>,
    pub refreshing_after_reply: bool,
}

impl InboxItem {
    /// Returns `true` when this item has an open `conversation` ask eligible for inline reply.
    pub fn is_conversation_ask(&self) -> bool {
        self.thread.needs_you
            && self
                .thread
                .ask
                .as_ref()
                .is_some_and(|a| a.kind == ThreadAskKind::Conversation)
    }

    /// Canonical `https://capy.ai/thread/<id>` web URL for this item.
    pub fn web_url(&self) -> String {
        format!("https://capy.ai/thread/{}", self.thread.id)
    }
}

/// Builds the deduplicated client-filtered Needs-You Inbox queue.
///
/// Retains items currently in `AskReplyState::RefreshingAfterReply` so the user
/// sees `"Reply sent — refreshing…"` until a refetch confirms `needsYou == false`.
pub fn build_inbox_items(
    tree: &CrewTree,
    reply_states: &BTreeMap<String, AskReplyState>,
) -> Vec<InboxItem> {
    tree.all_visible_threads()
        .into_iter()
        .filter_map(|thread| {
            let refreshing =
                reply_states.get(&thread.id) == Some(&AskReplyState::RefreshingAfterReply);
            if !thread.needs_you && !refreshing {
                return None;
            }
            let captain_name = thread
                .captain
                .as_ref()
                .map(|c| sanitize_single_line(&c.name))
                .or_else(|| {
                    tree.captain_name(&thread.id)
                        .map(|n| format!("Captain {n}"))
                });
            Some(InboxItem {
                thread,
                captain_name,
                refreshing_after_reply: refreshing,
            })
        })
        .collect()
}

/// Parameters for rendering the Needs-You Inbox view.
pub struct InboxRenderCtx<'a> {
    pub items: &'a [InboxItem],
    pub cursor: usize,
    pub focus: MissionFocus,
    pub composer: &'a TextArea<'static>,
    pub delivery: &'a DeliveryMode,
    pub sending: bool,
    pub backdrop_phase: f32,
    pub theme: Theme,
}

/// Layout and hit-testing metadata emitted by [`render_inbox`].
#[derive(Debug, Default)]
pub struct InboxRenderOutput {
    pub links: Vec<LinkSpan>,
    pub list_area: Rect,
    pub rows: Vec<(Rect, usize)>,
    pub detail_area: Rect,
    pub composer_area: Rect,
}

/// Renders View 2 (Needs-You Inbox) into `area`, adapting cleanly below 80 columns.
pub fn render_inbox(
    frame: &mut Frame<'_>,
    area: Rect,
    ctx: &InboxRenderCtx<'_>,
) -> InboxRenderOutput {
    let mut out = InboxRenderOutput::default();
    if area.width < 8 || area.height < 4 {
        return out;
    }

    let (list_area, detail_area) = if area.width >= NARROW_BREAKPOINT {
        let list_w = (area.width * 42 / 100).clamp(28, 46);
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(list_w),
                Constraint::Length(1),
                Constraint::Min(30),
            ])
            .split(area);
        render_v_hairline(frame, cols[1], ctx.theme);
        (cols[0], cols[2])
    } else {
        let list_h = (area.height * 42 / 100)
            .clamp(4, 10)
            .min(area.height.saturating_sub(5).max(3));
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(list_h),
                Constraint::Length(1),
                Constraint::Min(4),
            ])
            .split(area);
        render_h_hairline(frame, rows[1], ctx.theme);
        (rows[0], rows[2])
    };

    out.list_area = list_area;
    out.detail_area = detail_area;
    out.rows = render_queue_list(frame, list_area, ctx);
    if let Some(item) = ctx.items.get(ctx.cursor) {
        out.composer_area = render_item_detail(frame, detail_area, item, ctx, &mut out.links);
    } else {
        render_empty_detail(frame, detail_area, ctx.backdrop_phase, ctx.theme);
    }

    out
}

#[allow(clippy::too_many_lines)]
fn render_queue_list(
    frame: &mut Frame<'_>,
    area: Rect,
    ctx: &InboxRenderCtx<'_>,
) -> Vec<(Rect, usize)> {
    if area.width < 4 || area.height < 2 {
        return Vec::new();
    }
    let focused = ctx.focus == MissionFocus::Sidebar;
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
        ctx.theme.accent_style().add_modifier(Modifier::BOLD)
    } else {
        ctx.theme.subtle_text().add_modifier(Modifier::BOLD)
    };
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!("Needs-You Inbox ({})", ctx.items.len()),
            title_style,
        ))),
        chunks[0],
    );

    let inner = chunks[1];
    if inner.width == 0 || inner.height == 0 {
        return Vec::new();
    }

    if ctx.items.is_empty() {
        crate::tui::dither::render_fabric(frame, inner, ctx.backdrop_phase, ctx.theme);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "All clear — no threads are waiting on you.",
                ctx.theme.dim(),
            ))),
            inner,
        );
        return Vec::new();
    }

    let max_cols = usize::from(inner.width);
    let lines: Vec<Line<'static>> = ctx
        .items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let selected = idx == ctx.cursor;
            let (badge, badge_style, _, _) = describe_ask_opt(item.thread.ask.as_ref(), ctx.theme);
            let (dot, dot_style) = if item.refreshing_after_reply {
                ("●", ctx.theme.accent_style())
            } else {
                ("●", ctx.theme.warning())
            };
            let title = item
                .thread
                .title
                .as_deref()
                .map(sanitize_single_line)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| short_id(&item.thread.id));

            let tag = if item.refreshing_after_reply {
                "[refreshing…]".to_owned()
            } else {
                format!("[{badge}]")
            };
            let cap_prefix = item
                .captain_name
                .as_deref()
                .map(|c| format!("{c} · "))
                .unwrap_or_default();

            let reserved = 4 + tag.chars().count();
            let label = truncate_chars(
                &format!("{cap_prefix}{title}"),
                max_cols.saturating_sub(reserved).max(4),
            );

            let line = Line::from(vec![
                Span::styled(format!(" {dot} "), dot_style),
                Span::styled(label, ctx.theme.text()),
                Span::raw(" "),
                Span::styled(
                    tag,
                    if item.refreshing_after_reply {
                        ctx.theme.accent_style()
                    } else {
                        badge_style
                    },
                ),
            ]);

            if selected && focused {
                line.style(ctx.theme.selected_row())
            } else if selected {
                line.style(ctx.theme.text().add_modifier(Modifier::BOLD))
            } else {
                line
            }
        })
        .collect();

    let visible_h = usize::from(inner.height);
    let scroll_top = if ctx.cursor >= visible_h {
        ctx.cursor + 1 - visible_h
    } else {
        0
    };
    let start = scroll_top.min(lines.len());
    let slice = &lines[start..];
    let hit_rows = (0..slice.len().min(visible_h))
        .map(|vis_idx| {
            let row_y = inner.y.saturating_add(u16::try_from(vis_idx).unwrap_or(0));
            (Rect::new(inner.x, row_y, inner.width, 1), start + vis_idx)
        })
        .collect();
    frame.render_widget(Paragraph::new(slice.to_vec()), inner);
    hit_rows
}

fn render_empty_detail(frame: &mut Frame<'_>, area: Rect, backdrop_phase: f32, theme: Theme) {
    if area.width < 4 || area.height < 2 {
        return;
    }
    let pad_x = u16::from(area.width >= 16);
    let inner = Rect::new(
        area.x.saturating_add(pad_x),
        area.y,
        area.width.saturating_sub(pad_x.saturating_mul(2)),
        area.height,
    );
    crate::tui::dither::render_fabric(frame, inner, backdrop_phase, theme);
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(Span::styled(
                "Details",
                theme.subtle_text().add_modifier(Modifier::BOLD),
            )),
            Line::default(),
            Line::from(Span::styled(
                "Press 1 to browse Captains & Crew or r to refresh.",
                theme.dim(),
            )),
        ]),
        inner,
    );
}

#[allow(clippy::too_many_lines)]
fn render_item_detail(
    frame: &mut Frame<'_>,
    area: Rect,
    item: &InboxItem,
    ctx: &InboxRenderCtx<'_>,
    links: &mut Vec<LinkSpan>,
) -> Rect {
    let (badge, badge_style, is_conversation, ask_text) =
        describe_ask_opt(item.thread.ask.as_ref(), ctx.theme);
    let show_inline_reply = is_conversation && !item.refreshing_after_reply;

    let (info_area, reply_area) = if show_inline_reply && area.height >= 7 {
        let reply_h = (area.height / 2).clamp(3, 5);
        let split = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(3), Constraint::Length(reply_h)])
            .split(area);
        (split[0], Some(split[1]))
    } else {
        (area, None)
    };

    let title = item
        .thread
        .title
        .as_deref()
        .map(sanitize_single_line)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| short_id(&item.thread.id));

    let pad_x = u16::from(info_area.width >= 16);
    let padded_info = Rect::new(
        info_area.x.saturating_add(pad_x),
        info_area.y,
        info_area.width.saturating_sub(pad_x.saturating_mul(2)),
        info_area.height,
    );
    let info_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(padded_info);
    let badge_accent = if item.refreshing_after_reply {
        ctx.theme.accent_style()
    } else {
        badge_style
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("▎ ", badge_accent),
            Span::styled(badge, badge_style.add_modifier(Modifier::BOLD)),
        ])),
        info_chunks[0],
    );
    let inner = info_chunks[1];

    if inner.width > 0 && inner.height > 0 {
        let mut detail_rows = Vec::new();
        detail_rows.push(Line::from(vec![Span::styled(
            truncate_chars(&title, usize::from(inner.width).saturating_sub(2).max(4)),
            ctx.theme.text().add_modifier(Modifier::BOLD),
        )]));

        let mut meta = vec![Span::styled(short_id(&item.thread.id), ctx.theme.dim())];
        if let Some(cap) = &item.captain_name {
            meta.push(Span::styled(" · ", ctx.theme.dim()));
            meta.push(Span::styled(cap.clone(), ctx.theme.accent_style()));
        }
        meta.push(Span::styled(" · ", ctx.theme.dim()));
        meta.push(Span::styled(
            format!(
                "{} credits",
                format_credits(item.thread.usage.total_credits)
            ),
            ctx.theme.dim(),
        ));
        if let Some(cause) = item
            .thread
            .ask
            .as_ref()
            .and_then(|a| a.cause_key.as_deref())
            .map(sanitize_single_line)
            .filter(|s| !s.is_empty())
        {
            meta.push(Span::styled(" · ", ctx.theme.dim()));
            meta.push(Span::styled(cause, ctx.theme.dim()));
        }
        detail_rows.push(Line::from(meta));

        if item.refreshing_after_reply {
            detail_rows.push(Line::from(vec![
                Span::styled("● ", ctx.theme.accent_style()),
                Span::styled("Reply sent — refreshing…", ctx.theme.text()),
            ]));
        } else {
            detail_rows.push(Line::from(Span::styled(ask_text, ctx.theme.text())));
            if is_conversation {
                detail_rows.push(Line::from(Span::styled(
                    "Press i to reply inline · Enter to open full Chat",
                    ctx.theme.dim(),
                )));
            } else {
                let open_label = "Open in capy.ai [o]";
                let open_line = Line::from(vec![
                    Span::styled(open_label, ctx.theme.link()),
                    Span::styled("  · Enter to open Chat", ctx.theme.dim()),
                ]);
                let link_row = u16::try_from(detail_rows.len()).unwrap_or(0);
                if link_row < inner.height {
                    let link_w = u16::try_from(open_label.chars().count())
                        .unwrap_or(0)
                        .min(inner.width);
                    if link_w > 0
                        && let Ok(span) = LinkSpan::new(
                            inner.x,
                            inner.y.saturating_add(link_row),
                            link_w,
                            &item.web_url(),
                        )
                    {
                        links.push(span.with_id("inbox-open"));
                    }
                }
                detail_rows.push(open_line);
            }
        }

        for (idx, row_line) in detail_rows.iter().enumerate() {
            let y = inner.y.saturating_add(u16::try_from(idx).unwrap_or(0));
            if y < inner.bottom() {
                extract_line_links(row_line, inner.x, y, inner.width, links);
            }
        }

        frame.render_widget(
            Paragraph::new(detail_rows).wrap(Wrap { trim: false }),
            inner,
        );
    }

    if let Some(r_area) = reply_area {
        render_inline_reply(frame, r_area, ctx);
        r_area
    } else {
        Rect::default()
    }
}

fn render_inline_reply(frame: &mut Frame<'_>, area: Rect, ctx: &InboxRenderCtx<'_>) {
    let focused = ctx.focus == MissionFocus::Composer;
    let delivery = delivery_label(ctx.delivery);
    let sending = if ctx.sending { " · sending…" } else { "" };
    let title = format!(" Inline Reply · [{delivery}]{sending} ");

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(ctx.theme.border(focused))
        .title(Span::styled(title, ctx.theme.border(focused)));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let is_empty = ctx.composer.lines().len() == 1 && ctx.composer.lines()[0].is_empty();
    if is_empty && !focused {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "Press i to reply directly to this ask…",
                ctx.theme.dim(),
            ))),
            inner,
        );
    } else {
        frame.render_widget(ctx.composer, inner);
    }
}
