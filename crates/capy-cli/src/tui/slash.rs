//! Inline `/` slash-command catalog, prefix/fuzzy filtering, completion, and floating popup.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};

use crate::config::UiDensity;
use crate::tui::modal::fuzzy_score;
use crate::tui::theme::Theme;
use crate::tui::widgets::header::truncate_chars;
use crate::tui::widgets::modal::fill_modal_surface;
use crate::tui::widgets::transcript::chat_content_rect;

/// Supported composer slash commands across `capy attach` and `capy tui`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlashCommand {
    Model,
    Theme,
    Splash,
    Compact,
    Density,
    Images,
    Delivery,
    Subagents,
    Tools,
    Digest,
    Captains,
    Inbox,
    Overview,
    Map,
    Refresh,
    Interrupt,
    Open,
    Mouse,
    Help,
    Quit,
}

impl SlashCommand {
    /// All slash commands in display order.
    pub const ALL: &'static [Self] = &[
        Self::Model,
        Self::Theme,
        Self::Splash,
        Self::Compact,
        Self::Density,
        Self::Images,
        Self::Delivery,
        Self::Subagents,
        Self::Tools,
        Self::Digest,
        Self::Captains,
        Self::Inbox,
        Self::Overview,
        Self::Map,
        Self::Refresh,
        Self::Interrupt,
        Self::Open,
        Self::Mouse,
        Self::Help,
        Self::Quit,
    ];

    /// Primary command name without the leading `/`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Theme => "theme",
            Self::Splash => "splash",
            Self::Compact => "compact",
            Self::Density => "density",
            Self::Images => "images",
            Self::Delivery => "delivery",
            Self::Subagents => "subagents",
            Self::Tools => "tools",
            Self::Digest => "digest",
            Self::Captains => "captains",
            Self::Inbox => "inbox",
            Self::Overview => "overview",
            Self::Map => "map",
            Self::Refresh => "refresh",
            Self::Interrupt => "interrupt",
            Self::Open => "open",
            Self::Mouse => "mouse",
            Self::Help => "help",
            Self::Quit => "quit",
        }
    }

    /// Alternative command aliases without leading `/`.
    pub const fn aliases(self) -> &'static [&'static str] {
        match self {
            Self::Quit => &["exit"],
            _ => &[],
        }
    }

    /// Optional argument hint shown in the typeahead popup.
    pub const fn arg_hint(self) -> Option<&'static str> {
        match self {
            Self::Model => Some("[query]"),
            Self::Theme => Some("[auto|capy-warm|catppuccin|tokyo-night|charm-rose|mono]"),
            Self::Splash => Some("[on|off]"),
            Self::Density => Some("[comfortable|compact]"),
            Self::Images => Some("[auto|kitty|halfblocks|dither|off]"),
            Self::Delivery => Some("[steer|interrupt|queue]"),
            _ => None,
        }
    }

    /// Whether Tab completion appends a trailing space for typing arguments.
    pub const fn takes_arg(self) -> bool {
        self.arg_hint().is_some()
    }

    /// Whether this command only applies in `capy tui` Mission Control.
    pub const fn is_mission_only(self) -> bool {
        matches!(
            self,
            Self::Digest | Self::Captains | Self::Inbox | Self::Overview | Self::Map
        )
    }

    /// Short human-readable summary shown in the suggestion popup.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Model => "Open model picker (optional filter)",
            Self::Theme => "Cycle or select color theme preset",
            Self::Splash => "Open Capy screensaver (or on/off)",
            Self::Compact => "Toggle comfortable / compact density",
            Self::Density => "Set or toggle UI density",
            Self::Images => "Cycle or set inline image mode",
            Self::Delivery => "Cycle or set delivery mode",
            Self::Subagents => "Toggle subagents drawer",
            Self::Tools => "Toggle expanded tool-call details",
            Self::Digest => "Toggle Captain Digest inspector",
            Self::Captains => "Switch to Captains & Chat view",
            Self::Inbox => "Switch to Needs-You Inbox view",
            Self::Overview => "Switch to Project Overview view",
            Self::Map => "Switch to Topology Map view",
            Self::Refresh => "Refresh thread / snapshot",
            Self::Interrupt => "Interrupt active run",
            Self::Open => "Open thread URL in browser",
            Self::Mouse => "Toggle mouse capture (native copy)",
            Self::Help => "Show keyboard & slash-command help",
            Self::Quit => "Quit cleanly (alias /exit)",
        }
    }

    /// Text inserted into the composer on Tab completion.
    pub fn completion_text(self) -> String {
        if self.takes_arg() {
            format!("/{} ", self.name())
        } else {
            format!("/{}", self.name())
        }
    }
}

/// Resolution result when pressing `Enter` on a composer line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlashSubmit {
    NotSlash,
    Execute {
        cmd: SlashCommand,
        arg: Option<String>,
    },
    Unknown(String),
}

/// Returns `true` when the composer holds a single-line `/` command candidate.
pub fn is_slash_candidate(lines: &[String]) -> bool {
    lines.len() == 1 && lines[0].starts_with('/') && !lines[0].starts_with("//")
}

/// Filters and ranks slash commands matching `input` (must start with `/`).
pub fn filtered_slash_commands(input: &str, include_mission: bool) -> Vec<SlashCommand> {
    let Some(raw) = input.strip_prefix('/') else {
        return Vec::new();
    };
    if input.starts_with("//") || input.contains('\n') {
        return Vec::new();
    }

    if let Some((cmd_part, _)) = raw.split_once(char::is_whitespace) {
        let token = cmd_part.trim();
        return SlashCommand::ALL
            .iter()
            .copied()
            .filter(|cmd| include_mission || !cmd.is_mission_only())
            .filter(|cmd| matches_exact_name(*cmd, token))
            .collect();
    }

    let needle = raw.trim();
    if needle.is_empty() {
        return SlashCommand::ALL
            .iter()
            .copied()
            .filter(|cmd| include_mission || !cmd.is_mission_only())
            .collect();
    }

    let mut scored: Vec<(i32, usize, SlashCommand)> = SlashCommand::ALL
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, cmd)| include_mission || !cmd.is_mission_only())
        .filter_map(|(idx, cmd)| {
            let mut best = fuzzy_score(cmd.name(), needle);
            for alias in cmd.aliases() {
                if let Some(s) = fuzzy_score(alias, needle) {
                    best = Some(best.map_or(s, |prev| prev.max(s)));
                }
            }
            best.map(|score| (score, idx, cmd))
        })
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, cmd)| cmd).collect()
}

/// Resolves `Enter` in the composer when slash mode is active (not dismissed by `Esc`).
pub fn resolve_slash_submit(input: &str, selected: usize, include_mission: bool) -> SlashSubmit {
    let Some(raw) = input.strip_prefix('/') else {
        return SlashSubmit::NotSlash;
    };
    if input.starts_with("//") || input.contains('\n') {
        return SlashSubmit::NotSlash;
    }

    let (cmd_token, arg) = match raw.split_once(char::is_whitespace) {
        Some((c, rest)) => {
            let trimmed = rest.trim();
            (c.trim(), (!trimmed.is_empty()).then(|| trimmed.to_owned()))
        }
        None => (raw.trim(), None),
    };

    if let Some(exact) = SlashCommand::ALL
        .iter()
        .copied()
        .find(|cmd| matches_exact_name(*cmd, cmd_token))
    {
        return SlashSubmit::Execute { cmd: exact, arg };
    }

    if arg.is_none() {
        let matches = filtered_slash_commands(input, include_mission);
        if let Some(cmd) = matches.get(selected).or_else(|| matches.first()).copied() {
            return SlashSubmit::Execute { cmd, arg: None };
        }
    }

    SlashSubmit::Unknown(format!("/{cmd_token}"))
}

fn matches_exact_name(cmd: SlashCommand, token: &str) -> bool {
    cmd.name().eq_ignore_ascii_case(token)
        || cmd
            .aliases()
            .iter()
            .any(|alias| alias.eq_ignore_ascii_case(token))
}

/// Computes the floating popup `Rect` directly above `composer_area`.
pub fn slash_popup_rect(
    composer_area: Rect,
    min_top_y: u16,
    density: UiDensity,
    match_count: usize,
) -> Option<Rect> {
    let aligned = chat_content_rect(composer_area, density);
    let avail_above = composer_area.y.saturating_sub(min_top_y);
    if aligned.width < 20 || avail_above < 3 {
        return None;
    }

    let wanted_rows = u16::try_from(match_count.max(1)).unwrap_or(u16::MAX);
    let height = wanted_rows.saturating_add(2).clamp(3, 10).min(avail_above);
    let width = aligned.width.min(72);
    let y = composer_area.y.saturating_sub(height);
    Some(Rect::new(aligned.x, y, width, height))
}

/// Renders the floating slash-command typeahead popup and returns clickable row rects.
pub fn render_slash_popup(
    frame: &mut Frame<'_>,
    popup_rect: Rect,
    matches: &[SlashCommand],
    selected: usize,
    theme: Theme,
) -> Vec<(Rect, usize)> {
    fill_modal_surface(frame, popup_rect, theme);
    let surface = theme.modal_surface();

    let title = if popup_rect.width >= 48 {
        " Slash Commands (Tab complete · Enter run · Esc dismiss) "
    } else {
        " Commands "
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .style(surface)
        .border_style(theme.on_modal_bg(theme.border(true)))
        .title(Span::styled(title, theme.on_modal_bg(theme.accent_style())));
    let inner = block.inner(popup_rect);
    frame.render_widget(block, popup_rect);

    if inner.width < 4 || inner.height == 0 {
        return Vec::new();
    }

    if matches.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                truncate_chars(
                    " No matching command (Esc then Enter to send literally)",
                    usize::from(inner.width),
                ),
                theme.on_modal_bg(theme.dim()),
            )))
            .style(surface),
            inner,
        );
        return Vec::new();
    }

    let visible_h = usize::from(inner.height);
    let clamped_sel = selected.min(matches.len().saturating_sub(1));
    let scroll_top = if clamped_sel >= visible_h {
        clamped_sel + 1 - visible_h
    } else {
        0
    };

    let mut hit_rows = Vec::with_capacity(visible_h.min(matches.len()));
    let mut lines = Vec::with_capacity(visible_h.min(matches.len()));
    let max_cols = usize::from(inner.width);

    for (vis_idx, (idx, cmd)) in matches
        .iter()
        .enumerate()
        .skip(scroll_top)
        .take(visible_h)
        .enumerate()
    {
        let row_y = inner.y.saturating_add(u16::try_from(vis_idx).unwrap_or(0));
        hit_rows.push((Rect::new(inner.x, row_y, inner.width, 1), idx));

        let cmd_text = match cmd.arg_hint() {
            Some(hint) => format!("/{} {hint}", cmd.name()),
            None => format!("/{}", cmd.name()),
        };
        let left_w = if max_cols >= 44 { 28 } else { 14 };
        let padded_left = format!(
            " {:<width$}",
            truncate_chars(&cmd_text, left_w - 1),
            width = left_w - 1
        );
        let desc_budget = max_cols.saturating_sub(left_w + 1);
        let desc = truncate_chars(cmd.description(), desc_budget);

        let is_selected = idx == clamped_sel;
        let row_style = if is_selected {
            theme.selected_row()
        } else {
            surface
        };
        let cmd_style = if is_selected {
            theme.selected_row()
        } else {
            theme.on_modal_bg(theme.accent_style().add_modifier(Modifier::BOLD))
        };
        let desc_style = if is_selected {
            theme.selected_row()
        } else {
            theme.on_modal_bg(theme.dim())
        };

        let mut spans = vec![Span::styled(padded_left, cmd_style)];
        if desc_budget > 0 {
            spans.push(Span::styled(" ", row_style));
            spans.push(Span::styled(desc, desc_style));
        }
        let used: usize = spans.iter().map(|s| s.content.chars().count()).sum();
        if used < max_cols {
            spans.push(Span::styled(" ".repeat(max_cols - used), row_style));
        }

        lines.push(Line::from(spans).style(row_style));
    }

    frame.render_widget(Paragraph::new(lines).style(surface), inner);
    hit_rows
}
