//! Captains & indented Crew Tree model, badge math (no double-counting), and renderer.

use std::collections::{BTreeMap, BTreeSet};

use capy_api::models::{Captain, CaptainAvatar, Thread, ThreadStatus};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect, Size};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::config::UiDensity;
use crate::term::osc8::LinkSpan;
use crate::term::sanitize::sanitize_single_line;
use crate::tui::dither;
use crate::tui::images::{
    ImageCache, ImageConfig, ImageMode, ImageProtocol, ImageStatus, render_sliced_image,
    select_image_protocol,
};
use crate::tui::state::short_id;
use crate::tui::theme::{Theme, captain_avatar_badge, captain_avatar_rgb};
use crate::tui::widgets::header::truncate_chars;

/// Canonical Capy threads web URL opened when clicking the lower-left sidebar Capy mascot.
pub const CAPY_THREADS_URL: &str = "https://capy.ai/threads";

/// Minimum spare vertical rows below the tree required before showing the lower-left Capy mascot.
pub const CAPY_MASCOT_MIN_SPARE_ROWS: usize = 7;

use crate::tui::dither::{CAPY_MASCOT_BRAILLE, CAPY_MASCOT_WIDTH};

const CAPY_MASCOT_HEIGHT: u16 = 6; // 5 Braille rows + 1 capy.ai micro-caption row

/// Attention and crew counts for one Captain row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CaptainBadgeCounts {
    /// Whether the Captain thread itself is waiting on the user (`captain.needs_you`).
    pub self_needs_you: bool,
    /// Number of crew threads waiting on the user (never double-counted).
    pub crew_needs_you: usize,
    /// Total attention count (`usize::from(self_needs_you) + crew_needs_you`).
    pub total_attention: usize,
    /// Effective crew thread count.
    pub crew_count: usize,
}

/// Computes Captain badge counts without ever double-counting `crewNeedsYou`.
///
/// When `crew_loaded` is true (authoritative list from `GET /captains/{id}/crew`),
/// crew metrics are computed directly from the loaded crew list. Otherwise, the
/// server-supplied `captain.crew_needs_you` and any threads already discovered via
/// `GET /threads` are combined via `max` (never summed).
pub fn captain_badges(
    captain: &Captain,
    known_crew: &[Thread],
    crew_loaded: bool,
) -> CaptainBadgeCounts {
    let known_crew_needs = known_crew.iter().filter(|t| t.needs_you).count();
    let server_crew_needs = usize::try_from(captain.crew_needs_you.max(0)).unwrap_or(0);
    let server_crew_count = captain
        .crew_count
        .and_then(|n| usize::try_from(n.max(0)).ok())
        .unwrap_or(0);

    let (crew_needs_you, crew_count) = if crew_loaded {
        (known_crew_needs, known_crew.len())
    } else {
        (
            server_crew_needs.max(known_crew_needs),
            server_crew_count.max(known_crew.len()),
        )
    };

    CaptainBadgeCounts {
        self_needs_you: captain.needs_you,
        crew_needs_you,
        total_attention: usize::from(captain.needs_you) + crew_needs_you,
        crew_count,
    }
}

/// Hit-tested sidebar row rectangle and expand-glyph rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeHitRow {
    pub rect: Rect,
    pub glyph_rect: Rect,
    pub row_idx: usize,
}

/// One flattened row rendered in the Captains & Crew left rail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeRow {
    Captain {
        captain_id: String,
        name: String,
        avatar: Option<CaptainAvatar>,
        status: ThreadStatus,
        badges: CaptainBadgeCounts,
        expanded: bool,
    },
    CrewThread {
        captain_id: String,
        thread_id: String,
        title: String,
        status: ThreadStatus,
        needs_you: bool,
        has_unreads: bool,
        is_last: bool,
    },
    CrewPlaceholder {
        captain_id: String,
        text: String,
    },
    StandaloneHeader {
        count: usize,
        needs_you: usize,
        expanded: bool,
    },
    StandaloneThread {
        thread_id: String,
        title: String,
        status: ThreadStatus,
        needs_you: bool,
        has_unreads: bool,
        is_last: bool,
    },
}

impl TreeRow {
    /// Returns the thread ID represented by this row, if any.
    pub fn thread_id(&self) -> Option<&str> {
        match self {
            Self::Captain { captain_id, .. } => Some(captain_id.as_str()),
            Self::CrewThread { thread_id, .. } | Self::StandaloneThread { thread_id, .. } => {
                Some(thread_id.as_str())
            }
            Self::CrewPlaceholder { .. } | Self::StandaloneHeader { .. } => None,
        }
    }

    /// Returns the associated Captain ID for this row (for digest inspection).
    pub fn captain_id(&self) -> Option<&str> {
        match self {
            Self::Captain { captain_id, .. }
            | Self::CrewThread { captain_id, .. }
            | Self::CrewPlaceholder { captain_id, .. } => Some(captain_id.as_str()),
            Self::StandaloneHeader { .. } | Self::StandaloneThread { .. } => None,
        }
    }
}

/// State of the Captains & Crew Tree plus Standalone Threads group.
#[derive(Debug, Default)]
pub struct CrewTree {
    pub captains: Vec<Captain>,
    pub crew_by_captain: BTreeMap<String, Vec<Thread>>,
    pub crew_loaded: BTreeSet<String>,
    pub crew_loading: BTreeSet<String>,
    pub expanded_captains: BTreeSet<String>,
    pub standalone: Vec<Thread>,
    pub standalone_expanded: bool,
    pub initial_expansion_applied: bool,
    pub cursor: usize,
}

impl CrewTree {
    /// Creates an empty tree with all groups collapsed until initial snapshot expansion runs.
    pub fn new() -> Self {
        Self {
            standalone_expanded: false,
            initial_expansion_applied: false,
            ..Self::default()
        }
    }

    /// Returns the ID of the Captain with the most recent `last_activity_at` (or `updated_at`).
    pub fn latest_activity_captain_id(&self) -> Option<String> {
        let mut best: Option<(&str, &str)> = None;
        for cap in &self.captains {
            let activity = cap
                .last_activity_at
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or(cap.updated_at.as_str());
            if best.is_none_or(|(_, best_ts)| activity > best_ts) {
                best = Some((cap.id.as_str(), activity));
            }
        }
        best.map(|(id, _)| id.to_owned())
    }

    /// Replaces snapshot captains and merges snapshot threads by `thread.captain.jam_id`.
    ///
    /// On the very first snapshot containing Captains, expands ONLY the single Captain with
    /// the most recent `last_activity_at` (leaving every other Captain and `Standalone Threads`
    /// collapsed) and returns its ID. Subsequent refreshes preserve manual user toggles.
    pub fn apply_snapshot(
        &mut self,
        captains: Vec<Captain>,
        threads: Vec<Thread>,
    ) -> Option<String> {
        let captain_ids: BTreeSet<String> = captains.iter().map(|c| c.id.clone()).collect();
        let mut discovered_crew: BTreeMap<String, Vec<Thread>> = BTreeMap::new();
        let mut standalone = Vec::new();

        for thread in threads {
            if captain_ids.contains(&thread.id) {
                continue;
            }
            if let Some(ref cap) = thread.captain {
                if captain_ids.contains(&cap.jam_id) {
                    discovered_crew
                        .entry(cap.jam_id.clone())
                        .or_default()
                        .push(thread);
                } else {
                    standalone.push(thread);
                }
            } else {
                standalone.push(thread);
            }
        }

        // Merge discovered threads into crew buckets without discarding already-loaded crew.
        let mut next_crew: BTreeMap<String, Vec<Thread>> = BTreeMap::new();
        for cap in &captains {
            let mut merged: BTreeMap<String, Thread> = BTreeMap::new();
            let mut order: Vec<String> = Vec::new();
            if let Some(prev) = self.crew_by_captain.get(&cap.id) {
                for t in prev {
                    order.push(t.id.clone());
                    merged.insert(t.id.clone(), t.clone());
                }
            }
            if let Some(fresh) = discovered_crew.remove(&cap.id) {
                for t in fresh {
                    if !merged.contains_key(&t.id) {
                        order.push(t.id.clone());
                    }
                    merged.insert(t.id.clone(), t);
                }
            }
            let list: Vec<Thread> = order
                .into_iter()
                .filter_map(|id| merged.remove(&id))
                .collect();
            if !list.is_empty() {
                next_crew.insert(cap.id.clone(), list);
            }
        }

        self.captains = captains;
        self.crew_by_captain = next_crew;
        self.standalone = standalone;
        self.expanded_captains.retain(|id| captain_ids.contains(id));
        self.crew_loaded.retain(|id| captain_ids.contains(id));
        self.crew_loading.retain(|id| captain_ids.contains(id));

        let mut auto_expanded = None;
        if !self.initial_expansion_applied && !self.captains.is_empty() {
            self.initial_expansion_applied = true;
            self.standalone_expanded = false;
            self.expanded_captains.clear();
            if let Some(latest_id) = self.latest_activity_captain_id() {
                self.expanded_captains.insert(latest_id.clone());
                auto_expanded = Some(latest_id);
            }
        }

        self.clamp_cursor();
        auto_expanded
    }

    /// Records the authoritative crew list fetched from `GET /captains/{id}/crew`.
    pub fn apply_captain_crew(&mut self, captain_id: &str, crew: Vec<Thread>) {
        self.crew_loading.remove(captain_id);
        self.crew_loaded.insert(captain_id.to_owned());
        self.crew_by_captain.insert(captain_id.to_owned(), crew);
        self.clamp_cursor();
    }

    /// Marks a Captain crew fetch as failed so the loading placeholder clears cleanly.
    pub fn mark_crew_load_failed(&mut self, captain_id: &str) {
        self.crew_loading.remove(captain_id);
    }

    /// Inserts or updates a single thread record in place (from live SSE or refetch).
    pub fn update_thread(&mut self, thread: &Thread) {
        if let Some(cap) = self.captains.iter_mut().find(|c| c.id == thread.id) {
            cap.status.clone_from(&thread.status);
            cap.needs_you = thread.needs_you;
            cap.ask.clone_from(&thread.ask);
            cap.title.clone_from(&thread.title);
            cap.usage = thread.usage.clone();
            cap.has_unreads = thread.has_unreads;
            cap.last_model_id.clone_from(&thread.last_model_id);
            cap.updated_at.clone_from(&thread.updated_at);
            return;
        }

        for crew in self.crew_by_captain.values_mut() {
            if let Some(existing) = crew.iter_mut().find(|t| t.id == thread.id) {
                *existing = thread.clone();
                return;
            }
        }

        if let Some(existing) = self.standalone.iter_mut().find(|t| t.id == thread.id) {
            *existing = thread.clone();
            return;
        }

        if let Some(ref cap) = thread.captain
            && self.captains.iter().any(|c| c.id == cap.jam_id)
        {
            self.crew_by_captain
                .entry(cap.jam_id.clone())
                .or_default()
                .insert(0, thread.clone());
            return;
        }
        self.standalone.insert(0, thread.clone());
    }

    /// Looks up cached `Thread` metadata for any visible Captain, crew, or standalone thread.
    pub fn find_thread(&self, thread_id: &str) -> Option<Thread> {
        if let Some(cap) = self.captains.iter().find(|c| c.id == thread_id) {
            return Some(captain_as_thread(cap));
        }
        for crew in self.crew_by_captain.values() {
            if let Some(t) = crew.iter().find(|t| t.id == thread_id) {
                return Some(t.clone());
            }
        }
        self.standalone.iter().find(|t| t.id == thread_id).cloned()
    }

    /// Returns the Captain name for a Captain ID, if present.
    pub fn captain_name(&self, captain_id: &str) -> Option<&str> {
        self.captains
            .iter()
            .find(|c| c.id == captain_id)
            .map(|c| c.name.as_str())
    }

    /// Returns every unique visible thread across Captains, loaded crew, and standalone threads.
    ///
    /// Deduplicates by `thread.id` so a Captain thread is never double-counted.
    pub fn all_visible_threads(&self) -> Vec<Thread> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();

        for cap in &self.captains {
            if seen.insert(cap.id.clone()) {
                out.push(captain_as_thread(cap));
            }
            if let Some(crew) = self.crew_by_captain.get(&cap.id) {
                for t in crew {
                    if seen.insert(t.id.clone()) {
                        out.push(t.clone());
                    }
                }
            }
        }
        for t in &self.standalone {
            if seen.insert(t.id.clone()) {
                out.push(t.clone());
            }
        }

        out
    }

    /// Flattens the Captains, expanded crew subtrees, and Standalone group into display rows.
    pub fn rows(&self) -> Vec<TreeRow> {
        let mut rows = Vec::new();

        for cap in &self.captains {
            let crew = self
                .crew_by_captain
                .get(&cap.id)
                .map_or(&[][..], Vec::as_slice);
            let loaded = self.crew_loaded.contains(&cap.id);
            let expanded = self.expanded_captains.contains(&cap.id);
            let badges = captain_badges(cap, crew, loaded);

            rows.push(TreeRow::Captain {
                captain_id: cap.id.clone(),
                name: sanitize_single_line(&cap.name),
                avatar: cap.avatar.clone(),
                status: cap.status.clone(),
                badges,
                expanded,
            });

            if expanded {
                if crew.is_empty() {
                    let msg = if self.crew_loading.contains(&cap.id) {
                        "loading crew…".to_owned()
                    } else {
                        "(no crew threads)".to_owned()
                    };
                    rows.push(TreeRow::CrewPlaceholder {
                        captain_id: cap.id.clone(),
                        text: msg,
                    });
                } else {
                    let last_idx = crew.len() - 1;
                    for (idx, t) in crew.iter().enumerate() {
                        rows.push(TreeRow::CrewThread {
                            captain_id: cap.id.clone(),
                            thread_id: t.id.clone(),
                            title: thread_display_title(t),
                            status: t.status.clone(),
                            needs_you: t.needs_you,
                            has_unreads: t.has_unreads,
                            is_last: idx == last_idx,
                        });
                    }
                }
            }
        }

        if !self.standalone.is_empty() || self.captains.is_empty() {
            let needs_you = self.standalone.iter().filter(|t| t.needs_you).count();
            rows.push(TreeRow::StandaloneHeader {
                count: self.standalone.len(),
                needs_you,
                expanded: self.standalone_expanded,
            });
            if self.standalone_expanded {
                let last_idx = self.standalone.len().saturating_sub(1);
                for (idx, t) in self.standalone.iter().enumerate() {
                    rows.push(TreeRow::StandaloneThread {
                        thread_id: t.id.clone(),
                        title: thread_display_title(t),
                        status: t.status.clone(),
                        needs_you: t.needs_you,
                        has_unreads: t.has_unreads,
                        is_last: idx == last_idx,
                    });
                }
            }
        }

        rows
    }

    /// Returns the row currently under the tree cursor.
    pub fn selected_row(&self) -> Option<TreeRow> {
        let rows = self.rows();
        rows.get(self.cursor).cloned()
    }

    /// Moves the cursor to the row matching `thread_id`, if visible.
    pub fn focus_thread_row(&mut self, thread_id: &str) -> bool {
        let rows = self.rows();
        if let Some(pos) = rows.iter().position(|r| r.thread_id() == Some(thread_id)) {
            self.cursor = pos;
            return true;
        }
        false
    }

    /// Expands a Captain row and returns `true` when its crew should be fetched lazily.
    pub fn expand_captain(&mut self, captain_id: &str) -> bool {
        self.expanded_captains.insert(captain_id.to_owned());
        self.request_crew_load(captain_id)
    }

    /// Marks a Captain's crew as loading if it has not been fetched yet, without changing expansion.
    pub fn request_crew_load(&mut self, captain_id: &str) -> bool {
        if !self.crew_loaded.contains(captain_id) && !self.crew_loading.contains(captain_id) {
            self.crew_loading.insert(captain_id.to_owned());
            return true;
        }
        false
    }

    /// Collapses a Captain row and keeps the cursor within bounds.
    pub fn collapse_captain(&mut self, captain_id: &str) {
        self.expanded_captains.remove(captain_id);
        self.clamp_cursor();
    }

    /// Clamps the tree cursor to the current flattened row count.
    pub fn clamp_cursor(&mut self) {
        let count = self.rows().len();
        if count == 0 {
            self.cursor = 0;
        } else if self.cursor >= count {
            self.cursor = count - 1;
        }
    }
}

/// Converts a `Captain` into an equivalent `Thread` for 0ms live chat pre-seeding.
pub fn captain_as_thread(cap: &Captain) -> Thread {
    Thread {
        id: cap.id.clone(),
        project_id: cap.project_id.clone(),
        author_id: cap.author_id.clone(),
        previous_author_id: cap.previous_author_id.clone(),
        title: cap.title.clone().or_else(|| Some(cap.name.clone())),
        title_custom: cap.title_custom,
        status: cap.status.clone(),
        archived: cap.archived,
        last_model_id: cap.last_model_id.clone(),
        model_default: cap.model_default.clone(),
        queued_at: cap.queued_at.clone(),
        linear_issue: cap.linear_issue.clone(),
        pull_request_author: cap.pull_request_author.clone(),
        usage: cap.usage.clone(),
        created_at: cap.created_at.clone(),
        updated_at: cap.updated_at.clone(),
        last_activity_at: cap.last_activity_at.clone(),
        has_unreads: cap.has_unreads,
        mention_count: cap.mention_count,
        owed: cap.owed,
        needs_you: cap.needs_you,
        ask: cap.ask.clone(),
        crew_needs_you: cap.crew_needs_you,
        participated: cap.participated,
        crew_mention_count: cap.crew_mention_count,
        captain: cap.captain.clone(),
        crew_count: cap.crew_count,
        member: cap.member,
        subscribed: cap.subscribed,
        personal: cap.personal,
        visibility: cap.visibility.clone(),
    }
}

/// Inputs required to render the Captains & Crew sidebar with mini avatar thumbnails
/// and the optional lower-left Capy mascot.
pub struct TreeRenderCtx<'a> {
    pub tree: &'a CrewTree,
    pub active_thread_id: Option<&'a str>,
    pub focused: bool,
    pub density: UiDensity,
    pub avatar_cache: &'a mut ImageCache,
    pub image_mode: ImageMode,
    pub image_config: ImageConfig,
    pub viewport_cols: u16,
    pub occluding_rects: &'a [Rect],
    pub theme: Theme,
}

/// Output metadata emitted by [`render_tree`].
#[derive(Debug, Default)]
pub struct TreeRenderOutput {
    pub hit_rows: Vec<TreeHitRow>,
    pub excluded_rects: Vec<Rect>,
    pub avatar_image_requests: Vec<(String, String)>,
    pub links: Vec<LinkSpan>,
    pub hit_links: Vec<(Rect, String)>,
}

/// Renders the borderless Captains & indented Crew Tree rail into `area`, including
/// 2x1 Captain avatar thumbnails (when decoded) and the lower-left Capy mascot when
/// at least 7 spare vertical rows remain.
struct ThumbSlot {
    key: String,
    url: String,
    tint: Option<(u8, u8, u8)>,
}

#[allow(clippy::too_many_lines)]
pub fn render_tree(
    frame: &mut Frame<'_>,
    area: Rect,
    ctx: &mut TreeRenderCtx<'_>,
) -> TreeRenderOutput {
    let mut out = TreeRenderOutput::default();
    if area.width < 4 || area.height < 2 {
        return out;
    }

    let theme = ctx.theme;
    let pad_x = u16::from(area.width >= 16);
    let padded = Rect::new(
        area.x.saturating_add(pad_x),
        area.y,
        area.width.saturating_sub(pad_x.saturating_mul(2)),
        area.height,
    );
    let header_gap = u16::from(ctx.density == UiDensity::Comfortable && padded.height >= 8);
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1 + header_gap), Constraint::Min(1)])
        .split(padded);

    let title_style = if ctx.focused {
        theme.accent_style().add_modifier(Modifier::BOLD)
    } else {
        theme.subtle_text().add_modifier(Modifier::BOLD)
    };
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!("Captains & Crew ({})", ctx.tree.captains.len()),
            title_style,
        ))),
        Rect::new(chunks[0].x, chunks[0].y, chunks[0].width, 1),
    );

    let inner = chunks[1];
    if inner.width == 0 || inner.height == 0 {
        return out;
    }

    let rows = ctx.tree.rows();
    if rows.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "No captains or threads.",
                theme.dim(),
            ))),
            inner,
        );
        render_sidebar_mascot(frame, inner, 1, theme, &mut out);
        return out;
    }

    let protocol = select_image_protocol(
        ctx.image_mode,
        ctx.image_config.caps,
        ctx.image_config.osc_policy,
        ctx.viewport_cols,
    );

    let max_cols = usize::from(inner.width);
    let group_gaps = ctx.density == UiDensity::Comfortable && inner.height >= 8;
    let mut lines: Vec<Line<'static>> = Vec::with_capacity(rows.len() + 4);
    let mut line_to_row: Vec<Option<usize>> = Vec::with_capacity(rows.len() + 4);
    let mut line_thumb: Vec<Option<ThumbSlot>> = Vec::with_capacity(rows.len() + 4);
    let mut cursor_line_idx = 0usize;

    for (idx, row) in rows.iter().enumerate() {
        if group_gaps
            && idx > 0
            && matches!(
                row,
                TreeRow::Captain { .. } | TreeRow::StandaloneHeader { .. }
            )
        {
            lines.push(Line::default());
            line_to_row.push(None);
            line_thumb.push(None);
        }
        if idx == ctx.tree.cursor {
            cursor_line_idx = lines.len();
        }
        let selected = idx == ctx.tree.cursor;
        let active = row.thread_id().is_some() && row.thread_id() == ctx.active_thread_id;

        let thumb_info = if protocol != ImageProtocol::Off
            && inner.width >= 10
            && let TreeRow::Captain {
                captain_id, avatar, ..
            } = row
            && let Some(url) = avatar
                .as_ref()
                .and_then(|av| av.image.as_deref())
                .map(str::trim)
                .filter(|u| !u.is_empty())
        {
            Some(ThumbSlot {
                key: format!("avatar:{captain_id}:{url}"),
                url: url.to_owned(),
                tint: captain_avatar_rgb(avatar.as_ref()),
            })
        } else {
            None
        };

        let thumb_ready = thumb_info.as_ref().is_some_and(|slot| {
            matches!(
                ctx.avatar_cache.status(&slot.key),
                ImageStatus::Ready { .. }
            )
        });

        let line = format_tree_row(row, active, thumb_ready, max_cols, theme);
        lines.push(if selected && ctx.focused {
            line.style(theme.selected_row())
        } else if selected {
            line.style(theme.text().add_modifier(Modifier::BOLD))
        } else {
            line
        });
        line_to_row.push(Some(idx));
        line_thumb.push(thumb_info);
    }

    let visible_height = usize::from(inner.height);
    let scroll_top = if cursor_line_idx >= visible_height {
        cursor_line_idx + 1 - visible_height
    } else {
        0
    };
    let start = scroll_top.min(lines.len());
    let end = (start + visible_height).min(lines.len());
    let slice = &lines[start..end];
    frame.render_widget(Paragraph::new(slice.to_vec()), inner);

    for (vis_idx, line_idx) in (start..end).enumerate() {
        let row_y = inner.y.saturating_add(u16::try_from(vis_idx).unwrap_or(0));
        if let Some(row_idx) = line_to_row[line_idx] {
            let row_rect = Rect::new(inner.x, row_y, inner.width, 1);
            let glyph_rect = Rect::new(inner.x, row_y, inner.width.min(3), 1);
            out.hit_rows.push(TreeHitRow {
                rect: row_rect,
                glyph_rect,
                row_idx,
            });
        }
        if let Some(ref slot) = line_thumb[line_idx] {
            match ctx.avatar_cache.status(&slot.key) {
                ImageStatus::Idle => {
                    if !out
                        .avatar_image_requests
                        .iter()
                        .any(|(k, _)| k == &slot.key)
                    {
                        out.avatar_image_requests
                            .push((slot.key.clone(), slot.url.clone()));
                    }
                }
                ImageStatus::Ready { .. } => {
                    let thumb_x = inner.x.saturating_add(3);
                    let thumb_rect = Rect::new(thumb_x, row_y, 2, 1);
                    if thumb_x.saturating_add(2) <= inner.x.saturating_add(inner.width)
                        && !ctx.occluding_rects.iter().any(|r| r.intersects(thumb_rect))
                    {
                        if protocol == ImageProtocol::Dither {
                            if let Some(decoded) = ctx.avatar_cache.get_decoded(&slot.key) {
                                dither::render_bayer_braille_image(
                                    frame,
                                    thumb_rect,
                                    &decoded,
                                    theme.with_captain_tint(slot.tint),
                                );
                                out.excluded_rects.push(thumb_rect);
                            }
                        } else if let Some(sliced) = ctx.avatar_cache.get_or_encode_sliced(
                            &slot.key,
                            protocol,
                            Size::new(2, 1),
                            ctx.image_config.font_size,
                            ctx.image_config.caps.is_tmux,
                        ) {
                            render_sliced_image(frame, thumb_rect, sliced, 0, 0);
                            out.excluded_rects.push(thumb_rect);
                        }
                    }
                }
                ImageStatus::Loading | ImageStatus::Failed(_) | ImageStatus::TooLarge => {}
            }
        }
    }

    let used_rows = end.saturating_sub(start);
    render_sidebar_mascot(frame, inner, used_rows, theme, &mut out);
    out
}

/// Renders the compact lower-left Braille Capy head mascot + `capy.ai` micro-caption
/// ONLY when at least [`CAPY_MASCOT_MIN_SPARE_ROWS`] (7) empty vertical rows remain below the tree.
fn render_sidebar_mascot(
    frame: &mut Frame<'_>,
    inner: Rect,
    used_rows: usize,
    theme: Theme,
    out: &mut TreeRenderOutput,
) {
    let visible_height = usize::from(inner.height);
    let spare_rows = visible_height.saturating_sub(used_rows);
    if spare_rows < CAPY_MASCOT_MIN_SPARE_ROWS || inner.width < CAPY_MASCOT_WIDTH {
        return;
    }

    let mascot_y = inner
        .y
        .saturating_add(inner.height.saturating_sub(CAPY_MASCOT_HEIGHT));
    let mascot_x = inner
        .x
        .saturating_add(inner.width.saturating_sub(CAPY_MASCOT_WIDTH) / 2);
    let mascot_rect = Rect::new(mascot_x, mascot_y, CAPY_MASCOT_WIDTH, CAPY_MASCOT_HEIGHT);

    let mascot_style = theme.dim();
    let caption = "capy.ai";
    let cap_pad = usize::from(CAPY_MASCOT_WIDTH).saturating_sub(caption.len()) / 2;
    let caption_line = Line::from(vec![
        Span::raw(" ".repeat(cap_pad)),
        Span::styled(caption, theme.subtle_text()),
    ]);

    let mut mascot_lines: Vec<Line<'static>> = CAPY_MASCOT_BRAILLE
        .iter()
        .map(|row| Line::from(Span::styled(*row, mascot_style)))
        .collect();
    mascot_lines.push(caption_line);

    frame.render_widget(Paragraph::new(mascot_lines), mascot_rect);

    out.hit_links
        .push((mascot_rect, CAPY_THREADS_URL.to_owned()));
    for dy in 0..CAPY_MASCOT_HEIGHT {
        if let Ok(span) = LinkSpan::new(
            mascot_x,
            mascot_y.saturating_add(dy),
            CAPY_MASCOT_WIDTH,
            CAPY_THREADS_URL,
        ) {
            out.links.push(span.with_id("sidebar-capy-mascot"));
        }
    }
}

#[allow(clippy::too_many_lines)]
fn format_tree_row(
    row: &TreeRow,
    active: bool,
    has_thumb: bool,
    max_cols: usize,
    theme: Theme,
) -> Line<'static> {
    let active_mark = if active { "▶" } else { " " };
    match row {
        TreeRow::Captain {
            name,
            avatar,
            status,
            badges,
            expanded,
            ..
        } => {
            let twisty = if badges.crew_count == 0 && !expanded {
                "·"
            } else if *expanded {
                "▾"
            } else {
                "▸"
            };
            let cap_theme = theme.with_captain_tint(captain_avatar_rgb(avatar.as_ref()));
            let (badge_glyph, badge_style) = if has_thumb {
                ("  ".to_owned(), Style::default())
            } else {
                captain_avatar_badge(name, avatar.as_ref(), cap_theme)
            };
            let (dot, dot_style) = cap_theme.thread_status_dot(status, badges.self_needs_you);
            let crew_suffix = if badges.crew_count > 0 {
                format!(" ({})", badges.crew_count)
            } else {
                String::new()
            };
            let attn_suffix = if badges.total_attention > 0 {
                format!(" !{}", badges.total_attention)
            } else {
                String::new()
            };
            let badge_cols = badge_glyph.chars().count();
            let reserved =
                6 + badge_cols + crew_suffix.chars().count() + attn_suffix.chars().count();
            let label = truncate_chars(name, max_cols.saturating_sub(reserved).max(4));

            let mut spans = vec![
                Span::styled(active_mark, cap_theme.effective_accent_style()),
                Span::styled(format!("{twisty} "), theme.dim()),
                Span::styled(badge_glyph, badge_style),
                Span::raw(" "),
                Span::styled(dot, dot_style),
                Span::raw(" "),
                Span::styled(label, theme.text().add_modifier(Modifier::BOLD)),
            ];
            if !crew_suffix.is_empty() {
                spans.push(Span::styled(crew_suffix, theme.dim()));
            }
            if !attn_suffix.is_empty() {
                spans.push(Span::styled(
                    attn_suffix,
                    theme.warning().add_modifier(Modifier::BOLD),
                ));
            }
            Line::from(spans)
        }
        TreeRow::CrewThread {
            title,
            status,
            needs_you,
            has_unreads,
            is_last,
            ..
        }
        | TreeRow::StandaloneThread {
            title,
            status,
            needs_you,
            has_unreads,
            is_last,
            ..
        } => {
            let branch = if *is_last { "└─" } else { "├─" };
            let (dot, dot_style) = theme.thread_status_dot(status, *needs_you);
            let badge = if *needs_you {
                " [!]"
            } else if *has_unreads {
                " •"
            } else {
                ""
            };
            let reserved = 7 + badge.chars().count();
            let label = truncate_chars(title, max_cols.saturating_sub(reserved).max(4));

            let mut spans = vec![
                Span::styled(active_mark, theme.accent_style()),
                Span::styled(format!(" {branch} "), theme.dim()),
                Span::styled(dot, dot_style),
                Span::raw(" "),
                Span::styled(label, theme.text()),
            ];
            if *needs_you {
                spans.push(Span::styled(
                    badge,
                    theme.warning().add_modifier(Modifier::BOLD),
                ));
            } else if *has_unreads {
                spans.push(Span::styled(badge, theme.accent_style()));
            }
            Line::from(spans)
        }
        TreeRow::CrewPlaceholder { text, .. } => Line::from(vec![
            Span::raw("  "),
            Span::styled("└─ ", theme.dim()),
            Span::styled(
                truncate_chars(text, max_cols.saturating_sub(5).max(4)),
                theme.dim(),
            ),
        ]),
        TreeRow::StandaloneHeader {
            count,
            needs_you,
            expanded,
        } => {
            let twisty = if *expanded { "▾" } else { "▸" };
            let mut spans = vec![
                Span::raw(" "),
                Span::styled(format!("{twisty} "), theme.dim()),
                Span::styled(
                    format!("Standalone Threads ({count})"),
                    theme.dim().add_modifier(Modifier::BOLD),
                ),
            ];
            if *needs_you > 0 {
                spans.push(Span::styled(
                    format!(" !{needs_you}"),
                    theme.warning().add_modifier(Modifier::BOLD),
                ));
            }
            Line::from(spans)
        }
    }
}

fn thread_display_title(t: &Thread) -> String {
    t.title
        .as_deref()
        .map(sanitize_single_line)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| short_id(&t.id))
}
