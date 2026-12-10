//! Calm structural chrome, Capy-web surfaces, semantic accent, and syntax palette.

use capy_api::models::{SubagentStatus, ThreadAskKind, ThreadStatus};
use ratatui::style::{Color, Modifier, Style};
use tui_markdown::StyleSheet;

use crate::term::ColorSupport;

/// Visual theme for `capy attach` and `capy tui`, honoring transparent terminal
/// backgrounds and degrading cleanly across `TrueColor`, ANSI-256, ANSI-16, and `--no-color`.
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

    /// Muted chrome color for unfocused outlines and secondary metadata.
    pub const fn muted(self) -> Color {
        match self.color {
            ColorSupport::None => Color::Reset,
            ColorSupport::TrueColor => Color::Rgb(118, 124, 136),
            ColorSupport::Ansi256 => Color::Indexed(244),
            ColorSupport::Ansi16 => Color::DarkGray,
        }
    }

    /// Subtle secondary text color for timestamps, blockquotes, and hints.
    pub const fn subtle(self) -> Color {
        match self.color {
            ColorSupport::None => Color::Reset,
            ColorSupport::TrueColor => Color::Rgb(154, 162, 176),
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

    /// Style for quiet structural hairlines (`─`, `│`) that divide panes cleanly.
    pub const fn hairline(self) -> Style {
        match self.color {
            ColorSupport::None => Style::new().add_modifier(Modifier::DIM),
            ColorSupport::TrueColor => Style::new().fg(Color::Rgb(64, 70, 82)),
            ColorSupport::Ansi256 => Style::new().fg(Color::Indexed(238)),
            ColorSupport::Ansi16 => Style::new().fg(Color::DarkGray),
        }
    }

    /// Style for subtle secondary copy (blockquotes, captions).
    pub const fn subtle_text(self) -> Style {
        if self.has_color() {
            Style::new().fg(self.subtle())
        } else {
            Style::new().add_modifier(Modifier::DIM)
        }
    }

    /// Style for composer borders and pane indicators based on active focus.
    pub const fn border(self, focused: bool) -> Style {
        if focused {
            if self.has_color() {
                Style::new().fg(self.accent())
            } else {
                Style::new().add_modifier(Modifier::BOLD)
            }
        } else {
            self.hairline()
        }
    }

    /// Style for highlighted rows (sidebar tree, subagents list, modals).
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

    /// Subtle tinted background fill for Capy-web user bubbles (`TrueColor` / 256-color only).
    pub const fn user_bubble_bg(self) -> Option<Color> {
        match self.color {
            ColorSupport::TrueColor => Some(Color::Rgb(34, 41, 56)),
            ColorSupport::Ansi256 => Some(Color::Indexed(236)),
            ColorSupport::Ansi16 | ColorSupport::None => None,
        }
    }

    /// Rounded outline style for Capy-web user bubbles.
    pub const fn user_bubble_border(self) -> Style {
        match self.color {
            ColorSupport::TrueColor => Style::new().fg(Color::Rgb(74, 96, 130)),
            ColorSupport::Ansi256 => Style::new().fg(Color::Indexed(67)),
            ColorSupport::Ansi16 => Style::new().fg(Color::Cyan),
            ColorSupport::None => Style::new().add_modifier(Modifier::DIM),
        }
    }

    /// Label style inside a user bubble header (`You`).
    pub const fn user_bubble_label(self) -> Style {
        self.accent_style().add_modifier(Modifier::BOLD)
    }

    /// Body text style inside a user bubble.
    pub const fn user_bubble_text(self) -> Style {
        match self.user_bubble_bg() {
            Some(bg) => Style::new().bg(bg),
            None => Style::new(),
        }
    }

    /// Subtle dark card surface for fenced code blocks (`TrueColor` / 256-color only).
    pub const fn code_card_bg(self) -> Option<Color> {
        match self.color {
            ColorSupport::TrueColor => Some(Color::Rgb(28, 32, 40)),
            ColorSupport::Ansi256 => Some(Color::Indexed(235)),
            ColorSupport::Ansi16 | ColorSupport::None => None,
        }
    }

    /// Border style for fenced code cards.
    pub const fn code_card_border(self) -> Style {
        match self.color {
            ColorSupport::TrueColor => Style::new().fg(Color::Rgb(68, 76, 92)),
            ColorSupport::Ansi256 => Style::new().fg(Color::Indexed(240)),
            ColorSupport::Ansi16 => Style::new().fg(Color::DarkGray),
            ColorSupport::None => Style::new().add_modifier(Modifier::DIM),
        }
    }

    /// Language badge style in a code card header (`╭─ rust ──`).
    pub const fn code_lang_badge(self) -> Style {
        if self.has_color() {
            Style::new().fg(self.subtle()).add_modifier(Modifier::BOLD)
        } else {
            Style::new().add_modifier(Modifier::BOLD)
        }
    }

    /// Applies the code card background surface (when supported) onto a token style.
    pub const fn on_code_bg(self, style: Style) -> Style {
        match self.code_card_bg() {
            Some(bg) => style.bg(bg),
            None => style,
        }
    }

    /// Syntax highlighting color for language keywords.
    pub const fn syn_keyword(self) -> Style {
        let base = match self.color {
            ColorSupport::None => Style::new().add_modifier(Modifier::BOLD),
            ColorSupport::TrueColor => Style::new().fg(Color::Rgb(198, 120, 221)),
            ColorSupport::Ansi256 => Style::new().fg(Color::Indexed(176)),
            ColorSupport::Ansi16 => Style::new().fg(Color::Magenta),
        };
        self.on_code_bg(base)
    }

    /// Syntax highlighting color for types and `PascalCase` symbols.
    pub const fn syn_type(self) -> Style {
        let base = match self.color {
            ColorSupport::None => Style::new(),
            ColorSupport::TrueColor => Style::new().fg(Color::Rgb(229, 192, 123)),
            ColorSupport::Ansi256 => Style::new().fg(Color::Indexed(180)),
            ColorSupport::Ansi16 => Style::new().fg(Color::Yellow),
        };
        self.on_code_bg(base)
    }

    /// Syntax highlighting color for string and char literals.
    pub const fn syn_string(self) -> Style {
        let base = match self.color {
            ColorSupport::None => Style::new(),
            ColorSupport::TrueColor => Style::new().fg(Color::Rgb(152, 195, 121)),
            ColorSupport::Ansi256 => Style::new().fg(Color::Indexed(114)),
            ColorSupport::Ansi16 => Style::new().fg(Color::Green),
        };
        self.on_code_bg(base)
    }

    /// Syntax highlighting color for comments.
    pub const fn syn_comment(self) -> Style {
        let base = match self.color {
            ColorSupport::None => Style::new().add_modifier(Modifier::DIM),
            ColorSupport::TrueColor => Style::new()
                .fg(Color::Rgb(114, 122, 138))
                .add_modifier(Modifier::ITALIC),
            ColorSupport::Ansi256 => Style::new()
                .fg(Color::Indexed(243))
                .add_modifier(Modifier::ITALIC),
            ColorSupport::Ansi16 => Style::new().fg(Color::DarkGray),
        };
        self.on_code_bg(base)
    }

    /// Syntax highlighting color for numeric literals.
    pub const fn syn_number(self) -> Style {
        let base = match self.color {
            ColorSupport::None => Style::new(),
            ColorSupport::TrueColor => Style::new().fg(Color::Rgb(209, 154, 102)),
            ColorSupport::Ansi256 => Style::new().fg(Color::Indexed(173)),
            ColorSupport::Ansi16 => Style::new().fg(Color::Yellow),
        };
        self.on_code_bg(base)
    }

    /// Syntax highlighting color for macros, attributes, keys, variables, and decorators.
    pub const fn syn_macro(self) -> Style {
        let base = match self.color {
            ColorSupport::None => Style::new(),
            ColorSupport::TrueColor => Style::new().fg(Color::Rgb(97, 175, 239)),
            ColorSupport::Ansi256 => Style::new().fg(Color::Indexed(75)),
            ColorSupport::Ansi16 => Style::new().fg(Color::Cyan),
        };
        self.on_code_bg(base)
    }

    /// Default foreground text inside a highlighted code card.
    pub const fn syn_plain(self) -> Style {
        self.on_code_bg(Style::new())
    }

    /// Graceful muted monochrome style for unknown code block languages.
    pub const fn syn_monochrome(self) -> Style {
        self.on_code_bg(self.subtle_text())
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

    /// Builds a clean `tui-markdown` style sheet with distinct headings, inline code chips, and links.
    pub const fn markdown_style_sheet(self) -> CapyMarkdownStyleSheet {
        CapyMarkdownStyleSheet { theme: self }
    }
}

/// Editorial `tui_markdown::StyleSheet` with heading hierarchy and inline code chips.
#[derive(Debug, Clone, Copy)]
pub struct CapyMarkdownStyleSheet {
    theme: Theme,
}

impl StyleSheet for CapyMarkdownStyleSheet {
    fn heading(&self, level: u8) -> Style {
        match level {
            1 => self.theme.accent_style().add_modifier(Modifier::BOLD),
            2 => Style::new().add_modifier(Modifier::BOLD),
            _ => self.theme.subtle_text().add_modifier(Modifier::BOLD),
        }
    }

    fn heading_marker(&self, _level: u8) -> &'static str {
        ""
    }

    fn code(&self) -> Style {
        match self.theme.color {
            ColorSupport::TrueColor => Style::new()
                .fg(Color::Rgb(226, 185, 132))
                .bg(Color::Rgb(38, 43, 54)),
            ColorSupport::Ansi256 => Style::new().fg(Color::Indexed(216)).bg(Color::Indexed(236)),
            ColorSupport::Ansi16 => Style::new().fg(Color::Yellow),
            ColorSupport::None => Style::new().add_modifier(Modifier::DIM),
        }
    }

    fn link(&self) -> Style {
        self.theme.link()
    }

    fn blockquote(&self) -> Style {
        self.theme.subtle_text().add_modifier(Modifier::ITALIC)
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
