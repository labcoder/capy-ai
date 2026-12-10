//! Monochrome structural chrome with one semantic accent and transparent background.

use capy_api::models::{SubagentStatus, ThreadAskKind, ThreadStatus};
use ratatui::style::{Color, Modifier, Style};
use tui_markdown::StyleSheet;

use crate::term::ColorSupport;

/// Visual theme for `capy attach`, honoring transparent terminal backgrounds
/// and degrading cleanly across `TrueColor`, ANSI-256, ANSI-16, and `--no-color`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub color: ColorSupport,
}

impl Theme {
    /// Builds a theme from detected terminal color support and `--no-color`.
    pub const fn new(color_enabled: bool, support: ColorSupport) -> Self {
        Self {
            color: if color_enabled {
                support
            } else {
                ColorSupport::None
            },
        }
    }

    /// Returns whether any ANSI colors are emitted.
    pub const fn has_color(self) -> bool {
        self.color.is_supported()
    }

    /// Single semantic accent color used for active focus rings and streaming rail.
    pub const fn accent(self) -> Color {
        match self.color {
            ColorSupport::None => Color::Reset,
            ColorSupport::TrueColor => Color::Rgb(110, 178, 240),
            ColorSupport::Ansi256 => Color::Indexed(75),
            ColorSupport::Ansi16 => Color::Cyan,
        }
    }

    /// Muted hairline chrome color for unfocused borders and metadata.
    pub const fn muted(self) -> Color {
        match self.color {
            ColorSupport::None => Color::Reset,
            ColorSupport::TrueColor => Color::Rgb(118, 124, 136),
            ColorSupport::Ansi256 => Color::Indexed(244),
            ColorSupport::Ansi16 => Color::DarkGray,
        }
    }

    /// Subtle secondary text color for timestamps and hints.
    pub const fn subtle(self) -> Color {
        match self.color {
            ColorSupport::None => Color::Reset,
            ColorSupport::TrueColor => Color::Rgb(150, 156, 168),
            ColorSupport::Ansi256 => Color::Indexed(248),
            ColorSupport::Ansi16 => Color::Gray,
        }
    }

    /// Style for primary foreground text on a transparent background.
    pub const fn text(self) -> Style {
        Style::new()
    }

    /// Style for muted chrome, dividers, and secondary labels.
    pub const fn dim(self) -> Style {
        if self.has_color() {
            Style::new().fg(self.muted())
        } else {
            Style::new().add_modifier(Modifier::DIM)
        }
    }

    /// Style for pane borders based on active focus.
    pub const fn border(self, focused: bool) -> Style {
        if focused {
            if self.has_color() {
                Style::new().fg(self.accent())
            } else {
                Style::new().add_modifier(Modifier::BOLD)
            }
        } else {
            self.dim()
        }
    }

    /// Style for highlighted rows (subagents list, modals).
    pub const fn selected_row(self) -> Style {
        if self.has_color() {
            Style::new()
                .fg(self.accent())
                .add_modifier(Modifier::BOLD)
                .add_modifier(Modifier::REVERSED)
        } else {
            Style::new().add_modifier(Modifier::REVERSED)
        }
    }

    /// Style for focused accent badges/pills.
    pub const fn accent_style(self) -> Style {
        if self.has_color() {
            Style::new().fg(self.accent())
        } else {
            Style::new().add_modifier(Modifier::BOLD)
        }
    }

    /// Style for the active streaming blockquote rail (`▍`).
    pub const fn streaming_rail(self) -> Style {
        if self.has_color() {
            Style::new().fg(self.accent())
        } else {
            Style::new().add_modifier(Modifier::BOLD)
        }
    }

    /// Style for inline/clickable link text.
    pub const fn link(self) -> Style {
        if self.has_color() {
            Style::new()
                .fg(self.accent())
                .add_modifier(Modifier::UNDERLINED)
        } else {
            Style::new().add_modifier(Modifier::UNDERLINED)
        }
    }

    /// Style for warning / needs-you semantic emphasis (never flashing).
    pub const fn warning(self) -> Style {
        let fg = match self.color {
            ColorSupport::None => return Style::new().add_modifier(Modifier::BOLD),
            ColorSupport::TrueColor => Color::Rgb(234, 179, 88),
            ColorSupport::Ansi256 => Color::Indexed(215),
            ColorSupport::Ansi16 => Color::Yellow,
        };
        Style::new().fg(fg)
    }

    /// Style for error / failed semantic emphasis.
    pub const fn error(self) -> Style {
        let fg = match self.color {
            ColorSupport::None => return Style::new().add_modifier(Modifier::BOLD),
            ColorSupport::TrueColor => Color::Rgb(232, 108, 108),
            ColorSupport::Ansi256 => Color::Indexed(203),
            ColorSupport::Ansi16 => Color::Red,
        };
        Style::new().fg(fg)
    }

    /// Style for done / confirmed semantic emphasis.
    pub const fn success(self) -> Style {
        let fg = match self.color {
            ColorSupport::None => return Style::new(),
            ColorSupport::TrueColor => Color::Rgb(116, 198, 138),
            ColorSupport::Ansi256 => Color::Indexed(114),
            ColorSupport::Ansi16 => Color::Green,
        };
        Style::new().fg(fg)
    }

    /// Semantic status dot glyph + style for a thread.
    pub const fn thread_status_dot(
        self,
        status: &ThreadStatus,
        needs_you: bool,
    ) -> (&'static str, Style) {
        if needs_you {
            return ("●", self.warning());
        }
        match status {
            ThreadStatus::Working | ThreadStatus::Waiting => ("●", self.accent_style()),
            ThreadStatus::Failed => ("●", self.error()),
            ThreadStatus::Idle | ThreadStatus::Archived | ThreadStatus::Unknown(_) => {
                ("○", self.dim())
            }
        }
    }

    /// Semantic status dot glyph + style for a subagent.
    pub const fn subagent_status_dot(self, status: &SubagentStatus) -> (&'static str, Style) {
        match status {
            SubagentStatus::Working | SubagentStatus::Waiting => ("●", self.accent_style()),
            SubagentStatus::Done => ("●", self.success()),
            SubagentStatus::Failed => ("●", self.error()),
            SubagentStatus::Idle | SubagentStatus::Unknown(_) => ("○", self.dim()),
        }
    }

    /// Ask-banner badge style based on `ThreadAskKind`.
    pub const fn ask_style(self, kind: &ThreadAskKind) -> Style {
        match kind {
            ThreadAskKind::Conversation => self.warning().add_modifier(Modifier::BOLD),
            ThreadAskKind::Credits => self.error().add_modifier(Modifier::BOLD),
            ThreadAskKind::Environment
            | ThreadAskKind::Mcp
            | ThreadAskKind::Desktop
            | ThreadAskKind::Feedback
            | ThreadAskKind::Terminal
            | ThreadAskKind::Unknown(_) => self.warning(),
        }
    }

    /// Builds a transparent-background `tui-markdown` style sheet.
    pub const fn markdown_style_sheet(self) -> CapyMarkdownStyleSheet {
        CapyMarkdownStyleSheet { theme: self }
    }
}

/// Transparent-background `tui_markdown::StyleSheet` avoiding opaque fills.
#[derive(Debug, Clone, Copy)]
pub struct CapyMarkdownStyleSheet {
    theme: Theme,
}

impl StyleSheet for CapyMarkdownStyleSheet {
    fn heading(&self, level: u8) -> Style {
        match level {
            1 => Style::new().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
            2 => Style::new().add_modifier(Modifier::BOLD),
            _ => Style::new().add_modifier(Modifier::BOLD | Modifier::ITALIC),
        }
    }

    fn code(&self) -> Style {
        if self.theme.has_color() {
            Style::new().fg(self.theme.subtle())
        } else {
            Style::new().add_modifier(Modifier::DIM)
        }
    }

    fn link(&self) -> Style {
        self.theme.link()
    }

    fn blockquote(&self) -> Style {
        self.theme.dim()
    }

    fn heading_meta(&self) -> Style {
        self.theme.dim()
    }

    fn metadata_block(&self) -> Style {
        self.theme.dim()
    }

    fn html(&self) -> Style {
        self.theme.dim()
    }

    fn math_inline(&self) -> Style {
        self.theme.accent_style().add_modifier(Modifier::ITALIC)
    }

    fn math_display(&self) -> Style {
        self.theme.accent_style()
    }
}
