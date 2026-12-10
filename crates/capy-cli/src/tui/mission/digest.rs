//! Captain Digest Inspector drawer (`NOTES.md` / `DIGEST.md` via `get_captain_digest`).

use std::collections::BTreeMap;

use capy_api::models::CaptainDigest;
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::term::osc8::LinkSpan;
use crate::term::sanitize::sanitize_single_line;
use crate::tui::theme::Theme;
use crate::tui::widgets::transcript::{extract_line_links, render_markdown_lines};

/// Load status for a single Captain's cached digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DigestLoadStatus {
    Loading,
    Loaded(CaptainDigest),
    Failed(String),
}

/// State of the Captain Digest Inspector drawer.
#[derive(Debug, Default)]
pub struct DigestState {
    pub open: bool,
    pub captain_id: Option<String>,
    pub captain_name: Option<String>,
    pub cache: BTreeMap<String, DigestLoadStatus>,
    pub scroll: u16,
    pub last_max_scroll: u16,
    pub last_viewport_height: u16,
}

impl DigestState {
    /// Scrolls the digest drawer up by `lines`.
    pub fn scroll_up(&mut self, lines: u16) {
        self.scroll = self.scroll.saturating_sub(lines);
    }

    /// Scrolls the digest drawer down by `lines`.
    pub fn scroll_down(&mut self, lines: u16) {
        self.scroll = self.scroll.saturating_add(lines).min(self.last_max_scroll);
    }

    /// Jumps to the top of the digest drawer.
    pub fn scroll_top(&mut self) {
        self.scroll = 0;
    }

    /// Jumps to the bottom of the digest drawer.
    pub fn scroll_bottom(&mut self) {
        self.scroll = self.last_max_scroll;
    }

    /// Returns the cached status for the currently inspected Captain.
    pub fn active_status(&self) -> Option<&DigestLoadStatus> {
        let id = self.captain_id.as_deref()?;
        self.cache.get(id)
    }
}

/// Layout metrics and OSC 8 links emitted by [`render_digest`].
#[derive(Debug, Default)]
pub struct DigestRenderOutput {
    pub links: Vec<LinkSpan>,
    pub max_scroll: u16,
    pub viewport_height: u16,
}

/// Renders the Captain Digest Inspector drawer into `area`.
#[allow(clippy::too_many_lines)]
pub fn render_digest(
    frame: &mut Frame<'_>,
    area: Rect,
    digest: &DigestState,
    focused: bool,
    theme: Theme,
) -> DigestRenderOutput {
    let captain_label = digest
        .captain_name
        .as_deref()
        .map(sanitize_single_line)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Captain".to_owned());

    let file_suffix = match digest.active_status() {
        Some(DigestLoadStatus::Loaded(d)) => {
            let path = d.path.as_ref().map_or_else(
                || "DIGEST.md".to_owned(),
                |p| sanitize_single_line(p.as_str()),
            );
            format!(" · {path}")
        }
        _ => String::new(),
    };

    if area.width < 6 || area.height < 3 {
        return DigestRenderOutput::default();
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
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(1),
        ])
        .split(padded);

    let title = format!("Digest: {captain_label}{file_suffix} [d]");
    let title_style = if focused {
        theme.accent_style().add_modifier(Modifier::BOLD)
    } else {
        theme.subtle_text().add_modifier(Modifier::BOLD)
    };
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(title, title_style))),
        chunks[0],
    );
    crate::tui::widgets::render_h_hairline(frame, chunks[1], theme);

    let inner = chunks[2];
    if inner.width == 0 || inner.height == 0 {
        return DigestRenderOutput::default();
    }

    let max_cols = usize::from(inner.width.max(8));
    let lines: Vec<Line<'static>> = match digest.active_status() {
        None => wrap_styled(
            "Select a Captain to inspect its digest.",
            theme.dim(),
            max_cols,
        ),
        Some(DigestLoadStatus::Loading) => wrap_styled(
            &format!("Loading digest for {captain_label}…"),
            theme.dim(),
            max_cols,
        ),
        Some(DigestLoadStatus::Failed(err)) => wrap_styled(
            &format!("Failed to load digest: {}", sanitize_single_line(err)),
            theme.error(),
            max_cols,
        ),
        Some(DigestLoadStatus::Loaded(d)) => {
            let mut out = Vec::new();
            if let Some(updated) = d
                .updated_at
                .as_deref()
                .map(sanitize_single_line)
                .filter(|s| !s.is_empty())
            {
                out.extend(wrap_styled(
                    &format!("Updated: {updated}"),
                    theme.dim(),
                    max_cols,
                ));
                out.push(Line::default());
            }
            match d.markdown.as_deref().map(str::trim) {
                Some(md) if !md.is_empty() => {
                    out.extend(render_markdown_lines(md, theme, inner.width));
                }
                _ => {
                    out.extend(wrap_styled(
                        &format!("No digest available for {captain_label} yet."),
                        theme.dim(),
                        max_cols,
                    ));
                }
            }
            out
        }
    };

    let total = u16::try_from(lines.len()).unwrap_or(u16::MAX);
    let max_scroll = total.saturating_sub(inner.height);
    let start = usize::from(digest.scroll.min(max_scroll));
    let end = (start + usize::from(inner.height)).min(lines.len());

    let mut link_spans = Vec::new();
    let mut visible = Vec::with_capacity(end.saturating_sub(start));
    for (offset, line) in lines[start..end].iter().enumerate() {
        let y = inner.y.saturating_add(u16::try_from(offset).unwrap_or(0));
        extract_line_links(line, inner.x, y, inner.width, &mut link_spans);
        visible.push(line.clone());
    }

    frame.render_widget(Paragraph::new(visible), inner);

    DigestRenderOutput {
        links: link_spans,
        max_scroll,
        viewport_height: inner.height,
    }
}

fn wrap_styled(text: &str, style: ratatui::style::Style, max_cols: usize) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let word_len = word.chars().count();
        let cur_len = current.chars().count();
        if cur_len > 0 && cur_len + 1 + word_len > max_cols {
            lines.push(Line::from(Span::styled(
                std::mem::take(&mut current),
                style,
            )));
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
    }
    if !current.is_empty() || lines.is_empty() {
        lines.push(Line::from(Span::styled(current, style)));
    }
    lines
}
