//! Responsive widget layout and composition for `capy attach`.

pub mod code_block;
pub(crate) mod composer;
pub(crate) mod header;
pub mod links;
pub(crate) mod modal;
pub(crate) mod subagents;
pub(crate) mod transcript;

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::term::osc8::LinkSpan;
use crate::tui::images::ImageLoadRequest;
use crate::tui::keymap::Focus;
use crate::tui::motion::{MotionController, MotionRegions, dim_modal_backdrop};
use crate::tui::osc_backend::filter_occluded_links;
use crate::tui::slash;
use crate::tui::state::{AttachHitMap, AttachState};
use crate::tui::theme::Theme;

/// Viewport width below which drawers stack vertically (e.g. Rex iOS).
pub const NARROW_BREAKPOINT: u16 = 80;

/// Metadata produced by one render pass for motion effects, OSC 8 links, and scroll clamping.
#[derive(Debug, Default)]
pub struct FrameRegions {
    pub motion: MotionRegions,
    pub links: Vec<LinkSpan>,
    pub excluded_rects: Vec<Rect>,
    pub image_requests: Vec<ImageLoadRequest>,
    pub viewport_height: u16,
    pub max_scroll: u16,
}

/// Draws a single subtle horizontal hairline (`─`) across `area`.
pub(crate) fn render_h_hairline(frame: &mut Frame<'_>, area: Rect, theme: Theme) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let rule = "─".repeat(usize::from(area.width));
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(rule, theme.hairline()))),
        Rect::new(area.x, area.y, area.width, 1),
    );
}

/// Draws a single subtle vertical hairline (`│`) down `area`.
pub(crate) fn render_v_hairline(frame: &mut Frame<'_>, area: Rect, theme: Theme) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let lines: Vec<Line<'static>> = (0..area.height)
        .map(|_| Line::from(Span::styled("│", theme.hairline())))
        .collect();
    frame.render_widget(
        Paragraph::new(lines),
        Rect::new(area.x, area.y, 1, area.height),
    );
}

/// Renders the entire `capy attach` frame into `frame`.
#[allow(clippy::too_many_lines)]
pub fn render(
    frame: &mut Frame<'_>,
    state: &mut AttachState,
    theme: Theme,
    motion: &MotionController,
) -> FrameRegions {
    state.layout = AttachHitMap::default();
    let area = frame.area();
    let mut regions = FrameRegions::default();
    if area.width < 4 || area.height < 5 {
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

    let chip_height = u16::from(!state.pending_chips.is_empty());
    let composer_lines = u16::try_from(state.composer.lines().len()).unwrap_or(1);
    let max_composer = (area.height / 3).max(3);
    let composer_box_height = composer_lines
        .saturating_add(2)
        .clamp(3, max_composer.min(6));
    let composer_total = composer_box_height.saturating_add(chip_height);
    let header_h = if area.height >= 10 { 2 } else { 1 };

    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(header_h),
            Constraint::Min(3),
            Constraint::Length(composer_total),
            Constraint::Length(1),
        ])
        .split(area);

    header::render(
        frame,
        Rect::new(root[0].x, root[0].y, root[0].width, 1),
        state,
        theme,
    );
    if header_h == 2 {
        render_h_hairline(
            frame,
            Rect::new(root[0].x, root[0].y + 1, root[0].width, 1),
            theme,
        );
    }

    // Hide every background thumbnail cleanly while the Image Lightbox is open.
    let occluding_modal = state.modal.as_ref().map(|m| {
        if matches!(m, crate::tui::state::ModalKind::ImageLightbox { .. }) {
            area
        } else {
            modal::modal_rect(area, m)
        }
    });
    let slash_open = state.is_slash_popup_open();
    let slash_matches = if slash_open {
        state.slash_matches()
    } else {
        Vec::new()
    };
    let slash_rect = if slash_open {
        slash::slash_popup_rect(root[2], root[1].y, state.density, slash_matches.len())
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

    let (transcript_area, drawer_split) = split_main_area(root[1], state);
    if let Some((divider, drawer, vertical_divider)) = drawer_split {
        if vertical_divider {
            render_v_hairline(frame, divider, theme);
        } else {
            render_h_hairline(frame, divider, theme);
        }
        let subagent_rows = subagents::render(frame, drawer, state, theme);
        state.layout.subagents_area = drawer;
        state.layout.subagent_rows = subagent_rows;
        regions.motion.drawer = Some(drawer);
    }

    let tx_out = transcript::render(
        frame,
        transcript_area,
        state,
        theme,
        motion.is_reduced_motion(),
        area.width,
        &occluding_rects,
    );
    state.layout.transcript_area = transcript_area;
    state.layout.transcript_viewport = tx_out.viewport;
    state.layout.links = tx_out.hit_links;
    state.layout.code_copy_buttons = tx_out.code_copy_buttons;
    state.layout.tool_pills = tx_out.tool_pills;
    state.layout.image_thumbnails = tx_out.image_thumbnails;
    regions.motion.streaming_rail = tx_out.streaming_rail;
    regions.links.extend(tx_out.links);
    regions.excluded_rects = tx_out.excluded_rects;
    regions.image_requests = tx_out.image_requests;
    regions.viewport_height = tx_out.viewport_height;
    regions.max_scroll = tx_out.max_scroll;

    composer::render(frame, root[2], state, theme, motion.is_reduced_motion());
    state.layout.composer_area = root[2];
    render_footer(frame, root[3], state, theme);

    if let Some(sr) = slash_rect {
        let rows =
            slash::render_slash_popup(frame, sr, &slash_matches, state.slash_selected, theme);
        state.layout.slash_popup_area = sr;
        state.layout.slash_rows = rows;
    }

    if let Some(modal_kind) = state.modal.clone() {
        let m_rect = modal::modal_rect(area, &modal_kind);
        dim_modal_backdrop(
            frame.buffer_mut(),
            area,
            m_rect,
            &regions.excluded_rects,
            theme,
        );
        let modal_out = modal::render(frame, area, state, &modal_kind, theme);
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
    }

    filter_occluded_links(&mut regions.links, &occluding_rects);

    regions
}

fn split_main_area(main: Rect, state: &AttachState) -> (Rect, Option<(Rect, Rect, bool)>) {
    if !state.subagents_open {
        return (main, None);
    }

    if main.width >= NARROW_BREAKPOINT {
        let drawer_w = (main.width / 3).clamp(24, 34);
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Min(30),
                Constraint::Length(1),
                Constraint::Length(drawer_w),
            ])
            .split(main);
        (cols[0], Some((cols[1], cols[2], true)))
    } else {
        let rows_needed = u16::try_from(state.subagents.len())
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

fn render_footer(frame: &mut Frame<'_>, area: Rect, state: &AttachState, theme: Theme) {
    if let Some(toast) = &state.status_toast {
        let line = Line::from(vec![
            Span::styled(" › ", theme.accent_style()),
            Span::styled(
                crate::term::sanitize::sanitize_single_line(toast),
                theme.text(),
            ),
        ]);
        frame.render_widget(Paragraph::new(line), area);
        return;
    }

    let hint = if area.width < NARROW_BREAKPOINT {
        match state.focus {
            Focus::Composer => " ^J newline · \\+Enter · ^C quit · ? help",
            Focus::Transcript => " i compose · j/k scroll · s subagents · ? help · q quit",
            Focus::Subagents => " j/k move · Enter view · s close · Esc back",
            Focus::Modal => " ↑/↓ pick · Enter ok · Esc close",
        }
    } else {
        match state.focus {
            Focus::Composer => " Enter send · ^J newline · \\+Enter · ^C quit · ? help · Esc nav",
            Focus::Transcript => {
                " i/Tab compose · j/k scroll · G follow · s subagents · t tools · o open · ^P palette · ? help · q quit"
            }
            Focus::Subagents => {
                " j/k select · Enter focus stream · s toggle drawer · i compose · Esc transcript"
            }
            Focus::Modal => " ↑/↓ navigate · Enter confirm · Esc close",
        }
    };

    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(hint, theme.dim()))),
        area,
    );
}
