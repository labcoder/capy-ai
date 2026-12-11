//! Responsive Mission Control renderer (`>= 80 col` 2-column split, `< 80 col` single-column).

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph, Wrap};

use crate::term::osc8::LinkSpan;
use crate::term::sanitize::sanitize_single_line;
use crate::tui::images::ImageLoadRequest;
use crate::tui::mission::MissionView;
use crate::tui::mission::digest::{DigestRenderCtx, render_digest};
use crate::tui::mission::inbox::{InboxRenderCtx, render_inbox};
use crate::tui::mission::keymap::MissionFocus;
use crate::tui::mission::map::render_map;
use crate::tui::mission::overview::render_overview;
use crate::tui::mission::state::{
    MissionHitMap, MissionModal, MissionState, NarrowPane, filtered_mission_commands,
    sync_chat_focus,
};
use crate::tui::mission::tree::{TreeRenderCtx, render_tree};
use crate::tui::motion::{MotionController, MotionRegions, dim_modal_backdrop};
use crate::tui::osc_backend::filter_occluded_links;
use crate::tui::slash;
use crate::tui::state::{AttachHitMap, AttachState};
use crate::tui::theme::Theme;
use crate::tui::widgets::modal::{
    ModalRenderOutput, centered_modal_rect, fill_modal_surface, lightbox_modal_rect,
    render_image_lightbox, render_model_picker_list, render_palette_list,
};
use crate::tui::widgets::{
    NARROW_BREAKPOINT, composer, header, render_h_hairline, render_v_hairline, subagents,
    transcript,
};

/// Layout metadata produced by one Mission Control render pass.
#[derive(Debug, Default)]
pub struct MissionFrameRegions {
    pub motion: MotionRegions,
    pub links: Vec<LinkSpan>,
    pub excluded_rects: Vec<Rect>,
    pub image_requests: Vec<ImageLoadRequest>,
    pub avatar_image_requests: Vec<(String, String)>,
    pub chat_viewport_height: u16,
    pub chat_max_scroll: u16,
    pub digest_viewport_height: u16,
    pub digest_max_scroll: u16,
    pub overview_viewport_height: u16,
    pub overview_max_scroll: u16,
}

/// Renders the complete `capy tui` Mission Control frame.
#[allow(clippy::too_many_lines)]
pub fn render(
    frame: &mut Frame<'_>,
    state: &mut MissionState,
    theme: Theme,
    motion: &MotionController,
) -> MissionFrameRegions {
    sync_chat_focus(state);
    state.layout = MissionHitMap::default();
    let area = frame.area();
    let mut regions = MissionFrameRegions::default();
    if area.width < 8 || area.height < 6 {
        return regions;
    }

    if state.splash.active {
        crate::tui::dither::render_splash(
            frame,
            area,
            state.splash.phase,
            state.splash.mode,
            theme,
        );
        return regions;
    }

    let top_h = if area.height >= 10 { 2 } else { 1 };
    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(top_h),
            Constraint::Min(4),
            Constraint::Length(1),
        ])
        .split(area);

    // Hide every background thumbnail & avatar cleanly while the Image Lightbox is open.
    let occluding_modal = state.modal.as_ref().map(|m| {
        if matches!(m, MissionModal::ImageLightbox { .. }) {
            area
        } else {
            modal_rect(area, m)
        }
    });
    let inbox_items = state.inbox_items();
    let (tab_cap, tab_inbox, tab_over, tab_topo) = render_top_bar(
        frame,
        Rect::new(root[0].x, root[0].y, root[0].width, 1),
        state,
        inbox_items.len(),
        theme,
    );
    state.layout.tab_captains = tab_cap;
    state.layout.tab_inbox = tab_inbox;
    state.layout.tab_overview = tab_over;
    state.layout.tab_map = tab_topo;

    if top_h == 2 {
        render_h_hairline(
            frame,
            Rect::new(root[0].x, root[0].y + 1, root[0].width, 1),
            theme,
        );
    }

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
                backdrop_phase: state.backdrop_phase,
                theme,
            };
            let inbox_out = render_inbox(frame, root[1], &ctx);
            regions.links.extend(inbox_out.links);
            state.layout.inbox_list_area = inbox_out.list_area;
            state.layout.inbox_rows = inbox_out.rows;
            state.layout.inbox_detail_area = inbox_out.detail_area;
            state.layout.inbox_composer_area = inbox_out.composer_area;
        }
        MissionView::Overview => {
            state.layout.overview_area = root[1];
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
        MissionView::Map => {
            render_map_view(
                frame,
                root[1],
                state,
                theme,
                area.width,
                occluding_modal,
                &mut regions,
            );
        }
    }

    render_footer(frame, root[2], state, theme);

    let mut link_occluders = Vec::new();
    if let Some(chat) = &state.chat
        && chat.layout.slash_popup_area.width > 0
        && chat.layout.slash_popup_area.height > 0
    {
        link_occluders.push(chat.layout.slash_popup_area);
    }
    if let Some(modal) = state.modal.clone() {
        let m_rect = modal_rect(area, &modal);
        dim_modal_backdrop(
            frame.buffer_mut(),
            area,
            m_rect,
            &regions.excluded_rects,
            theme,
        );
        let modal_out = render_modal(frame, area, state, &modal, theme);
        state.layout.modal_area = modal_out.rect;
        state.layout.modal_rows = modal_out.rows;
        state.layout.lightbox_prev = modal_out.lightbox_prev;
        state.layout.lightbox_next = modal_out.lightbox_next;
        regions.excluded_rects.extend(modal_out.excluded_rects);
        for req in modal_out.image_requests {
            if !regions
                .image_requests
                .iter()
                .any(|existing| existing.file_id == req.file_id)
            {
                regions.image_requests.push(req);
            }
        }
        regions.motion.backdrop = Some(area);
        regions.motion.modal = Some(modal_out.rect);
        link_occluders.push(modal_out.rect);
    }

    filter_occluded_links(&mut regions.links, &link_occluders);

    regions
}

fn render_top_bar(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &MissionState,
    inbox_count: usize,
    theme: Theme,
) -> (Rect, Rect, Rect, Rect) {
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
    let map_style = if state.view == MissionView::Map {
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
    let map_label = "[4] Map";

    let cap_len = cap_label.chars().count();
    let inbox_len = inbox_label.chars().count();
    let over_len = overview_label.chars().count();
    let map_len = map_label.chars().count();
    let mut spans = vec![
        Span::raw(" "),
        Span::styled(cap_label, cap_style),
        Span::raw("  "),
        Span::styled(inbox_label, inbox_style),
        Span::raw("  "),
        Span::styled(overview_label, overview_style),
        Span::raw("  "),
        Span::styled(map_label, map_style),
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

    let tab_rect = |offset_chars: usize, len_chars: usize| -> Rect {
        let start = u16::try_from(offset_chars).unwrap_or(u16::MAX);
        if start >= area.width {
            return Rect::default();
        }
        let avail = area.width.saturating_sub(start);
        let w = u16::try_from(len_chars).unwrap_or(0).min(avail);
        Rect::new(area.x.saturating_add(start), area.y, w, 1)
    };
    let inbox_start = 1 + cap_len + 2;
    let over_start = inbox_start + inbox_len + 2;
    let map_start = over_start + over_len + 2;
    let r_cap = tab_rect(1, cap_len);
    let r_inbox = tab_rect(inbox_start, inbox_len);
    let r_over = tab_rect(over_start, over_len);
    let r_topo = tab_rect(map_start, map_len);

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
    (r_cap, r_inbox, r_over, r_topo)
}

#[allow(clippy::too_many_arguments)]
fn render_map_view(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &mut MissionState,
    theme: Theme,
    viewport_cols: u16,
    occluding_modal: Option<Rect>,
    regions: &mut MissionFrameRegions,
) {
    let narrow = area.width < NARROW_BREAKPOINT;
    let map_area = if state.digest.open {
        if narrow {
            let modal_slice: &[Rect] = occluding_modal.as_slice();
            let out = render_digest(
                frame,
                area,
                DigestRenderCtx {
                    digest: &state.digest,
                    avatar_cache: &mut state.avatar_cache,
                    image_mode: state.image_mode,
                    image_config: state.image_config,
                    occluding_rects: modal_slice,
                    viewport_cols,
                    focused: state.focus == MissionFocus::Digest,
                    theme,
                },
            );
            state.layout.digest_area = area;
            regions.motion.drawer = Some(area);
            regions.links.extend(out.links);
            regions.excluded_rects.extend(out.excluded_rects);
            if let Some(req) = out.avatar_image_request
                && !regions
                    .avatar_image_requests
                    .iter()
                    .any(|(k, _)| k == &req.0)
            {
                regions.avatar_image_requests.push(req);
            }
            regions.digest_max_scroll = out.max_scroll;
            regions.digest_viewport_height = out.viewport_height;
            return;
        }
        let dig_w = (area.width * 34 / 100).clamp(28, 46);
        let split = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Min(40),
                Constraint::Length(1),
                Constraint::Length(dig_w),
            ])
            .split(area);
        render_v_hairline(frame, split[1], theme);
        let modal_slice: &[Rect] = occluding_modal.as_slice();
        let out = render_digest(
            frame,
            split[2],
            DigestRenderCtx {
                digest: &state.digest,
                avatar_cache: &mut state.avatar_cache,
                image_mode: state.image_mode,
                image_config: state.image_config,
                occluding_rects: modal_slice,
                viewport_cols,
                focused: state.focus == MissionFocus::Digest,
                theme,
            },
        );
        state.layout.digest_area = split[2];
        regions.motion.drawer = Some(split[2]);
        regions.links.extend(out.links);
        regions.excluded_rects.extend(out.excluded_rects);
        if let Some(req) = out.avatar_image_request
            && !regions
                .avatar_image_requests
                .iter()
                .any(|(k, _)| k == &req.0)
        {
            regions.avatar_image_requests.push(req);
        }
        regions.digest_max_scroll = out.max_scroll;
        regions.digest_viewport_height = out.viewport_height;
        split[0]
    } else {
        area
    };

    state.layout.map_area = map_area;
    let topology = state.map_topology();
    let map_out = render_map(
        frame,
        map_area,
        &mut state.map,
        &topology,
        state.focus == MissionFocus::Sidebar,
        theme,
    );
    state.layout.map_col_rects = map_out.col_rects;
    state.layout.map_nodes = map_out.nodes;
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
            let modal_slice: &[Rect] = occluding_modal.as_slice();
            let out = render_digest(
                frame,
                area,
                DigestRenderCtx {
                    digest: &state.digest,
                    avatar_cache: &mut state.avatar_cache,
                    image_mode: state.image_mode,
                    image_config: state.image_config,
                    occluding_rects: modal_slice,
                    viewport_cols,
                    focused: state.focus == MissionFocus::Digest,
                    theme,
                },
            );
            regions.motion.drawer = Some(area);
            regions.links.extend(out.links);
            regions.excluded_rects.extend(out.excluded_rects);
            if let Some(req) = out.avatar_image_request
                && !regions
                    .avatar_image_requests
                    .iter()
                    .any(|(k, _)| k == &req.0)
            {
                regions.avatar_image_requests.push(req);
            }
            regions.digest_max_scroll = out.max_scroll;
            regions.digest_viewport_height = out.viewport_height;
            return;
        }

        match state.narrow_pane {
            NarrowPane::List => {
                state.layout.sidebar_area = area;
                let modal_slice: &[Rect] = occluding_modal.as_slice();
                let tree_out = render_tree(
                    frame,
                    area,
                    &mut TreeRenderCtx {
                        tree: &state.tree,
                        active_thread_id: state.active_thread_id.as_deref(),
                        focused: state.focus == MissionFocus::Sidebar,
                        density: state.density,
                        avatar_cache: &mut state.avatar_cache,
                        image_mode: state.image_mode,
                        image_config: state.image_config,
                        viewport_cols,
                        occluding_rects: modal_slice,
                        theme,
                    },
                );
                state.layout.tree_rows = tree_out.hit_rows;
                state.layout.links.extend(tree_out.hit_links);
                regions.links.extend(tree_out.links);
                regions.excluded_rects.extend(tree_out.excluded_rects);
                for req in tree_out.avatar_image_requests {
                    if !regions
                        .avatar_image_requests
                        .iter()
                        .any(|(k, _)| k == &req.0)
                    {
                        regions.avatar_image_requests.push(req);
                    }
                }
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

    // Wide (>= 80 cols): responsive left rail (28 / 32 / 36) + single hairline + right chat pane.
    let rail_w = sidebar_width(area.width);
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Length(rail_w),
            Constraint::Length(1),
            Constraint::Min(40),
        ])
        .split(area);

    state.layout.sidebar_area = cols[0];
    let modal_slice: &[Rect] = occluding_modal.as_slice();
    let tree_out = render_tree(
        frame,
        cols[0],
        &mut TreeRenderCtx {
            tree: &state.tree,
            active_thread_id: state.active_thread_id.as_deref(),
            focused: state.focus == MissionFocus::Sidebar,
            density: state.density,
            avatar_cache: &mut state.avatar_cache,
            image_mode: state.image_mode,
            image_config: state.image_config,
            viewport_cols,
            occluding_rects: modal_slice,
            theme,
        },
    );
    state.layout.tree_rows = tree_out.hit_rows;
    state.layout.links.extend(tree_out.hit_links);
    regions.links.extend(tree_out.links);
    regions.excluded_rects.extend(tree_out.excluded_rects);
    for req in tree_out.avatar_image_requests {
        if !regions
            .avatar_image_requests
            .iter()
            .any(|(k, _)| k == &req.0)
        {
            regions.avatar_image_requests.push(req);
        }
    }
    render_v_hairline(frame, cols[1], theme);

    let main_pane = cols[2];
    if state.digest.open {
        let (chat_area, digest_area) = if main_pane.width >= 76 {
            let dig_w = (main_pane.width * 38 / 100).clamp(28, 44);
            let split = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([
                    Constraint::Min(36),
                    Constraint::Length(1),
                    Constraint::Length(dig_w),
                ])
                .split(main_pane);
            render_v_hairline(frame, split[1], theme);
            (split[0], split[2])
        } else {
            let dig_h = (main_pane.height * 40 / 100)
                .clamp(5, 12)
                .min(main_pane.height.saturating_sub(7).max(3));
            let split = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(dig_h),
                    Constraint::Length(1),
                    Constraint::Min(5),
                ])
                .split(main_pane);
            render_h_hairline(frame, split[1], theme);
            (split[2], split[0])
        };
        let modal_slice: &[Rect] = occluding_modal.as_slice();
        let out = render_digest(
            frame,
            digest_area,
            DigestRenderCtx {
                digest: &state.digest,
                avatar_cache: &mut state.avatar_cache,
                image_mode: state.image_mode,
                image_config: state.image_config,
                occluding_rects: modal_slice,
                viewport_cols,
                focused: state.focus == MissionFocus::Digest,
                theme,
            },
        );
        state.layout.digest_area = digest_area;
        regions.motion.drawer = Some(digest_area);
        regions.links.extend(out.links);
        regions.excluded_rects.extend(out.excluded_rects);
        if let Some(req) = out.avatar_image_request
            && !regions
                .avatar_image_requests
                .iter()
                .any(|(k, _)| k == &req.0)
        {
            regions.avatar_image_requests.push(req);
        }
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
            main_pane,
            state,
            theme,
            motion,
            viewport_cols,
            occluding_modal,
            regions,
        );
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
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
        crate::tui::dither::render_fabric(frame, area, state.backdrop_phase, theme);
        let pad_x = u16::from(area.width >= 20) * 2;
        let pad_y = u16::from(area.height >= 6);
        let inner = Rect::new(
            area.x.saturating_add(pad_x),
            area.y.saturating_add(pad_y),
            area.width.saturating_sub(pad_x.saturating_mul(2)),
            area.height.saturating_sub(pad_y),
        );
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

    chat.layout = AttachHitMap::default();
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
    let chat_header_h = if area.height >= 12 { 2 } else { 1 };

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(chat_header_h),
            Constraint::Min(3),
            Constraint::Length(composer_total),
        ])
        .split(area);

    header::render(
        frame,
        Rect::new(rows[0].x, rows[0].y, rows[0].width, 1),
        chat,
        theme,
    );
    if chat_header_h == 2 {
        render_h_hairline(
            frame,
            Rect::new(rows[0].x, rows[0].y + 1, rows[0].width, 1),
            theme,
        );
    }

    let slash_open = focus == MissionFocus::Composer && chat.is_slash_popup_open();
    let slash_matches = if slash_open {
        chat.slash_matches()
    } else {
        Vec::new()
    };
    let slash_rect = if slash_open {
        slash::slash_popup_rect(rows[2], rows[1].y, chat.density, slash_matches.len())
    } else {
        None
    };

    let mut occluding_rects = Vec::new();
    if let Some(mr) = occluding_modal {
        occluding_rects.push(mr);
    }
    if let Some(sr) = slash_rect {
        occluding_rects.push(sr);
    }

    let (tx_area, sa_split) = split_subagents_area(rows[1], chat);
    if let Some((divider, drawer, vertical_divider)) = sa_split {
        if vertical_divider {
            render_v_hairline(frame, divider, theme);
        } else {
            render_h_hairline(frame, divider, theme);
        }
        let subagent_rows = subagents::render_with_focus(
            frame,
            drawer,
            chat,
            theme,
            focus == MissionFocus::Subagents,
        );
        chat.layout.subagents_area = drawer;
        chat.layout.subagent_rows = subagent_rows;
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
        &occluding_rects,
    );
    chat.layout.transcript_area = tx_area;
    chat.layout.transcript_viewport = tx_out.viewport;
    chat.layout.links = tx_out.hit_links;
    chat.layout.code_copy_buttons = tx_out.code_copy_buttons;
    chat.layout.tool_pills = tx_out.tool_pills;
    chat.layout.image_thumbnails = tx_out.image_thumbnails;
    regions.motion.streaming_rail = tx_out.streaming_rail;
    regions.links.extend(tx_out.links);
    regions.excluded_rects.extend(tx_out.excluded_rects);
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
    chat.layout.composer_area = rows[2];

    if let Some(sr) = slash_rect {
        let hit_rows =
            slash::render_slash_popup(frame, sr, &slash_matches, chat.slash_selected, theme);
        chat.layout.slash_popup_area = sr;
        chat.layout.slash_rows = hit_rows;
    }
}

/// Computes the responsive Captains & Crew sidebar width for wide (`>= 80` col) viewports.
pub(crate) const fn sidebar_width(total_width: u16) -> u16 {
    if total_width >= 160 {
        36
    } else if total_width >= 120 {
        32
    } else {
        28
    }
}

fn split_subagents_area(main: Rect, chat: &AttachState) -> (Rect, Option<(Rect, Rect, bool)>) {
    if !chat.subagents_open {
        return (main, None);
    }
    if main.width >= NARROW_BREAKPOINT {
        let drawer_w = (main.width / 3).clamp(22, 32);
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Min(28),
                Constraint::Length(1),
                Constraint::Length(drawer_w),
            ])
            .split(main);
        (cols[0], Some((cols[1], cols[2], true)))
    } else {
        let rows_needed = u16::try_from(chat.subagents.len())
            .unwrap_or(0)
            .saturating_add(2);
        let drawer_h = rows_needed
            .clamp(3, 6)
            .min(main.height.saturating_sub(5).max(2));
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(drawer_h),
                Constraint::Length(1),
                Constraint::Min(3),
            ])
            .split(main);
        (rows[2], Some((rows[1], rows[0], false)))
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
        (_, MissionFocus::Composer, true) => " ^J newline · \\+Enter · ^C quit · ? help",
        (_, MissionFocus::Composer, false) => {
            " Enter send · ^J newline · \\+Enter · ^C quit · ? help · Esc nav"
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
        (MissionView::Map, _, true) => " h/l col · j/k · Enter chat · d digest · q quit",
        (MissionView::Map, _, false) => {
            " h/l col · j/k node · Enter open chat · d digest · r refresh · ? help · q quit"
        }
    };

    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(hint, theme.dim()))),
        area,
    );
}

fn modal_rect(area: Rect, modal: &MissionModal) -> Rect {
    match modal {
        MissionModal::CommandPalette { .. } => centered_modal_rect(area, 66, 19),
        MissionModal::ModelPicker { .. } => centered_modal_rect(area, 74, 18),
        MissionModal::Help => centered_modal_rect(area, 72, 24),
        MissionModal::ImageLightbox { .. } => lightbox_modal_rect(area),
    }
}

fn render_modal(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &mut MissionState,
    modal: &MissionModal,
    theme: Theme,
) -> ModalRenderOutput {
    let rect = modal_rect(area, modal);
    fill_modal_surface(frame, rect, theme);

    match modal {
        MissionModal::CommandPalette { query, selected } => {
            let items: Vec<(String, String)> = filtered_mission_commands(query)
                .into_iter()
                .map(|cmd| (cmd.label().to_owned(), cmd.shortcut().to_owned()))
                .collect();
            let rows = render_palette_list(frame, rect, query, *selected, &items, theme);
            ModalRenderOutput {
                rect,
                rows,
                ..ModalRenderOutput::default()
            }
        }
        MissionModal::ModelPicker { query, selected } => {
            let items = state.filtered_model_items(query);
            let total = if state.model_catalog.is_empty() {
                state.chat.as_ref().map_or(4, |c| c.known_models.len())
            } else {
                state.model_catalog.len()
            };
            let current = state
                .chat
                .as_ref()
                .and_then(AttachState::active_model_label);
            let rows = render_model_picker_list(
                frame, rect, query, *selected, &items, total, current, theme,
            );
            ModalRenderOutput {
                rect,
                rows,
                ..ModalRenderOutput::default()
            }
        }
        MissionModal::Help => {
            render_help(frame, rect, theme);
            ModalRenderOutput {
                rect,
                ..ModalRenderOutput::default()
            }
        }
        MissionModal::ImageLightbox { attachments, index } => {
            let image_mode = state.image_mode;
            let image_config = state.image_config;
            if let Some(chat) = state.chat.as_mut() {
                render_image_lightbox(
                    frame,
                    rect,
                    attachments,
                    *index,
                    &mut chat.image_cache,
                    image_mode,
                    image_config,
                    area.width,
                    theme,
                )
            } else {
                ModalRenderOutput {
                    rect,
                    ..ModalRenderOutput::default()
                }
            }
        }
    }
}

fn render_help(frame: &mut Frame<'_>, rect: Rect, theme: Theme) {
    let surface = theme.modal_surface();
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .style(surface)
        .border_style(theme.on_modal_bg(theme.border(true)))
        .title(Span::styled(
            " Mission Control Keybindings & Slash Commands (? / Esc) ",
            theme.on_modal_bg(theme.accent_style()),
        ));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let entries = [
        ("Views, Mouse & Navigation", ""),
        (
            "  1 / 2 / 3 / 4  ·  Click Tabs",
            "Switch Captains / Inbox / Overview / Topology Map",
        ),
        ("  Click Tree / Glyph", "Open thread · Toggle Captain crew"),
        (
            "  j / k / ↑ / ↓  ·  Wheel",
            "Move cursor or scroll hovered pane",
        ),
        (
            "  Space / ← / →",
            "Expand / collapse Captain crew or Standalone",
        ),
        (
            "  Enter / b / Esc",
            "Open live Chat / Return to tree / Close modal",
        ),
        (
            "  d / s / t / g / o / r",
            "Digest / Subagents / Tools / Images / Open / Refresh",
        ),
        ("  Ctrl+P / :  ·  q / ^C", "Command palette · Exit cleanly"),
        ("Composer & Slash Commands", ""),
        (
            "  /",
            "Slash popup (/model /compact /digest /captains /quit …)",
        ),
        (
            "  Tab / ↑ / ↓ / Enter / Esc",
            "Complete / move / run / dismiss slash popup",
        ),
        (
            "  i / Tab  ·  Click Box",
            "Focus composer (Enter sends / confirms chip)",
        ),
        ("  Ctrl+J / \\ + Enter / Shift+Enter", "Insert newline"),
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
                Line::from(Span::styled(
                    (*k).to_owned(),
                    theme.on_modal_bg(theme.accent_style()),
                ))
                .style(surface)
            } else {
                Line::from(vec![
                    Span::styled(format!("{k:<34}"), theme.on_modal_bg(theme.text())),
                    Span::styled((*desc).to_owned(), theme.on_modal_bg(theme.dim())),
                ])
                .style(surface)
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(lines).style(surface), inner);
}
