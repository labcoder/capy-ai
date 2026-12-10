//! View 3 — Snapshot Project Overview (active projects, open issues by org state, usage balance).

use std::collections::{BTreeMap, BTreeSet};

use capy_api::models::{
    Issue, IssueState, IssueStateType, Project, Thread, ThreadStatus, UsageBalance,
};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::cmd::usage::format_balance_usd_label;
use crate::output::enum_label;
use crate::term::sanitize::sanitize_single_line;
use crate::tui::mission::tree::CrewTree;
use crate::tui::theme::Theme;
use crate::tui::widgets::header::truncate_chars;
use crate::tui::widgets::{NARROW_BREAKPOINT, render_h_hairline, render_v_hairline};

/// Loading lifecycle for View 3 Overview data.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum OverviewLoadStatus {
    #[default]
    Idle,
    Loading,
    Loaded,
    Error(String),
}

/// Usage balance status shown in View 3 (never fails the view on `403`).
#[derive(Debug, Clone, PartialEq, Default)]
pub enum UsageBalanceStatus {
    #[default]
    Idle,
    Loading,
    Loaded(UsageBalance),
    Forbidden,
    Unavailable(String),
}

/// Cached state for View 3 (Project Overview).
#[derive(Debug, Clone, Default)]
pub struct OverviewState {
    pub status: OverviewLoadStatus,
    pub projects: Vec<Project>,
    pub issue_states: Vec<IssueState>,
    pub open_issues: Vec<Issue>,
    pub balance: UsageBalanceStatus,
    pub scroll: u16,
    pub last_viewport_height: u16,
    pub last_max_scroll: u16,
}

impl OverviewState {
    /// Returns `true` when Overview has never been fetched yet.
    pub const fn should_lazy_load(&self) -> bool {
        matches!(self.status, OverviewLoadStatus::Idle)
    }

    pub fn mark_loading(&mut self) {
        self.status = OverviewLoadStatus::Loading;
        self.balance = UsageBalanceStatus::Loading;
    }

    pub fn apply_loaded(
        &mut self,
        projects: Vec<Project>,
        issue_states: Vec<IssueState>,
        open_issues: Vec<Issue>,
        balance: UsageBalanceStatus,
    ) {
        self.status = OverviewLoadStatus::Loaded;
        self.projects = projects;
        self.issue_states = issue_states;
        self.open_issues = open_issues;
        self.balance = balance;
        self.scroll = 0;
    }

    pub fn apply_failed(&mut self, error: String) {
        self.status = OverviewLoadStatus::Error(error);
    }

    pub fn scroll_up(&mut self, lines: u16) {
        self.scroll = self.scroll.saturating_sub(lines);
    }

    pub fn scroll_down(&mut self, lines: u16) {
        self.scroll = self.scroll.saturating_add(lines).min(self.last_max_scroll);
    }

    pub const fn scroll_top(&mut self) {
        self.scroll = 0;
    }

    pub const fn scroll_bottom(&mut self) {
        self.scroll = self.last_max_scroll;
    }
}

/// Aggregated snapshot counts for one project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectOverviewRow {
    pub code: String,
    pub name: String,
    pub total_threads: usize,
    pub working: usize,
    pub needs_you: usize,
    pub failed: usize,
}

/// Open issues grouped under one organization workflow state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueStateGroup {
    pub state_name: String,
    pub is_open_state: bool,
    pub issues: Vec<Issue>,
}

/// Derives per-project snapshot thread counts from `projects` and visible `threads`.
pub fn build_project_rows(projects: &[Project], threads: &[Thread]) -> Vec<ProjectOverviewRow> {
    let mut counts: BTreeMap<&str, (usize, usize, usize, usize)> = BTreeMap::new();
    for t in threads {
        let Some(pid) = t.project_id.as_deref() else {
            continue;
        };
        let entry = counts.entry(pid).or_insert((0, 0, 0, 0));
        entry.0 += 1;
        if matches!(t.status, ThreadStatus::Working | ThreadStatus::Waiting) {
            entry.1 += 1;
        }
        if t.needs_you {
            entry.2 += 1;
        }
        if matches!(t.status, ThreadStatus::Failed) {
            entry.3 += 1;
        }
    }

    projects
        .iter()
        .map(|p| {
            let (total_threads, working, needs_you, failed) =
                counts.get(p.id.as_str()).copied().unwrap_or((0, 0, 0, 0));
            ProjectOverviewRow {
                code: p.code.clone(),
                name: p.name.clone(),
                total_threads,
                working,
                needs_you,
                failed,
            }
        })
        .collect()
}

/// Groups open issues by organization workflow states, preserving `states` order.
pub fn build_issue_groups(states: &[IssueState], open_issues: &[Issue]) -> Vec<IssueStateGroup> {
    let mut by_state: BTreeMap<&str, Vec<Issue>> = BTreeMap::new();
    for issue in open_issues {
        by_state
            .entry(issue.state.id.as_str())
            .or_default()
            .push(issue.clone());
    }

    let mut seen_state_ids = BTreeSet::new();
    let mut groups = Vec::new();
    for st in states {
        seen_state_ids.insert(st.id.as_str());
        let issues = by_state.remove(st.id.as_str()).unwrap_or_default();
        let is_open_state = matches!(st.kind, IssueStateType::Open);
        if is_open_state || !issues.is_empty() {
            groups.push(IssueStateGroup {
                state_name: st.name.clone(),
                is_open_state,
                issues,
            });
        }
    }

    // Any open issue referencing a state missing from GET /issue-states still appears.
    for (_, issues) in by_state {
        if let Some(first) = issues.first() {
            groups.push(IssueStateGroup {
                state_name: first.state.name.clone(),
                is_open_state: matches!(first.state.kind, IssueStateType::Open),
                issues,
            });
        }
    }

    groups
}

/// Formats the View 3 usage balance banner text.
pub fn format_balance_summary(balance: &UsageBalanceStatus) -> String {
    match balance {
        UsageBalanceStatus::Idle => "not loaded".to_owned(),
        UsageBalanceStatus::Loading => "loading…".to_owned(),
        UsageBalanceStatus::Loaded(b) => format_balance_usd_label(b),
        UsageBalanceStatus::Forbidden => "unavailable (403)".to_owned(),
        UsageBalanceStatus::Unavailable(msg) => {
            format!("unavailable ({})", sanitize_single_line(msg))
        }
    }
}

/// Renders View 3 (Snapshot Project Overview) and returns `(viewport_height, max_scroll)`.
pub fn render_overview(
    frame: &mut Frame<'_>,
    area: Rect,
    overview: &OverviewState,
    tree: &CrewTree,
    focused: bool,
    theme: Theme,
) -> (u16, u16) {
    if area.width < 12 || area.height < 5 {
        return (0, 0);
    }

    let threads = tree.all_visible_threads();
    let project_rows = build_project_rows(&overview.projects, &threads);
    let issue_groups = build_issue_groups(&overview.issue_states, &overview.open_issues);
    let narrow = area.width < NARROW_BREAKPOINT;

    let balance_h = if area.height >= 8 { 2 } else { 1 };
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(balance_h), Constraint::Min(3)])
        .split(area);

    render_balance_banner(frame, rows[0], overview, &project_rows, theme);

    if narrow {
        render_narrow_body(
            frame,
            rows[1],
            overview,
            &project_rows,
            &issue_groups,
            focused,
            theme,
        )
    } else {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(44),
                Constraint::Length(1),
                Constraint::Min(20),
            ])
            .split(rows[1]);
        render_v_hairline(frame, cols[1], theme);
        render_projects_pane(frame, cols[0], overview, &project_rows, theme);
        render_issues_pane(frame, cols[2], overview, &issue_groups, focused, theme)
    }
}

fn render_balance_banner(
    frame: &mut Frame<'_>,
    area: Rect,
    overview: &OverviewState,
    project_rows: &[ProjectOverviewRow],
    theme: Theme,
) {
    let bal_text = format_balance_summary(&overview.balance);
    let bal_style = match &overview.balance {
        UsageBalanceStatus::Loaded(_) => theme.success(),
        UsageBalanceStatus::Forbidden | UsageBalanceStatus::Unavailable(_) => theme.warning(),
        UsageBalanceStatus::Idle | UsageBalanceStatus::Loading => theme.dim(),
    };

    let mut spans = vec![
        Span::styled(" Balance: ", theme.dim()),
        Span::styled(bal_text, bal_style.add_modifier(Modifier::BOLD)),
    ];
    if area.width >= NARROW_BREAKPOINT {
        spans.push(Span::styled("   ·   Projects: ", theme.dim()));
        spans.push(Span::styled(project_rows.len().to_string(), theme.text()));
        spans.push(Span::styled("   ·   Open issues: ", theme.dim()));
        spans.push(Span::styled(
            overview.open_issues.len().to_string(),
            theme.text(),
        ));
        if let UsageBalanceStatus::Loaded(b) = &overview.balance
            && let (Some(start), Some(end)) = (&b.period_start, &b.period_end)
        {
            let s_short = short_date(start);
            let e_short = short_date(end);
            spans.push(Span::styled(
                format!("   ·   Period: {s_short}..{e_short}"),
                theme.dim(),
            ));
        }
    }

    frame.render_widget(
        Paragraph::new(Line::from(spans)),
        Rect::new(area.x, area.y, area.width, 1),
    );
    if area.height >= 2 {
        render_h_hairline(frame, Rect::new(area.x, area.y + 1, area.width, 1), theme);
    }
}

fn render_projects_pane(
    frame: &mut Frame<'_>,
    area: Rect,
    overview: &OverviewState,
    rows: &[ProjectOverviewRow],
    theme: Theme,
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
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!("Active Projects ({})", rows.len()),
            theme.subtle_text().add_modifier(Modifier::BOLD),
        ))),
        chunks[0],
    );
    let inner = chunks[1];
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let lines = build_project_lines(overview, rows, usize::from(inner.width), theme);
    frame.render_widget(Paragraph::new(lines), inner);
}

fn render_issues_pane(
    frame: &mut Frame<'_>,
    area: Rect,
    overview: &OverviewState,
    groups: &[IssueStateGroup],
    focused: bool,
    theme: Theme,
) -> (u16, u16) {
    if area.width < 4 || area.height < 2 {
        return (0, 0);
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
            format!("Open Issues by State ({})", overview.open_issues.len()),
            title_style,
        ))),
        chunks[0],
    );
    let inner = chunks[1];
    if inner.width == 0 || inner.height == 0 {
        return (0, 0);
    }

    let lines = build_issue_lines(overview, groups, usize::from(inner.width), theme);
    let total = u16::try_from(lines.len()).unwrap_or(u16::MAX);
    let max_scroll = total.saturating_sub(inner.height);
    let scroll = overview.scroll.min(max_scroll);
    frame.render_widget(Paragraph::new(lines).scroll((scroll, 0)), inner);
    (inner.height, max_scroll)
}

fn render_narrow_body(
    frame: &mut Frame<'_>,
    area: Rect,
    overview: &OverviewState,
    rows: &[ProjectOverviewRow],
    groups: &[IssueStateGroup],
    _focused: bool,
    theme: Theme,
) -> (u16, u16) {
    let pad_x = u16::from(area.width >= 16);
    let inner = Rect::new(
        area.x.saturating_add(pad_x),
        area.y,
        area.width.saturating_sub(pad_x.saturating_mul(2)),
        area.height,
    );
    if inner.width == 0 || inner.height == 0 {
        return (0, 0);
    }

    let w = usize::from(inner.width);
    let mut lines = Vec::new();
    lines.push(Line::from(Span::styled(
        format!("Active Projects ({})", rows.len()),
        theme.accent_style().add_modifier(Modifier::BOLD),
    )));
    lines.extend(build_project_lines(overview, rows, w, theme));
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        format!("Open Issues by State ({})", overview.open_issues.len()),
        theme.accent_style().add_modifier(Modifier::BOLD),
    )));
    lines.extend(build_issue_lines(overview, groups, w, theme));

    let total = u16::try_from(lines.len()).unwrap_or(u16::MAX);
    let max_scroll = total.saturating_sub(inner.height);
    let scroll = overview.scroll.min(max_scroll);
    frame.render_widget(Paragraph::new(lines).scroll((scroll, 0)), inner);
    (inner.height, max_scroll)
}

fn build_project_lines(
    overview: &OverviewState,
    rows: &[ProjectOverviewRow],
    width: usize,
    theme: Theme,
) -> Vec<Line<'static>> {
    match &overview.status {
        OverviewLoadStatus::Idle | OverviewLoadStatus::Loading if rows.is_empty() => {
            return vec![Line::from(Span::styled(" Loading projects…", theme.dim()))];
        }
        OverviewLoadStatus::Error(err) if rows.is_empty() => {
            return vec![Line::from(Span::styled(
                format!(" Failed to load projects: {}", sanitize_single_line(err)),
                theme.error(),
            ))];
        }
        _ => {}
    }

    if rows.is_empty() {
        return vec![Line::from(Span::styled(
            " (no accessible projects)",
            theme.dim(),
        ))];
    }

    let code_w = 8;
    let stats_w = 15;
    let name_w = width.saturating_sub(code_w + stats_w + 4).max(6);

    let mut lines = Vec::with_capacity(rows.len() + 1);
    lines.push(Line::from(Span::styled(
        truncate_chars(
            &format!(
                " {:<code_w$} {:<name_w$} {:>3} {:>3} {:>4}",
                "CODE", "NAME", "THR", "WRK", "ATTN"
            ),
            width,
        ),
        theme.dim().add_modifier(Modifier::BOLD),
    )));

    for r in rows {
        let code_raw = sanitize_single_line(&r.code);
        let code_inner = truncate_chars(&code_raw, code_w.saturating_sub(2).max(2));
        let pill = format!("[{code_inner}]");
        let pill_len = pill.chars().count();
        let pill_pad = " ".repeat(code_w.saturating_sub(pill_len));
        let name = truncate_chars(&sanitize_single_line(&r.name), name_w);
        let attn = r.needs_you + r.failed;
        let row_style = if attn > 0 {
            theme.warning()
        } else if r.working > 0 {
            theme.accent_style()
        } else {
            theme.text()
        };
        let rest_budget = width.saturating_sub(1 + code_w + 1);
        let rest = truncate_chars(
            &format!(
                "{:<name_w$} {:>3} {:>3} {:>4}",
                name, r.total_threads, r.working, attn
            ),
            rest_budget,
        );
        lines.push(Line::from(vec![
            Span::raw(" "),
            Span::styled(pill, theme.project_code_pill_style(&code_raw)),
            Span::raw(format!("{pill_pad} ")),
            Span::styled(rest, row_style),
        ]));
    }
    lines
}

fn build_issue_lines(
    overview: &OverviewState,
    groups: &[IssueStateGroup],
    width: usize,
    theme: Theme,
) -> Vec<Line<'static>> {
    match &overview.status {
        OverviewLoadStatus::Idle => {
            return vec![Line::from(Span::styled(
                " Press r to load org issue states & open issues…",
                theme.dim(),
            ))];
        }
        OverviewLoadStatus::Loading if groups.is_empty() => {
            return vec![Line::from(Span::styled(
                " Loading open issues and org states…",
                theme.dim(),
            ))];
        }
        OverviewLoadStatus::Error(err) => {
            return vec![Line::from(Span::styled(
                format!(" Failed to load issues: {}", sanitize_single_line(err)),
                theme.error(),
            ))];
        }
        _ => {}
    }

    if groups.is_empty() {
        return vec![Line::from(Span::styled(
            " (no open issues or states)",
            theme.dim(),
        ))];
    }

    let mut lines = Vec::new();
    for group in groups {
        let header_text = format!(
            " {} ({})",
            sanitize_single_line(&group.state_name),
            group.issues.len()
        );
        let header_style = if group.issues.is_empty() {
            theme.dim().add_modifier(Modifier::BOLD)
        } else {
            theme.accent_style().add_modifier(Modifier::BOLD)
        };
        lines.push(Line::from(Span::styled(
            truncate_chars(&header_text, width),
            header_style,
        )));

        for issue in &group.issues {
            let prio = enum_label(&issue.priority);
            let code = sanitize_single_line(&issue.code);
            let title = sanitize_single_line(&issue.title);
            let prefix = format!("   {code} [{prio}] ");
            let title_budget = width.saturating_sub(prefix.chars().count()).max(4);
            let line_text = format!("{prefix}{}", truncate_chars(&title, title_budget));
            lines.push(Line::from(Span::styled(
                truncate_chars(&line_text, width),
                theme.text(),
            )));
        }
    }
    lines
}

fn short_date(iso: &str) -> &str {
    iso.get(..10).unwrap_or(iso)
}
