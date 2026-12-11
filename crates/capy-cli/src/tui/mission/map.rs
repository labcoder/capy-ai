//! View 4 — Interactive Project -> Captain -> Crew Topology Flowchart (`[4] Map`).
//!
//! Renders a calm, transparent 3-column node-and-edge topology flowchart on wide
//! viewports (`>= 80` cols) with smooth orthogonal Unicode edge connectors, and
//! collapses cleanly into a vertical indented flow tree on narrow (`< 80` col)
//! viewports down to `40x14`. All data comes strictly from live API snapshots.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use capy_api::models::{Captain, CaptainAvatar, Project, Thread, ThreadStatus};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::term::sanitize::sanitize_single_line;
use crate::tui::mission::tree::{CaptainBadgeCounts, CrewTree, captain_badges};
use crate::tui::state::short_id;
use crate::tui::theme::{Theme, captain_avatar_badge, captain_avatar_rgb};
use crate::tui::widgets::header::truncate_chars;
use crate::tui::widgets::{NARROW_BREAKPOINT, render_h_hairline};

/// Active column focus inside the 3-column Topology Map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MapColumn {
    #[default]
    Projects,
    Captains,
    Crew,
}

impl MapColumn {
    /// Moves focus one column left, clamping at `Projects`.
    #[must_use]
    pub const fn prev(self) -> Self {
        match self {
            Self::Projects | Self::Captains => Self::Projects,
            Self::Crew => Self::Captains,
        }
    }

    /// Moves focus one column right, clamping at `Crew`.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Projects => Self::Captains,
            Self::Captains | Self::Crew => Self::Crew,
        }
    }

    /// Zero-based column index (`0..=2`).
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Projects => 0,
            Self::Captains => 1,
            Self::Crew => 2,
        }
    }
}

/// Interactive state for View 4 (`[4] Map`).
#[derive(Debug, Clone, Default)]
pub struct MapState {
    pub focused_col: MapColumn,
    pub project_idx: usize,
    pub captain_idx: usize,
    pub crew_idx: usize,
    pub project_scroll: usize,
    pub captain_scroll: usize,
    pub crew_scroll: usize,
}

impl MapState {
    /// Clamps selection indices and scroll offsets against `topology`.
    pub fn clamp(&mut self, topology: &MapTopology) {
        self.project_idx = clamp_idx(self.project_idx, topology.projects.len());
        self.captain_idx = clamp_idx(self.captain_idx, topology.captains.len());
        self.crew_idx = clamp_idx(self.crew_idx, topology.crew.len());
        self.project_scroll = clamp_idx(self.project_scroll, topology.projects.len());
        self.captain_scroll = clamp_idx(self.captain_scroll, topology.captains.len());
        self.crew_scroll = clamp_idx(self.crew_scroll, topology.crew.len());
    }

    /// Moves selection vertically within `col` by `delta`, resetting downstream columns.
    pub fn step_column(&mut self, col: MapColumn, delta: isize, topology: &MapTopology) {
        match col {
            MapColumn::Projects => {
                let len = topology.projects.len();
                if len == 0 {
                    return;
                }
                let next = step_index(self.project_idx, delta, len);
                if next != self.project_idx {
                    self.project_idx = next;
                    self.captain_idx = 0;
                    self.captain_scroll = 0;
                    self.crew_idx = 0;
                    self.crew_scroll = 0;
                }
            }
            MapColumn::Captains => {
                let len = topology.captains.len();
                if len == 0 {
                    return;
                }
                let next = step_index(self.captain_idx, delta, len);
                if next != self.captain_idx {
                    self.captain_idx = next;
                    self.crew_idx = 0;
                    self.crew_scroll = 0;
                }
            }
            MapColumn::Crew => {
                let len = topology.crew.len();
                if len == 0 {
                    return;
                }
                self.crew_idx = step_index(self.crew_idx, delta, len);
            }
        }
    }

    /// Jumps to the top or bottom node in the focused column.
    pub fn jump_focused(&mut self, top: bool, topology: &MapTopology) {
        let len = match self.focused_col {
            MapColumn::Projects => topology.projects.len(),
            MapColumn::Captains => topology.captains.len(),
            MapColumn::Crew => topology.crew.len(),
        };
        if len == 0 {
            return;
        }
        let target = if top { 0 } else { len - 1 };
        match self.focused_col {
            MapColumn::Projects => {
                if self.project_idx != target {
                    self.project_idx = target;
                    self.captain_idx = 0;
                    self.captain_scroll = 0;
                    self.crew_idx = 0;
                    self.crew_scroll = 0;
                }
            }
            MapColumn::Captains => {
                if self.captain_idx != target {
                    self.captain_idx = target;
                    self.crew_idx = 0;
                    self.crew_scroll = 0;
                }
            }
            MapColumn::Crew => {
                self.crew_idx = target;
            }
        }
    }

    /// Keeps each column's selected card inside the visible viewport window.
    fn sync_scrolls(&mut self, visible_slots: usize, topology: &MapTopology) {
        let slots = visible_slots.max(1);
        keep_visible(
            &mut self.project_scroll,
            self.project_idx,
            topology.projects.len(),
            slots,
        );
        keep_visible(
            &mut self.captain_scroll,
            self.captain_idx,
            topology.captains.len(),
            slots,
        );
        keep_visible(
            &mut self.crew_scroll,
            self.crew_idx,
            topology.crew.len(),
            slots,
        );
    }
}

/// Hit-tested node identity inside View 4 (`[4] Map`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MapNodeKind {
    Project {
        index: usize,
    },
    Captain {
        index: usize,
        captain_id: Option<String>,
    },
    Crew {
        index: usize,
        thread_id: String,
    },
}

/// Clickable node bounding rectangle populated during `render_map`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapHitNode {
    pub rect: Rect,
    pub kind: MapNodeKind,
}

/// Render outputs consumed by `MissionHitMap`.
#[derive(Debug, Default)]
pub struct MapRenderOut {
    pub col_rects: [Rect; 3],
    pub nodes: Vec<MapHitNode>,
}

/// Column 1 node representing one live Project (or optional `All / Unassigned` bucket).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapProjectNode {
    pub id: Option<String>,
    pub code: String,
    pub name: String,
    pub captain_count: usize,
    pub thread_count: usize,
    pub working_count: usize,
    pub needs_you_count: usize,
}

/// Column 2 node representing one live Captain (or optional `Standalone` virtual group).
#[derive(Debug, Clone, PartialEq)]
pub struct MapCaptainNode {
    pub captain_id: Option<String>,
    pub name: String,
    pub avatar: Option<CaptainAvatar>,
    pub status: ThreadStatus,
    pub badges: CaptainBadgeCounts,
    pub model_short: Option<String>,
    pub total_credits: f64,
    pub ask_text: Option<String>,
    pub crew_loaded: bool,
    pub crew_loading: bool,
}

/// Column 3 node representing one live Crew thread or Standalone thread.
#[derive(Debug, Clone, PartialEq)]
pub struct MapCrewNode {
    pub thread_id: String,
    pub captain_id: Option<String>,
    pub title: String,
    pub status: ThreadStatus,
    pub needs_you: bool,
    pub has_unreads: bool,
    pub total_credits: f64,
    pub model_short: Option<String>,
    pub ask_text: Option<String>,
    pub subagent_count: usize,
}

/// Complete live Project -> Captain -> Crew topology slice for the current selection.
#[derive(Debug, Clone, Default)]
pub struct MapTopology {
    pub projects: Vec<MapProjectNode>,
    pub selected_project: usize,
    pub captains: Vec<MapCaptainNode>,
    pub selected_captain: usize,
    pub crew: Vec<MapCrewNode>,
    pub selected_crew: usize,
}

impl MapTopology {
    /// Returns the currently selected Captain's `(id, name)`, if a real Captain is selected.
    pub fn selected_captain_target(&self) -> Option<(String, String)> {
        let cap = self.captains.get(self.selected_captain)?;
        let id = cap.captain_id.as_ref()?;
        Some((id.clone(), cap.name.clone()))
    }

    /// Returns the thread ID represented by the currently focused column & node, if any.
    pub fn focused_thread_id(&self, col: MapColumn) -> Option<String> {
        match col {
            MapColumn::Projects => None,
            MapColumn::Captains => self
                .captains
                .get(self.selected_captain)
                .and_then(|c| c.captain_id.clone()),
            MapColumn::Crew => self
                .crew
                .get(self.selected_crew)
                .map(|t| t.thread_id.clone()),
        }
    }
}

/// Builds the live Project -> Captain -> Crew topology strictly from snapshot data.
#[allow(clippy::too_many_lines)]
pub fn build_map_topology(
    projects: &[Project],
    tree: &CrewTree,
    project_label: Option<&str>,
    active_thread_subagents: Option<(&str, usize)>,
    state: &MapState,
) -> MapTopology {
    let known_project_ids: BTreeSet<&str> = projects.iter().map(|p| p.id.as_str()).collect();
    let captain_project: BTreeMap<&str, Option<&str>> = tree
        .captains
        .iter()
        .map(|c| (c.id.as_str(), c.project_id.as_deref()))
        .collect();

    // Resolve each Captain and visible thread into its canonical Project bucket key.
    let resolve_bucket = |raw_pid: Option<&str>| -> Option<String> {
        match raw_pid {
            Some(pid) if known_project_ids.is_empty() || known_project_ids.contains(pid) => {
                Some(pid.to_owned())
            }
            _ => None,
        }
    };

    let mut project_specs: Vec<(Option<String>, String, String)> = Vec::new();
    let mut seen_keys: BTreeSet<Option<String>> = BTreeSet::new();

    for proj in projects {
        let key = Some(proj.id.clone());
        if seen_keys.insert(key.clone()) {
            project_specs.push((key, proj.code.clone(), proj.name.clone()));
        }
    }

    // When `GET /projects` has not arrived yet, synthesize real buckets from snapshot project IDs
    // so the map renders immediately with zero flicker and upgrades once `OverviewLoaded` lands.
    if projects.is_empty() {
        let mut synthetic_ids: Vec<String> = Vec::new();
        for cap in &tree.captains {
            if let Some(pid) = cap.project_id.as_deref()
                && !synthetic_ids.iter().any(|s| s == pid)
            {
                synthetic_ids.push(pid.to_owned());
            }
        }
        for t in &tree.standalone {
            if let Some(pid) = t.project_id.as_deref()
                && !synthetic_ids.iter().any(|s| s == pid)
            {
                synthetic_ids.push(pid.to_owned());
            }
        }
        let parsed_label = if synthetic_ids.len() == 1 {
            project_label.and_then(split_project_label)
        } else {
            None
        };
        for pid in synthetic_ids {
            let key = Some(pid.clone());
            if seen_keys.insert(key.clone()) {
                let (code, name) = parsed_label.clone().unwrap_or_else(|| {
                    let raw_code = pid.strip_prefix("proj_").unwrap_or(&pid);
                    let code: String = raw_code
                        .chars()
                        .filter(char::is_ascii_alphanumeric)
                        .take(8)
                        .collect::<String>()
                        .to_ascii_uppercase();
                    let code = if code.is_empty() {
                        "PROJ".to_owned()
                    } else {
                        code
                    };
                    (code, short_id(&pid))
                });
                project_specs.push((key, code, name));
            }
        }
    }

    // Include `All / Unassigned` ONLY when any Captain (or orphaned standalone thread with no
    // projects at all) has no matching project.
    let has_unassigned_captain = tree
        .captains
        .iter()
        .any(|c| resolve_bucket(c.project_id.as_deref()).is_none());
    let has_unassigned_standalone = tree
        .standalone
        .iter()
        .any(|t| resolve_bucket(t.project_id.as_deref()).is_none());
    if has_unassigned_captain || has_unassigned_standalone {
        project_specs.push((None, "UNASSIGNED".to_owned(), "All / Unassigned".to_owned()));
    }

    // Aggregate per-project Captain and unique thread metrics.
    let mut cap_counts: BTreeMap<Option<String>, usize> = BTreeMap::new();
    for cap in &tree.captains {
        let key = resolve_bucket(cap.project_id.as_deref());
        *cap_counts.entry(key).or_insert(0) += 1;
    }

    let mut thread_counts: BTreeMap<Option<String>, (usize, usize, usize)> = BTreeMap::new();
    for thread in tree.all_visible_threads() {
        let raw_pid = thread.project_id.as_deref().or_else(|| {
            thread
                .captain
                .as_ref()
                .and_then(|c| captain_project.get(c.jam_id.as_str()).copied().flatten())
        });
        let key = resolve_bucket(raw_pid);
        let entry = thread_counts.entry(key).or_insert((0, 0, 0));
        entry.0 += 1;
        if matches!(thread.status, ThreadStatus::Working | ThreadStatus::Waiting) {
            entry.1 += 1;
        }
        if thread.needs_you {
            entry.2 += 1;
        }
    }

    let project_nodes: Vec<MapProjectNode> = project_specs
        .into_iter()
        .map(|(id, code, name)| {
            let captain_count = cap_counts.get(&id).copied().unwrap_or(0);
            let (thread_count, working_count, needs_you_count) =
                thread_counts.get(&id).copied().unwrap_or((0, 0, 0));
            MapProjectNode {
                id,
                code,
                name,
                captain_count,
                thread_count,
                working_count,
                needs_you_count,
            }
        })
        .collect();

    let selected_project = clamp_idx(state.project_idx, project_nodes.len());
    let selected_project_key = project_nodes.get(selected_project).map(|p| p.id.clone());

    // Column 2: Captains belonging to the selected Project (+ optional Standalone group).
    let mut captain_nodes: Vec<MapCaptainNode> = Vec::new();
    let mut standalone_for_project: Vec<&Thread> = Vec::new();

    if let Some(target_key) = selected_project_key.as_ref() {
        for cap in &tree.captains {
            if &resolve_bucket(cap.project_id.as_deref()) == target_key {
                captain_nodes.push(build_captain_node(cap, tree));
            }
        }
        for t in &tree.standalone {
            if &resolve_bucket(t.project_id.as_deref()) == target_key {
                standalone_for_project.push(t);
            }
        }
    }

    if !standalone_for_project.is_empty() {
        let needs_you_count = standalone_for_project
            .iter()
            .filter(|t| t.needs_you)
            .count();
        let any_working = standalone_for_project
            .iter()
            .any(|t| matches!(t.status, ThreadStatus::Working | ThreadStatus::Waiting));
        let status = if any_working {
            ThreadStatus::Working
        } else {
            ThreadStatus::Idle
        };
        let total_credits: f64 = standalone_for_project
            .iter()
            .map(|t| t.usage.total_credits)
            .sum();
        captain_nodes.push(MapCaptainNode {
            captain_id: None,
            name: "Standalone".to_owned(),
            avatar: None,
            status,
            badges: CaptainBadgeCounts {
                self_needs_you: false,
                crew_needs_you: needs_you_count,
                total_attention: needs_you_count,
                crew_count: standalone_for_project.len(),
            },
            model_short: None,
            total_credits,
            ask_text: None,
            crew_loaded: true,
            crew_loading: false,
        });
    }

    let selected_captain = clamp_idx(state.captain_idx, captain_nodes.len());

    // Column 3: Crew threads for the selected Captain (or Standalone threads for Standalone).
    let crew_nodes: Vec<MapCrewNode> = match captain_nodes.get(selected_captain) {
        Some(cap_node) => match cap_node.captain_id.as_deref() {
            Some(cap_id) => tree
                .crew_by_captain
                .get(cap_id)
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .map(|t| build_crew_node(t, Some(cap_id), active_thread_subagents))
                .collect(),
            None => standalone_for_project
                .iter()
                .map(|t| build_crew_node(t, None, active_thread_subagents))
                .collect(),
        },
        None => Vec::new(),
    };

    let selected_crew = clamp_idx(state.crew_idx, crew_nodes.len());

    MapTopology {
        projects: project_nodes,
        selected_project,
        captains: captain_nodes,
        selected_captain,
        crew: crew_nodes,
        selected_crew,
    }
}

fn build_captain_node(cap: &Captain, tree: &CrewTree) -> MapCaptainNode {
    let crew = tree
        .crew_by_captain
        .get(&cap.id)
        .map_or(&[][..], Vec::as_slice);
    let loaded = tree.crew_loaded.contains(&cap.id);
    let loading = tree.crew_loading.contains(&cap.id);
    let badges = captain_badges(cap, crew, loaded);
    let ask_text = cap
        .ask
        .as_ref()
        .and_then(|a| a.text.as_deref())
        .map(sanitize_single_line)
        .filter(|s| !s.is_empty());

    MapCaptainNode {
        captain_id: Some(cap.id.clone()),
        name: sanitize_single_line(&cap.name),
        avatar: cap.avatar.clone(),
        status: cap.status.clone(),
        badges,
        model_short: short_model_name(cap.last_model_id.as_deref()),
        total_credits: cap.usage.total_credits,
        ask_text,
        crew_loaded: loaded,
        crew_loading: loading,
    }
}

fn build_crew_node(
    t: &Thread,
    captain_id: Option<&str>,
    active_thread_subagents: Option<(&str, usize)>,
) -> MapCrewNode {
    let title = t
        .title
        .as_deref()
        .map(sanitize_single_line)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| short_id(&t.id));
    let ask_text = t
        .ask
        .as_ref()
        .and_then(|a| a.text.as_deref())
        .map(sanitize_single_line)
        .filter(|s| !s.is_empty());
    let subagent_count = active_thread_subagents
        .filter(|(id, _)| *id == t.id)
        .map_or(0, |(_, count)| count);

    MapCrewNode {
        thread_id: t.id.clone(),
        captain_id: captain_id.map(ToOwned::to_owned),
        title,
        status: t.status.clone(),
        needs_you: t.needs_you,
        has_unreads: t.has_unreads,
        total_credits: t.usage.total_credits,
        model_short: short_model_name(t.last_model_id.as_deref()),
        ask_text,
        subagent_count,
    }
}

/// Renders View 4 (`[4] Map`) into `area` and returns clickable hit rectangles.
pub fn render_map(
    frame: &mut Frame<'_>,
    area: Rect,
    map_state: &mut MapState,
    topology: &MapTopology,
    focused: bool,
    theme: Theme,
) -> MapRenderOut {
    let mut out = MapRenderOut::default();
    if area.width < 12 || area.height < 4 {
        return out;
    }

    map_state.clamp(topology);

    if area.width < NARROW_BREAKPOINT {
        render_narrow_map(frame, area, map_state, topology, focused, theme, &mut out);
    } else {
        render_wide_map(frame, area, map_state, topology, focused, theme, &mut out);
    }

    out
}

#[allow(clippy::too_many_lines)]
fn render_wide_map(
    frame: &mut Frame<'_>,
    area: Rect,
    map_state: &mut MapState,
    topology: &MapTopology,
    focused: bool,
    theme: Theme,
    out: &mut MapRenderOut,
) {
    // Vertical rhythm: [column header] [flowchart canvas] [hairline] [focused node detail bar]
    let show_detail = area.height >= 7;
    let v_chunks = if show_detail {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Min(4),
                Constraint::Length(1),
                Constraint::Length(1),
            ])
            .split(area)
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Min(3)])
            .split(area)
    };

    let header_area = v_chunks[0];
    let canvas_area = v_chunks[1];

    // Horizontal layout: [margin] [Projects] [Gutter 1] [Captains] [Gutter 2] [Crew] [margin]
    let margin = u16::from(area.width >= 100);
    let inner_x = canvas_area.x.saturating_add(margin);
    let inner_w = canvas_area.width.saturating_sub(margin.saturating_mul(2));
    let gutter_w: u16 = if inner_w >= 108 { 7 } else { 5 };
    let cards_w = inner_w.saturating_sub(gutter_w.saturating_mul(2));

    let col1_w = u16::try_from(((u32::from(cards_w) * 24) / 100).clamp(20, 30))
        .unwrap_or(24)
        .min(cards_w / 3);
    let col2_w = u16::try_from(((u32::from(cards_w) * 34) / 100).clamp(24, 38))
        .unwrap_or(28)
        .min(cards_w.saturating_sub(col1_w.saturating_add(18)));
    let col3_w = cards_w.saturating_sub(col1_w.saturating_add(col2_w));

    let col1_x = inner_x;
    let gut1_x = col1_x.saturating_add(col1_w);
    let col2_x = gut1_x.saturating_add(gutter_w);
    let gut2_x = col2_x.saturating_add(col2_w);
    let col3_x = gut2_x.saturating_add(gutter_w);

    let col1_rect = Rect::new(col1_x, canvas_area.y, col1_w, canvas_area.height);
    let gut1_rect = Rect::new(gut1_x, canvas_area.y, gutter_w, canvas_area.height);
    let col2_rect = Rect::new(col2_x, canvas_area.y, col2_w, canvas_area.height);
    let gut2_rect = Rect::new(gut2_x, canvas_area.y, gutter_w, canvas_area.height);
    let col3_rect = Rect::new(col3_x, canvas_area.y, col3_w, canvas_area.height);
    out.col_rects = [col1_rect, col2_rect, col3_rect];

    // Card geometry adapts smoothly on shorter terminals.
    let (card_h, card_gap): (u16, u16) = if canvas_area.height >= 10 {
        (4, 1)
    } else {
        (3, 0)
    };
    let stride = card_h.saturating_add(card_gap).max(1);
    let visible_slots = usize::from(canvas_area.height.saturating_add(card_gap) / stride).max(1);

    map_state.sync_scrolls(visible_slots, topology);

    // Render aligned column headers with scroll position hints.
    render_column_header(
        frame,
        Rect::new(col1_x, header_area.y, col1_w, 1),
        "PROJECTS",
        topology.projects.len(),
        map_state.project_scroll,
        visible_slots,
        focused && map_state.focused_col == MapColumn::Projects,
        theme,
    );
    render_column_header(
        frame,
        Rect::new(col2_x, header_area.y, col2_w, 1),
        "CAPTAINS",
        topology.captains.len(),
        map_state.captain_scroll,
        visible_slots,
        focused && map_state.focused_col == MapColumn::Captains,
        theme,
    );
    render_column_header(
        frame,
        Rect::new(col3_x, header_area.y, col3_w, 1),
        "CREW THREADS",
        topology.crew.len(),
        map_state.crew_scroll,
        visible_slots,
        focused && map_state.focused_col == MapColumn::Crew,
        theme,
    );

    if topology.projects.is_empty() {
        render_empty_card(
            frame,
            Rect::new(
                col1_x,
                canvas_area.y,
                col1_w,
                card_h.min(canvas_area.height),
            ),
            "No projects or threads",
            "Press r to refresh snapshot",
            theme,
        );
        if show_detail {
            render_h_hairline(frame, v_chunks[2], theme);
            render_detail_bar(frame, v_chunks[3], map_state, topology, theme);
        }
        return;
    }

    // Column 1: Projects
    let mut selected_proj_anchor: Option<u16> = None;
    for (slot, (idx, proj)) in topology
        .projects
        .iter()
        .enumerate()
        .skip(map_state.project_scroll)
        .take(visible_slots)
        .enumerate()
    {
        let y = canvas_area
            .y
            .saturating_add(u16::try_from(slot).unwrap_or(0).saturating_mul(stride));
        if y.saturating_add(card_h) > canvas_area.bottom() {
            break;
        }
        let rect = Rect::new(col1_x, y, col1_w, card_h);
        let is_selected = idx == topology.selected_project;
        let is_focused_card =
            focused && is_selected && map_state.focused_col == MapColumn::Projects;
        render_project_card(frame, rect, proj, is_selected, is_focused_card, theme);
        out.nodes.push(MapHitNode {
            rect,
            kind: MapNodeKind::Project { index: idx },
        });
        if is_selected {
            selected_proj_anchor = Some(rect.y.saturating_add(1));
        }
    }

    // Column 2: Captains connected to the selected Project
    let mut cap_anchors: Vec<(usize, u16)> = Vec::new();
    let mut selected_cap_anchor: Option<u16> = None;
    let mut selected_cap_tint: Option<Style> = None;

    if topology.captains.is_empty() {
        let rect = Rect::new(
            col2_x,
            canvas_area.y,
            col2_w,
            card_h.min(canvas_area.height),
        );
        render_empty_card(
            frame,
            rect,
            "No Captains in project",
            "Select another project",
            theme,
        );
        cap_anchors.push((0, rect.y.saturating_add(1)));
    } else {
        for (slot, (idx, cap)) in topology
            .captains
            .iter()
            .enumerate()
            .skip(map_state.captain_scroll)
            .take(visible_slots)
            .enumerate()
        {
            let y = canvas_area
                .y
                .saturating_add(u16::try_from(slot).unwrap_or(0).saturating_mul(stride));
            if y.saturating_add(card_h) > canvas_area.bottom() {
                break;
            }
            let rect = Rect::new(col2_x, y, col2_w, card_h);
            let is_selected = idx == topology.selected_captain;
            let is_focused_card =
                focused && is_selected && map_state.focused_col == MapColumn::Captains;
            render_captain_card(frame, rect, cap, is_selected, is_focused_card, theme);
            out.nodes.push(MapHitNode {
                rect,
                kind: MapNodeKind::Captain {
                    index: idx,
                    captain_id: cap.captain_id.clone(),
                },
            });
            let anchor_y = rect.y.saturating_add(1);
            cap_anchors.push((idx, anchor_y));
            if is_selected {
                selected_cap_anchor = Some(anchor_y);
                selected_cap_tint = Some(captain_edge_style(cap, theme));
            }
        }
    }

    // Column 3: Crew threads connected to the selected Captain
    let mut crew_anchors: Vec<(usize, u16)> = Vec::new();
    let mut selected_crew_anchor: Option<u16> = None;

    if topology.crew.is_empty() {
        let rect = Rect::new(
            col3_x,
            canvas_area.y,
            col3_w,
            card_h.min(canvas_area.height),
        );
        let (title, sub) = match topology.captains.get(topology.selected_captain) {
            Some(cap) if cap.crew_loading => {
                ("Loading crew threads…", "Fetching GET /captains/{id}/crew")
            }
            Some(_) => (
                "No active crew threads",
                "Press Enter on Captain to open chat",
            ),
            None => ("No crew threads", "Select a Captain to inspect crew"),
        };
        render_empty_card(frame, rect, title, sub, theme);
        if selected_cap_anchor.is_some() {
            crew_anchors.push((0, rect.y.saturating_add(1)));
        }
    } else {
        for (slot, (idx, crew)) in topology
            .crew
            .iter()
            .enumerate()
            .skip(map_state.crew_scroll)
            .take(visible_slots)
            .enumerate()
        {
            let y = canvas_area
                .y
                .saturating_add(u16::try_from(slot).unwrap_or(0).saturating_mul(stride));
            if y.saturating_add(card_h) > canvas_area.bottom() {
                break;
            }
            let rect = Rect::new(col3_x, y, col3_w, card_h);
            let is_selected = idx == topology.selected_crew;
            let is_focused_card =
                focused && is_selected && map_state.focused_col == MapColumn::Crew;
            render_crew_card(frame, rect, crew, is_selected, is_focused_card, theme);
            out.nodes.push(MapHitNode {
                rect,
                kind: MapNodeKind::Crew {
                    index: idx,
                    thread_id: crew.thread_id.clone(),
                },
            });
            let anchor_y = rect.y.saturating_add(1);
            crew_anchors.push((idx, anchor_y));
            if is_selected {
                selected_crew_anchor = Some(anchor_y);
            }
        }
    }

    // Gutter 1 orthogonal connectors: Selected Project -> Visible Captains
    if let Some(src_y) = selected_proj_anchor
        && !cap_anchors.is_empty()
    {
        let targets: Vec<u16> = cap_anchors.iter().map(|(_, y)| *y).collect();
        let active_style = selected_cap_tint.unwrap_or_else(|| {
            topology
                .projects
                .get(topology.selected_project)
                .map_or_else(
                    || theme.accent_style(),
                    |p| theme.project_code_pill_style(&p.code),
                )
        });
        draw_orthogonal_edges(
            frame.buffer_mut(),
            gut1_rect,
            src_y,
            &targets,
            selected_cap_anchor,
            theme.hairline(),
            active_style,
        );
    }

    // Gutter 2 orthogonal connectors: Selected Captain -> Visible Crew Threads
    if let Some(src_y) = selected_cap_anchor
        && !crew_anchors.is_empty()
    {
        let targets: Vec<u16> = crew_anchors.iter().map(|(_, y)| *y).collect();
        let active_style = selected_cap_tint.unwrap_or_else(|| theme.accent_style());
        draw_orthogonal_edges(
            frame.buffer_mut(),
            gut2_rect,
            src_y,
            &targets,
            selected_crew_anchor,
            theme.hairline(),
            active_style,
        );
    }

    if show_detail {
        render_h_hairline(frame, v_chunks[2], theme);
        render_detail_bar(frame, v_chunks[3], map_state, topology, theme);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_column_header(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    total: usize,
    scroll: usize,
    visible_slots: usize,
    is_focused: bool,
    theme: Theme,
) {
    if area.width < 4 || area.height == 0 {
        return;
    }
    let marker = if is_focused { "▸ " } else { "  " };
    let label = if total > visible_slots {
        let start = scroll + 1;
        let end = (scroll + visible_slots).min(total);
        format!("{marker}{title} ({start}–{end}/{total})")
    } else {
        format!("{marker}{title} ({total})")
    };
    let style = if is_focused {
        theme.accent_style().add_modifier(Modifier::BOLD)
    } else {
        theme.dim()
    };
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            truncate_chars(&label, usize::from(area.width)),
            style,
        ))),
        area,
    );
}

fn render_project_card(
    frame: &mut Frame<'_>,
    rect: Rect,
    proj: &MapProjectNode,
    is_selected: bool,
    is_focused: bool,
    theme: Theme,
) {
    let pill_style = theme.project_code_pill_style(&proj.code);
    let border_style = if is_focused {
        pill_style
    } else if is_selected {
        pill_style.remove_modifier(Modifier::BOLD)
    } else {
        theme.hairline()
    };
    let surface_bg = is_focused.then(|| theme.code_card_bg()).flatten();

    let inner = draw_rounded_card_box(
        frame.buffer_mut(),
        rect,
        &[(sanitize_single_line(&proj.code), pill_style)],
        border_style,
        surface_bg,
    );
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let bg = surface_bg;
    let on_bg = |s: Style| match bg {
        Some(c) => s.bg(c),
        None => s,
    };

    let name_style = if is_selected {
        on_bg(theme.text().add_modifier(Modifier::BOLD))
    } else {
        on_bg(theme.text())
    };
    let name_line = Line::from(Span::styled(
        truncate_chars(&sanitize_single_line(&proj.name), usize::from(inner.width)),
        name_style,
    ));

    let mut lines = vec![name_line];
    if inner.height >= 2 {
        let counts = format!("{} cap · {} thr", proj.captain_count, proj.thread_count);
        let mut spans = vec![Span::styled(counts, on_bg(theme.subtle_text()))];
        if proj.needs_you_count > 0 {
            spans.push(Span::styled(" ", on_bg(Style::new())));
            spans.push(Span::styled(
                format!("!{}", proj.needs_you_count),
                on_bg(theme.warning().add_modifier(Modifier::BOLD)),
            ));
        } else if proj.working_count > 0 {
            spans.push(Span::styled(" ", on_bg(Style::new())));
            spans.push(Span::styled(
                format!("●{}", proj.working_count),
                on_bg(theme.accent_style()),
            ));
        }
        lines.push(Line::from(spans));
    }

    let mut para = Paragraph::new(lines);
    if let Some(c) = bg {
        para = para.style(Style::new().bg(c));
    }
    frame.render_widget(para, inner);
}

fn render_captain_card(
    frame: &mut Frame<'_>,
    rect: Rect,
    cap: &MapCaptainNode,
    is_selected: bool,
    is_focused: bool,
    theme: Theme,
) {
    let tint_style = captain_edge_style(cap, theme);
    let border_style = if is_focused {
        tint_style.add_modifier(Modifier::BOLD)
    } else if is_selected {
        tint_style
    } else {
        theme.hairline()
    };
    let surface_bg = is_focused.then(|| theme.code_card_bg()).flatten();

    let (dot, dot_style) = theme.thread_status_dot(&cap.status, cap.badges.self_needs_you);
    let (badge, badge_style) = if cap.captain_id.is_some() {
        captain_avatar_badge(&cap.name, cap.avatar.as_ref(), theme)
    } else {
        ("[·]".to_owned(), theme.dim())
    };
    let name_style = if is_selected {
        tint_style.add_modifier(Modifier::BOLD)
    } else {
        theme.text()
    };

    let header_parts = vec![
        (dot.to_owned(), dot_style),
        (" ".to_owned(), theme.dim()),
        (badge, badge_style),
        (" ".to_owned(), theme.dim()),
        (cap.name.clone(), name_style),
    ];

    let inner = draw_rounded_card_box(
        frame.buffer_mut(),
        rect,
        &header_parts,
        border_style,
        surface_bg,
    );
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let on_bg = |s: Style| match surface_bg {
        Some(c) => s.bg(c),
        None => s,
    };

    let (status_lbl, status_style) = status_badge(
        &cap.status,
        cap.badges.self_needs_you,
        cap.captain_id.is_none(),
        theme,
    );
    let mut row1 = vec![
        Span::styled(status_lbl, on_bg(status_style)),
        Span::styled(
            format!(" · ({})", cap.badges.crew_count),
            on_bg(theme.subtle_text()),
        ),
    ];
    if cap.badges.total_attention > 0 {
        row1.push(Span::styled("  ", on_bg(Style::new())));
        row1.push(Span::styled(
            format!("!{}", cap.badges.total_attention),
            on_bg(theme.warning().add_modifier(Modifier::BOLD)),
        ));
    }

    let mut lines = vec![Line::from(row1)];
    if inner.height >= 2 {
        let mut row2_text = if let Some(model) = cap.model_short.as_deref() {
            model.to_owned()
        } else if cap.captain_id.is_none() {
            "no assigned captain".to_owned()
        } else {
            "ready".to_owned()
        };
        if cap.total_credits > 0.005 {
            let cr = format!("{:.2} cr", cap.total_credits);
            if row2_text.chars().count() + cr.chars().count() + 3 <= usize::from(inner.width) {
                row2_text.push_str(" · ");
                row2_text.push_str(&cr);
            }
        }
        lines.push(Line::from(Span::styled(
            truncate_chars(&row2_text, usize::from(inner.width)),
            on_bg(theme.dim()),
        )));
    }

    let mut para = Paragraph::new(lines);
    if let Some(c) = surface_bg {
        para = para.style(Style::new().bg(c));
    }
    frame.render_widget(para, inner);
}

fn render_crew_card(
    frame: &mut Frame<'_>,
    rect: Rect,
    crew: &MapCrewNode,
    is_selected: bool,
    is_focused: bool,
    theme: Theme,
) {
    let border_style = if is_focused {
        if crew.needs_you {
            theme.warning().add_modifier(Modifier::BOLD)
        } else {
            theme.accent_style().add_modifier(Modifier::BOLD)
        }
    } else if is_selected {
        if crew.needs_you {
            theme.warning()
        } else {
            theme.accent_style()
        }
    } else {
        theme.hairline()
    };
    let surface_bg = is_focused.then(|| theme.code_card_bg()).flatten();

    let (dot, dot_style) = theme.thread_status_dot(&crew.status, crew.needs_you);
    let title_style = if is_selected {
        theme.text().add_modifier(Modifier::BOLD)
    } else {
        theme.text()
    };
    let mut header_parts = vec![
        (dot.to_owned(), dot_style),
        (" ".to_owned(), theme.dim()),
        (crew.title.clone(), title_style),
    ];
    if crew.has_unreads {
        header_parts.push((" •".to_owned(), theme.accent_style()));
    }

    let inner = draw_rounded_card_box(
        frame.buffer_mut(),
        rect,
        &header_parts,
        border_style,
        surface_bg,
    );
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let on_bg = |s: Style| match surface_bg {
        Some(c) => s.bg(c),
        None => s,
    };

    let (status_lbl, status_style) = status_badge(&crew.status, crew.needs_you, false, theme);
    let mut row1 = vec![Span::styled(status_lbl, on_bg(status_style))];
    if crew.total_credits > 0.005 {
        row1.push(Span::styled(
            format!(" · {:.2} cr", crew.total_credits),
            on_bg(theme.subtle_text()),
        ));
    }
    if crew.subagent_count > 0 {
        row1.push(Span::styled(
            format!(" · {} sub", crew.subagent_count),
            on_bg(theme.accent_style()),
        ));
    }
    if crew.has_unreads {
        row1.push(Span::styled(" · unread", on_bg(theme.accent_style())));
    }

    let mut lines = vec![Line::from(row1)];
    if inner.height >= 2 {
        let (sub_text, sub_style) = if crew.needs_you {
            let ask = crew
                .ask_text
                .as_deref()
                .map_or_else(|| "! needs you".to_owned(), |t| format!("! {t}"));
            (ask, on_bg(theme.warning()))
        } else if let Some(model) = crew.model_short.as_deref() {
            (model.to_owned(), on_bg(theme.dim()))
        } else {
            (short_id(&crew.thread_id), on_bg(theme.dim()))
        };
        lines.push(Line::from(Span::styled(
            truncate_chars(&sub_text, usize::from(inner.width)),
            sub_style,
        )));
    }

    let mut para = Paragraph::new(lines);
    if let Some(c) = surface_bg {
        para = para.style(Style::new().bg(c));
    }
    frame.render_widget(para, inner);
}

fn render_empty_card(frame: &mut Frame<'_>, rect: Rect, title: &str, subtitle: &str, theme: Theme) {
    if rect.width < 6 || rect.height < 3 {
        return;
    }
    let inner = draw_rounded_card_box(frame.buffer_mut(), rect, &[], theme.hairline(), None);
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let mut lines = vec![Line::from(Span::styled(
        truncate_chars(title, usize::from(inner.width)),
        theme.dim(),
    ))];
    if inner.height >= 2 {
        lines.push(Line::from(Span::styled(
            truncate_chars(subtitle, usize::from(inner.width)),
            theme.dim(),
        )));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Draws a rounded Unicode box card with styled title segments embedded on the top edge.
///
/// Returns the padded inner content rectangle (`1` char horizontal padding inside borders).
fn draw_rounded_card_box(
    buf: &mut Buffer,
    rect: Rect,
    title_parts: &[(String, Style)],
    border_style: Style,
    surface_bg: Option<ratatui::style::Color>,
) -> Rect {
    if rect.width < 4 || rect.height < 3 {
        return Rect::default();
    }

    let left = rect.x;
    let right = rect.x.saturating_add(rect.width - 1);
    let top = rect.y;
    let bottom = rect.y.saturating_add(rect.height - 1);

    let border_on_bg = match surface_bg {
        Some(bg) => border_style.bg(bg),
        None => border_style,
    };

    // Optional soft surface fill strictly inside the focused card.
    if let Some(bg) = surface_bg {
        for y in top..=bottom {
            for x in left..=right {
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.set_symbol(" ");
                    cell.set_style(Style::new().bg(bg));
                }
            }
        }
    }

    // Corners
    set_cell(buf, left, top, "╭", border_on_bg);
    set_cell(buf, right, top, "╮", border_on_bg);
    set_cell(buf, left, bottom, "╰", border_on_bg);
    set_cell(buf, right, bottom, "╯", border_on_bg);

    // Top & bottom horizontal borders
    for x in (left + 1)..right {
        set_cell(buf, x, top, "─", border_on_bg);
        set_cell(buf, x, bottom, "─", border_on_bg);
    }

    // Left & right vertical borders
    for y in (top + 1)..bottom {
        set_cell(buf, left, y, "│", border_on_bg);
        set_cell(buf, right, y, "│", border_on_bg);
    }

    // Embedded top-edge title: `╭─ <title> ────╮` (uses Ratatui set_line for full emoji/CJK width safety).
    if !title_parts.is_empty() && rect.width >= 8 {
        let start_x = left.saturating_add(2);
        let max_w = right.saturating_sub(start_x).saturating_sub(1);
        if max_w >= 3 {
            let mut spans: Vec<Span<'_>> = Vec::with_capacity(title_parts.len() + 2);
            spans.push(Span::styled(" ", border_on_bg));
            for (text, style) in title_parts {
                let styled = match surface_bg {
                    Some(bg) => style.bg(bg),
                    None => *style,
                };
                spans.push(Span::styled(text.as_str(), styled));
            }
            let line = Line::from(spans);
            let (end_x, _) = buf.set_line(start_x, top, &line, max_w);
            if end_x > start_x + 1 && end_x < right {
                set_cell(buf, end_x, top, " ", border_on_bg);
            }
        }
    }

    let inner_x = left.saturating_add(2);
    let inner_w = rect.width.saturating_sub(4);
    let inner_y = top.saturating_add(1);
    let inner_h = rect.height.saturating_sub(2);
    Rect::new(inner_x, inner_y, inner_w, inner_h)
}

/// Draws smooth Unicode orthogonal connectors (`───┬──▶`, `   ├──▶`, `   └──▶`) in `gutter`.
///
/// Pass 1 draws every branch in `muted_style`. Pass 2 overdraws the active source->target
/// route in `active_style`, preserving exact junction glyphs so intersections stay seamless.
fn draw_orthogonal_edges(
    buf: &mut Buffer,
    gutter: Rect,
    source_y: u16,
    targets: &[u16],
    active_target_y: Option<u16>,
    muted_style: Style,
    active_style: Style,
) {
    if gutter.width < 3 || gutter.height == 0 || targets.is_empty() {
        return;
    }

    let top = gutter.y;
    let bottom = gutter.bottom().saturating_sub(1);
    let src_y = source_y.clamp(top, bottom);
    let clamped_targets: Vec<u16> = targets.iter().map(|&y| y.clamp(top, bottom)).collect();

    let min_y = clamped_targets.iter().copied().fold(src_y, u16::min);
    let max_y = clamped_targets.iter().copied().fold(src_y, u16::max);

    let trunk_x = gutter.x.saturating_add(gutter.width / 2);
    let arrow_x = gutter.x.saturating_add(gutter.width - 1);

    // Pass 1: all edges in calm muted hairline.
    for x in gutter.x..trunk_x {
        set_cell(buf, x, src_y, "─", muted_style);
    }

    for y in min_y..=max_y {
        let mask = edge_mask(
            y > min_y,
            y < max_y,
            y == src_y,
            clamped_targets.contains(&y),
        );
        set_cell(buf, trunk_x, y, junction_glyph(mask), muted_style);
    }

    for &ty in &clamped_targets {
        for x in (trunk_x + 1)..arrow_x {
            set_cell(buf, x, ty, "─", muted_style);
        }
        set_cell(buf, arrow_x, ty, "▶", muted_style);
    }

    // Pass 2: highlight the focused active path without breaking branch junctions.
    if let Some(raw_active_ty) = active_target_y {
        let active_ty = raw_active_ty.clamp(top, bottom);
        for x in gutter.x..trunk_x {
            set_cell(buf, x, src_y, "─", active_style);
        }
        let seg_min = src_y.min(active_ty);
        let seg_max = src_y.max(active_ty);
        for y in seg_min..=seg_max {
            let mask = edge_mask(
                y > min_y,
                y < max_y,
                y == src_y,
                clamped_targets.contains(&y),
            );
            set_cell(buf, trunk_x, y, junction_glyph(mask), active_style);
        }
        for x in (trunk_x + 1)..arrow_x {
            set_cell(buf, x, active_ty, "─", active_style);
        }
        set_cell(buf, arrow_x, active_ty, "▶", active_style);
    }
}

const EDGE_UP: u8 = 0b1000;
const EDGE_DOWN: u8 = 0b0100;
const EDGE_LEFT: u8 = 0b0010;
const EDGE_RIGHT: u8 = 0b0001;

#[allow(clippy::fn_params_excessive_bools)]
const fn edge_mask(up: bool, down: bool, left: bool, right: bool) -> u8 {
    (if up { EDGE_UP } else { 0 })
        | (if down { EDGE_DOWN } else { 0 })
        | (if left { EDGE_LEFT } else { 0 })
        | (if right { EDGE_RIGHT } else { 0 })
}

const fn junction_glyph(mask: u8) -> &'static str {
    match mask {
        0b1111 => "┼",
        0b0111 => "┬",
        0b1011 => "┴",
        0b1110 => "┤",
        0b1101 => "├",
        0b0110 => "┐",
        0b1010 => "┘",
        0b0101 => "┌",
        0b1001 => "└",
        0b1100 => "│",
        _ => "─",
    }
}

#[allow(clippy::too_many_lines)]
fn render_detail_bar(
    frame: &mut Frame<'_>,
    area: Rect,
    map_state: &MapState,
    topology: &MapTopology,
    theme: Theme,
) {
    if area.width < 8 || area.height == 0 {
        return;
    }

    let mut spans: Vec<Span<'static>> = vec![Span::styled(" ", theme.dim())];
    match map_state.focused_col {
        MapColumn::Projects => {
            if let Some(proj) = topology.projects.get(topology.selected_project) {
                spans.push(Span::styled(
                    format!("[{}]", sanitize_single_line(&proj.code)),
                    theme.project_code_pill_style(&proj.code),
                ));
                spans.push(Span::styled(
                    format!(
                        " {} · {} cap · {} thr",
                        sanitize_single_line(&proj.name),
                        proj.captain_count,
                        proj.thread_count
                    ),
                    theme.text(),
                ));
                if proj.needs_you_count > 0 {
                    spans.push(Span::styled(
                        format!(" · !{} needs you", proj.needs_you_count),
                        theme.warning().add_modifier(Modifier::BOLD),
                    ));
                }
            } else {
                spans.push(Span::styled("No projects loaded", theme.dim()));
            }
        }
        MapColumn::Captains => {
            if let Some(cap) = topology.captains.get(topology.selected_captain) {
                let (badge, badge_style) = if cap.captain_id.is_some() {
                    captain_avatar_badge(&cap.name, cap.avatar.as_ref(), theme)
                } else {
                    ("[·]".to_owned(), theme.dim())
                };
                let (status_lbl, status_style) = status_badge(
                    &cap.status,
                    cap.badges.self_needs_you,
                    cap.captain_id.is_none(),
                    theme,
                );
                spans.push(Span::styled(badge, badge_style));
                spans.push(Span::styled(
                    format!(" {} ", cap.name),
                    theme.text().add_modifier(Modifier::BOLD),
                ));
                if let Some(id) = cap.captain_id.as_deref() {
                    spans.push(Span::styled(format!("{} · ", short_id(id)), theme.dim()));
                }
                spans.push(Span::styled(status_lbl, status_style));
                spans.push(Span::styled(
                    format!(" · {} crew", cap.badges.crew_count),
                    theme.subtle_text(),
                ));
                if cap.total_credits > 0.005 {
                    spans.push(Span::styled(
                        format!(" · {:.2} cr", cap.total_credits),
                        theme.subtle_text(),
                    ));
                }
                if let Some(ask) = cap.ask_text.as_deref() {
                    spans.push(Span::styled(
                        format!(" · ask: {ask}"),
                        theme.warning().add_modifier(Modifier::BOLD),
                    ));
                }
            } else {
                spans.push(Span::styled("No Captain selected", theme.dim()));
            }
        }
        MapColumn::Crew => {
            if let Some(crew) = topology.crew.get(topology.selected_crew) {
                let (dot, dot_style) = theme.thread_status_dot(&crew.status, crew.needs_you);
                let (status_lbl, status_style) =
                    status_badge(&crew.status, crew.needs_you, false, theme);
                spans.push(Span::styled(format!("{dot} "), dot_style));
                spans.push(Span::styled(
                    format!("{} ", crew.title),
                    theme.text().add_modifier(Modifier::BOLD),
                ));
                spans.push(Span::styled(
                    format!("{} · ", short_id(&crew.thread_id)),
                    theme.dim(),
                ));
                spans.push(Span::styled(status_lbl, status_style));
                if crew.total_credits > 0.005 {
                    spans.push(Span::styled(
                        format!(" · {:.2} cr", crew.total_credits),
                        theme.subtle_text(),
                    ));
                }
                if let Some(ask) = crew.ask_text.as_deref() {
                    spans.push(Span::styled(
                        format!(" · ask: {ask}"),
                        theme.warning().add_modifier(Modifier::BOLD),
                    ));
                }
            } else {
                spans.push(Span::styled("No crew thread selected", theme.dim()));
            }
        }
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// Narrow (`< 80` col) responsive fallback: vertical indented `Project -> Captain -> Crew` flow tree.
#[allow(clippy::too_many_lines)]
fn render_narrow_map(
    frame: &mut Frame<'_>,
    area: Rect,
    map_state: &MapState,
    topology: &MapTopology,
    focused: bool,
    theme: Theme,
    out: &mut MapRenderOut,
) {
    let show_detail = area.height >= 6;
    let chunks = if show_detail {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(3),
                Constraint::Length(1),
                Constraint::Length(1),
            ])
            .split(area)
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(2)])
            .split(area)
    };

    let list_area = chunks[0];
    out.col_rects = [list_area, list_area, list_area];

    let mut rows: Vec<(Line<'static>, Option<MapNodeKind>, bool)> = Vec::new();
    let max_w = usize::from(list_area.width);
    let surface_bg = theme.code_card_bg();

    if topology.projects.is_empty() {
        rows.push((
            Line::from(Span::styled(
                truncate_chars(" No projects or threads (press r)", max_w),
                theme.dim(),
            )),
            None,
            false,
        ));
    } else {
        for (p_idx, proj) in topology.projects.iter().enumerate() {
            let p_sel = p_idx == topology.selected_project;
            let p_focus = focused && p_sel && map_state.focused_col == MapColumn::Projects;
            let marker = if p_focus { "▸" } else { " " };
            let text = format!(
                "{marker}╭─ {} · {} ({}c/{}t)",
                sanitize_single_line(&proj.code),
                sanitize_single_line(&proj.name),
                proj.captain_count,
                proj.thread_count
            );
            let mut style = if p_focus {
                theme.project_code_pill_style(&proj.code)
            } else if p_sel {
                theme
                    .project_code_pill_style(&proj.code)
                    .remove_modifier(Modifier::BOLD)
            } else {
                theme.text()
            };
            if p_focus && let Some(bg) = surface_bg {
                style = style.bg(bg);
            }
            rows.push((
                Line::from(Span::styled(truncate_chars(&text, max_w), style)),
                Some(MapNodeKind::Project { index: p_idx }),
                p_focus,
            ));

            if !p_sel {
                continue;
            }

            if topology.captains.is_empty() {
                rows.push((
                    Line::from(Span::styled(
                        truncate_chars("   └─ (no Captains)", max_w),
                        theme.dim(),
                    )),
                    None,
                    false,
                ));
                continue;
            }

            let last_cap = topology.captains.len() - 1;
            for (c_idx, cap) in topology.captains.iter().enumerate() {
                let c_sel = c_idx == topology.selected_captain;
                let c_focus = focused && c_sel && map_state.focused_col == MapColumn::Captains;
                let branch = if c_idx == last_cap {
                    "└─▶"
                } else {
                    "├─▶"
                };
                let (dot, _) = theme.thread_status_dot(&cap.status, cap.badges.self_needs_you);
                let marker = if c_focus { "▸" } else { " " };
                let warn = if cap.badges.total_attention > 0 {
                    format!(" !{}", cap.badges.total_attention)
                } else {
                    String::new()
                };
                let line_text = format!(
                    "{marker} {branch} {dot} {} ({}){warn}",
                    cap.name, cap.badges.crew_count
                );
                let mut style = if c_focus {
                    captain_edge_style(cap, theme).add_modifier(Modifier::BOLD)
                } else if c_sel {
                    captain_edge_style(cap, theme)
                } else {
                    theme.text()
                };
                if c_focus && let Some(bg) = surface_bg {
                    style = style.bg(bg);
                }
                rows.push((
                    Line::from(Span::styled(truncate_chars(&line_text, max_w), style)),
                    Some(MapNodeKind::Captain {
                        index: c_idx,
                        captain_id: cap.captain_id.clone(),
                    }),
                    c_focus,
                ));

                if !c_sel {
                    continue;
                }

                let trunk = if c_idx == last_cap { " " } else { "│" };
                if topology.crew.is_empty() {
                    let msg = if cap.crew_loading {
                        format!("  {trunk}   └─ loading crew…")
                    } else {
                        format!("  {trunk}   └─ no active crew threads")
                    };
                    rows.push((
                        Line::from(Span::styled(truncate_chars(&msg, max_w), theme.dim())),
                        None,
                        false,
                    ));
                } else {
                    let last_crew = topology.crew.len() - 1;
                    for (t_idx, crew) in topology.crew.iter().enumerate() {
                        let t_sel = t_idx == topology.selected_crew;
                        let t_focus = focused && t_sel && map_state.focused_col == MapColumn::Crew;
                        let c_branch = if t_idx == last_crew {
                            "└─"
                        } else {
                            "├─"
                        };
                        let (tdot, _) = theme.thread_status_dot(&crew.status, crew.needs_you);
                        let tmarker = if t_focus { "▸" } else { " " };
                        let mut suffix = String::new();
                        if crew.needs_you {
                            suffix.push_str(" !");
                        }
                        if crew.total_credits > 0.005 {
                            let _ = write!(suffix, " {:.1}cr", crew.total_credits);
                        }
                        let text = format!(
                            "{tmarker} {trunk}   {c_branch} {tdot} {}{suffix}",
                            crew.title
                        );
                        let mut style = if t_focus {
                            theme.accent_style().add_modifier(Modifier::BOLD)
                        } else if crew.needs_you {
                            theme.warning()
                        } else {
                            theme.subtle_text()
                        };
                        if t_focus && let Some(bg) = surface_bg {
                            style = style.bg(bg);
                        }
                        rows.push((
                            Line::from(Span::styled(truncate_chars(&text, max_w), style)),
                            Some(MapNodeKind::Crew {
                                index: t_idx,
                                thread_id: crew.thread_id.clone(),
                            }),
                            t_focus,
                        ));
                    }
                }
            }
        }
    }

    let visible_h = usize::from(list_area.height);
    let focus_row = rows.iter().position(|(_, _, f)| *f).unwrap_or(0);
    let scroll_top = if focus_row >= visible_h {
        focus_row + 1 - visible_h
    } else {
        0
    };

    let mut visible_lines = Vec::with_capacity(visible_h);
    for (vis_idx, (line, kind, _)) in rows
        .into_iter()
        .skip(scroll_top)
        .take(visible_h)
        .enumerate()
    {
        if let Some(node_kind) = kind {
            let y = list_area
                .y
                .saturating_add(u16::try_from(vis_idx).unwrap_or(0));
            out.nodes.push(MapHitNode {
                rect: Rect::new(list_area.x, y, list_area.width, 1),
                kind: node_kind,
            });
        }
        visible_lines.push(line);
    }

    frame.render_widget(Paragraph::new(visible_lines), list_area);

    if show_detail {
        render_h_hairline(frame, chunks[1], theme);
        render_detail_bar(frame, chunks[2], map_state, topology, theme);
    }
}

fn captain_edge_style(cap: &MapCaptainNode, theme: Theme) -> Style {
    if !theme.has_color() {
        return Style::new().add_modifier(Modifier::BOLD);
    }
    if let Some(rgb) = captain_avatar_rgb(cap.avatar.as_ref()) {
        Style::new().fg(theme.tint_color(rgb))
    } else if cap.captain_id.is_none() {
        theme.subtle_text()
    } else {
        theme.accent_style()
    }
}

const fn status_badge(
    status: &ThreadStatus,
    needs_you: bool,
    is_standalone: bool,
    theme: Theme,
) -> (&'static str, Style) {
    if needs_you {
        return ("needs you", theme.warning());
    }
    if is_standalone {
        return ("threads", theme.subtle_text());
    }
    match status {
        ThreadStatus::Working => ("working", theme.accent_style()),
        ThreadStatus::Waiting => ("waiting", theme.accent_style()),
        ThreadStatus::Failed => ("failed", theme.error()),
        ThreadStatus::Idle => ("idle", theme.dim()),
        ThreadStatus::Archived => ("archived", theme.dim()),
        ThreadStatus::Unknown(_) => ("unknown", theme.dim()),
    }
}

fn short_model_name(raw: Option<&str>) -> Option<String> {
    let clean = sanitize_single_line(raw?);
    if clean.is_empty() {
        return None;
    }
    let short = clean.rsplit('/').next().unwrap_or(&clean);
    Some(short.to_owned())
}

fn split_project_label(label: &str) -> Option<(String, String)> {
    let (code, name) = label.split_once('·')?;
    let c = sanitize_single_line(code);
    let n = sanitize_single_line(name);
    if c.is_empty() || n.is_empty() {
        return None;
    }
    Some((c, n))
}

fn set_cell(buf: &mut Buffer, x: u16, y: u16, sym: &str, style: Style) {
    if let Some(cell) = buf.cell_mut((x, y)) {
        cell.set_symbol(sym);
        cell.set_style(style);
    }
}

const fn clamp_idx(idx: usize, len: usize) -> usize {
    if len == 0 {
        0
    } else if idx >= len {
        len - 1
    } else {
        idx
    }
}

const fn step_index(current: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    if delta < 0 {
        current.saturating_sub(delta.unsigned_abs())
    } else {
        let next = current.saturating_add(delta.unsigned_abs());
        if next >= len { len - 1 } else { next }
    }
}

const fn keep_visible(scroll: &mut usize, selected: usize, total: usize, visible: usize) {
    if total <= visible {
        *scroll = 0;
        return;
    }
    if selected < *scroll {
        *scroll = selected;
    } else if selected >= *scroll + visible {
        *scroll = selected + 1 - visible;
    }
    let max_scroll = total - visible;
    if *scroll > max_scroll {
        *scroll = max_scroll;
    }
}
