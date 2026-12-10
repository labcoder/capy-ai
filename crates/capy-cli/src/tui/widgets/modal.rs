//! Centered modals: Command Palette, Model Picker, and Help overlay.

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};

use crate::tui::state::{AttachState, ModalKind};
use crate::tui::theme::Theme;

pub fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &AttachState,
    modal: &ModalKind,
    theme: Theme,
) -> Rect {
    let rect = modal_rect(area, modal);
    frame.render_widget(Clear, rect);

    match modal {
        ModalKind::CommandPalette { query, selected } => {
            render_command_palette(frame, rect, query, *selected, theme);
        }
        ModalKind::ModelPicker { query, selected } => {
            render_model_picker(frame, rect, state, query, *selected, theme);
        }
        ModalKind::Help => {
            render_help(frame, rect, theme);
        }
    }

    rect
}

pub(crate) fn modal_rect(area: Rect, modal: &ModalKind) -> Rect {
    let (target_w, target_h) = match modal {
        ModalKind::CommandPalette { .. } => (64, 18),
        ModalKind::ModelPicker { .. } => (56, 13),
        ModalKind::Help => (66, 21),
    };
    let width = target_w
        .min(area.width.saturating_sub(4))
        .max(24)
        .min(area.width);
    let height = target_h
        .min(area.height.saturating_sub(2))
        .max(8)
        .min(area.height);
    let x = area.x + area.width.saturating_sub(width) / 2;
    let y = area.y + area.height.saturating_sub(height) / 2;
    Rect::new(x, y, width, height)
}

fn render_command_palette(
    frame: &mut Frame<'_>,
    rect: Rect,
    query: &str,
    selected: usize,
    theme: Theme,
) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme.border(true))
        .title(Span::styled(" Command Palette ", theme.accent_style()));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    if inner.width == 0 || inner.height < 2 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(inner);

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" > ", theme.accent_style()),
            Span::styled(query, theme.text()),
        ])),
        chunks[0],
    );

    let items = AttachState::filtered_palette_commands(query);
    let mut lines = Vec::new();
    for (idx, cmd) in items.iter().enumerate() {
        let is_sel = idx == selected;
        let shortcut = cmd.shortcut();
        let line = if shortcut.is_empty() {
            Line::from(format!(" {}", cmd.label()))
        } else {
            Line::from(vec![
                Span::raw(format!(" {} ", cmd.label())),
                Span::styled(format!("[{shortcut}]"), theme.dim()),
            ])
        };
        lines.push(if is_sel {
            line.style(theme.selected_row())
        } else {
            line
        });
    }
    if lines.is_empty() {
        lines.push(Line::from(Span::styled(
            " No matching commands",
            theme.dim(),
        )));
    }
    frame.render_widget(Paragraph::new(lines), chunks[1]);
}

fn render_model_picker(
    frame: &mut Frame<'_>,
    rect: Rect,
    state: &AttachState,
    query: &str,
    selected: usize,
    theme: Theme,
) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme.border(true))
        .title(Span::styled(
            " Model Picker (Alt+M / F3) ",
            theme.accent_style(),
        ));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    if inner.width == 0 || inner.height < 2 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(inner);

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" filter: ", theme.dim()),
            Span::styled(query, theme.text()),
        ])),
        chunks[0],
    );

    let models = state.filtered_models(query);
    let current = state.active_model_label();
    let lines: Vec<Line<'static>> = models
        .iter()
        .enumerate()
        .map(|(idx, model)| {
            let marker = if current == Some(model.as_str()) {
                "● "
            } else {
                "  "
            };
            let line = Line::from(format!(" {marker}{model}"));
            if idx == selected {
                line.style(theme.selected_row())
            } else {
                line
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), chunks[1]);
}

fn render_help(frame: &mut Frame<'_>, rect: Rect, theme: Theme) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme.border(true))
        .title(Span::styled(
            " Keybindings (? / Esc to close) ",
            theme.accent_style(),
        ));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let entries = [
        ("Navigation", ""),
        ("  i / Tab", "Focus composer"),
        ("  j / k / ↑ / ↓", "Scroll transcript (toggles follow)"),
        (
            "  PgUp / PgDn / Home / G",
            "Page scroll / top / follow bottom",
        ),
        ("  g", "Cycle inline images (auto/halfblocks/off)"),
        ("  s", "Toggle subagents drawer"),
        ("  t", "Expand / collapse tool-call details"),
        ("  o", "Open thread URL in browser"),
        ("  r", "Refresh thread & subagents"),
        ("  Ctrl+P / :", "Command palette"),
        ("  q / Ctrl+C", "Exit cleanly"),
        ("Composer", ""),
        ("  Enter", "Send message (or confirm paste chip)"),
        ("  Ctrl+J / \\ + Enter / Shift+Enter", "Insert newline"),
        ("  Alt+D / F2", "Cycle delivery (steer/interrupt/queue)"),
        ("  Alt+M / F3", "Open model picker"),
        ("  Alt+X", "Toggle mouse capture (native copy)"),
        ("  Esc", "Cancel paste chip or leave composer"),
    ];

    let lines: Vec<Line<'static>> = entries
        .iter()
        .map(|(k, desc)| {
            if desc.is_empty() {
                Line::from(Span::styled((*k).to_owned(), theme.accent_style()))
            } else {
                Line::from(vec![
                    Span::styled(format!("{k:<34}"), theme.text()),
                    Span::styled((*desc).to_owned(), theme.dim()),
                ])
            }
        })
        .collect();

    frame.render_widget(Paragraph::new(lines), inner);
}
