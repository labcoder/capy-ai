//! Calm structural chrome, theme presets, Captain avatar tinting, and syntax palette.

use capy_api::models::{
    CaptainAvatar, CaptainAvatarKind, SubagentStatus, ThreadAskKind, ThreadStatus,
};
use ratatui::style::{Color, Modifier, Style};
use tui_markdown::StyleSheet;

use crate::config::ThemePreset;
use crate::term::ColorSupport;
use crate::term::sanitize::sanitize_single_line;

/// Visual theme for `capy attach` and `capy tui`, honoring transparent terminal
/// backgrounds and degrading cleanly across `TrueColor`, ANSI-256, ANSI-16, and `--no-color`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub color: ColorSupport,
    pub preset: ThemePreset,
    pub captain_tint: Option<(u8, u8, u8)>,
}

impl Theme {
    /// Builds a theme from detected terminal color support and `--no-color` using `ThemePreset::Auto`.
    pub const fn new(color_enabled: bool, support: ColorSupport) -> Self {
        Self::with_preset(color_enabled, support, ThemePreset::Auto)
    }

    /// Builds a theme from detected terminal color support, `--no-color`, and a `ThemePreset`.
    pub const fn with_preset(
        color_enabled: bool,
        support: ColorSupport,
        preset: ThemePreset,
    ) -> Self {
        Self {
            color: if color_enabled {
                support
            } else {
                ColorSupport::None
            },
            preset,
            captain_tint: None,
        }
    }

    /// Returns a copy of this theme with `preset` selected.
    #[must_use]
    pub const fn with_selected_preset(mut self, preset: ThemePreset) -> Self {
        self.preset = preset;
        self
    }

    /// Returns a copy of this theme with an optional Captain RGB accent override.
    #[must_use]
    pub const fn with_captain_tint(mut self, tint: Option<(u8, u8, u8)>) -> Self {
        self.captain_tint = tint;
        self
    }

    /// Effective color tier after accounting for `ThemePreset::Mono` and `--no-color`.
    pub const fn effective_color(self) -> ColorSupport {
        if matches!(self.preset, ThemePreset::Mono) {
            ColorSupport::None
        } else {
            self.color
        }
    }

    /// Returns whether any chromatic ANSI colors are emitted.
    pub const fn has_color(self) -> bool {
        self.effective_color().is_supported()
    }

    /// Single semantic accent color used for active focus rings and streaming rail.
    pub const fn accent(self) -> Color {
        match self.effective_color() {
            ColorSupport::None => Color::Reset,
            ColorSupport::TrueColor => match self.preset {
                ThemePreset::Auto => Color::Rgb(110, 178, 240),
                ThemePreset::CapyWarm => Color::Rgb(217, 164, 65),
                ThemePreset::Catppuccin => Color::Rgb(180, 190, 254),
                ThemePreset::TokyoNight => Color::Rgb(122, 162, 247),
                ThemePreset::CharmRose => Color::Rgb(255, 121, 198),
                ThemePreset::Mono => Color::Reset,
            },
            ColorSupport::Ansi256 => match self.preset {
                ThemePreset::Auto => Color::Indexed(75),
                ThemePreset::CapyWarm => Color::Indexed(179),
                ThemePreset::Catppuccin => Color::Indexed(147),
                ThemePreset::TokyoNight => Color::Indexed(111),
                ThemePreset::CharmRose => Color::Indexed(212),
                ThemePreset::Mono => Color::Reset,
            },
            ColorSupport::Ansi16 => match self.preset {
                ThemePreset::Auto => Color::Cyan,
                ThemePreset::CapyWarm => Color::Yellow,
                ThemePreset::Catppuccin | ThemePreset::TokyoNight => Color::Blue,
                ThemePreset::CharmRose => Color::Magenta,
                ThemePreset::Mono => Color::Reset,
            },
        }
    }

    /// Accent color honoring an active Captain's `avatar.background` tint when available.
    pub const fn effective_accent(self) -> Color {
        if !self.has_color() {
            return Color::Reset;
        }
        match self.captain_tint {
            Some(rgb) => self.tint_color(rgb),
            None => self.accent(),
        }
    }

    /// Style for the active Captain indicator / header badge, using `captain_tint` when present.
    pub const fn effective_accent_style(self) -> Style {
        if self.has_color() {
            Style::new().fg(self.effective_accent())
        } else {
            Style::new().add_modifier(Modifier::BOLD)
        }
    }

    /// Maps an arbitrary RGB triplet to the current terminal color tier (`Color::Reset` under `Mono` / `--no-color`).
    pub const fn tint_color(self, rgb: (u8, u8, u8)) -> Color {
        let lifted = ensure_readable_rgb(rgb);
        match self.effective_color() {
            ColorSupport::None => Color::Reset,
            ColorSupport::TrueColor => Color::Rgb(lifted.0, lifted.1, lifted.2),
            ColorSupport::Ansi256 => Color::Indexed(rgb_to_ansi256(lifted.0, lifted.1, lifted.2)),
            ColorSupport::Ansi16 => rgb_to_ansi16(lifted.0, lifted.1, lifted.2),
        }
    }

    /// Muted chrome color for unfocused outlines and secondary metadata.
    pub const fn muted(self) -> Color {
        match self.effective_color() {
            ColorSupport::None => Color::Reset,
            ColorSupport::TrueColor => match self.preset {
                ThemePreset::CapyWarm => Color::Rgb(132, 126, 108),
                ThemePreset::Catppuccin => Color::Rgb(127, 132, 156),
                ThemePreset::TokyoNight => Color::Rgb(108, 118, 148),
                ThemePreset::CharmRose => Color::Rgb(138, 120, 140),
                ThemePreset::Auto | ThemePreset::Mono => Color::Rgb(118, 124, 136),
            },
            ColorSupport::Ansi256 => Color::Indexed(244),
            ColorSupport::Ansi16 => Color::DarkGray,
        }
    }

    /// Subtle secondary text color for timestamps, blockquotes, and hints.
    pub const fn subtle(self) -> Color {
        match self.effective_color() {
            ColorSupport::None => Color::Reset,
            ColorSupport::TrueColor => match self.preset {
                ThemePreset::CapyWarm => Color::Rgb(176, 168, 140),
                ThemePreset::Catppuccin => Color::Rgb(166, 173, 200),
                ThemePreset::TokyoNight => Color::Rgb(152, 168, 206),
                ThemePreset::CharmRose => Color::Rgb(186, 158, 192),
                ThemePreset::Auto | ThemePreset::Mono => Color::Rgb(154, 162, 176),
            },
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

    /// Whisper-quiet single-ink style for the 8x8 Bayer Braille dither fabric.
    pub const fn dither_ink(self) -> Style {
        match self.effective_color() {
            ColorSupport::None => Style::new().add_modifier(Modifier::DIM),
            ColorSupport::TrueColor => Style::new().fg(match self.preset {
                ThemePreset::CapyWarm => Color::Rgb(102, 98, 62),
                ThemePreset::Catppuccin => Color::Rgb(86, 92, 126),
                ThemePreset::TokyoNight => Color::Rgb(68, 86, 126),
                ThemePreset::CharmRose => Color::Rgb(112, 74, 108),
                ThemePreset::Auto => Color::Rgb(74, 88, 112),
                ThemePreset::Mono => return Style::new().add_modifier(Modifier::DIM),
            }),
            ColorSupport::Ansi256 => Style::new().fg(Color::Indexed(239)),
            ColorSupport::Ansi16 => Style::new().fg(Color::DarkGray),
        }
    }

    /// Style for quiet structural hairlines (`─`, `│`) that divide panes cleanly.
    pub const fn hairline(self) -> Style {
        match self.effective_color() {
            ColorSupport::None => Style::new().add_modifier(Modifier::DIM),
            ColorSupport::TrueColor => match self.preset {
                ThemePreset::CapyWarm => Style::new().fg(Color::Rgb(82, 78, 58)),
                ThemePreset::Catppuccin => Style::new().fg(Color::Rgb(72, 76, 98)),
                ThemePreset::TokyoNight => Style::new().fg(Color::Rgb(60, 70, 96)),
                ThemePreset::CharmRose => Style::new().fg(Color::Rgb(88, 66, 88)),
                ThemePreset::Auto | ThemePreset::Mono => Style::new().fg(Color::Rgb(64, 70, 82)),
            },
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

    /// Solid elevated surface fill color for modals and floating popups (`TrueColor` / 256-color).
    pub const fn modal_surface_bg(self) -> Option<Color> {
        match self.effective_color() {
            ColorSupport::TrueColor => Some(match self.preset {
                ThemePreset::CapyWarm => Color::Rgb(30, 28, 22),
                ThemePreset::Catppuccin => Color::Rgb(24, 24, 37),
                ThemePreset::TokyoNight => Color::Rgb(22, 26, 38),
                ThemePreset::CharmRose => Color::Rgb(30, 22, 34),
                ThemePreset::Auto | ThemePreset::Mono => Color::Rgb(22, 26, 36),
            }),
            ColorSupport::Ansi256 => Some(Color::Indexed(235)),
            ColorSupport::Ansi16 | ColorSupport::None => None,
        }
    }

    /// Solid elevated surface style for modals and the floating `/` popup.
    pub const fn modal_surface(self) -> Style {
        match self.modal_surface_bg() {
            Some(bg) => Style::new().bg(bg),
            None => Style::new(),
        }
    }

    /// Applies the modal surface background (when supported) onto `style`.
    pub const fn on_modal_bg(self, style: Style) -> Style {
        match self.modal_surface_bg() {
            Some(bg) => style.bg(bg),
            None => style,
        }
    }

    /// Muted foreground color applied to dimmed backdrop cells behind an open modal.
    pub const fn backdrop_dim_fg(self) -> Option<Color> {
        match self.effective_color() {
            ColorSupport::TrueColor => Some(Color::Rgb(86, 92, 104)),
            ColorSupport::Ansi256 => Some(Color::Indexed(240)),
            ColorSupport::Ansi16 => Some(Color::DarkGray),
            ColorSupport::None => None,
        }
    }

    /// Highlight style for active mouse-drag text selection inside the transcript.
    pub const fn selection(self) -> Style {
        match self.effective_color() {
            ColorSupport::TrueColor => {
                let bg = match self.preset {
                    ThemePreset::CapyWarm => Color::Rgb(108, 86, 38),
                    ThemePreset::Catppuccin => Color::Rgb(69, 71, 90),
                    ThemePreset::TokyoNight => Color::Rgb(51, 70, 124),
                    ThemePreset::CharmRose => Color::Rgb(104, 52, 92),
                    ThemePreset::Auto | ThemePreset::Mono => Color::Rgb(54, 84, 132),
                };
                Style::new().fg(Color::White).bg(bg)
            }
            ColorSupport::Ansi256 => Style::new().fg(Color::White).bg(Color::Indexed(24)),
            ColorSupport::Ansi16 => Style::new().fg(Color::White).bg(Color::Blue),
            ColorSupport::None => Style::new().add_modifier(Modifier::REVERSED),
        }
    }

    /// Subtle tinted background fill for Capy-web user bubbles (`TrueColor` / 256-color only).
    pub const fn user_bubble_bg(self) -> Option<Color> {
        match self.effective_color() {
            ColorSupport::TrueColor => Some(match self.preset {
                ThemePreset::CapyWarm => Color::Rgb(42, 39, 26),
                ThemePreset::Catppuccin => Color::Rgb(38, 38, 56),
                ThemePreset::TokyoNight => Color::Rgb(30, 38, 58),
                ThemePreset::CharmRose => Color::Rgb(48, 30, 48),
                ThemePreset::Auto | ThemePreset::Mono => Color::Rgb(34, 41, 56),
            }),
            ColorSupport::Ansi256 => Some(Color::Indexed(236)),
            ColorSupport::Ansi16 | ColorSupport::None => None,
        }
    }

    /// Rounded outline style for Capy-web user bubbles.
    pub const fn user_bubble_border(self) -> Style {
        match self.effective_color() {
            ColorSupport::TrueColor => Style::new().fg(match self.preset {
                ThemePreset::CapyWarm => Color::Rgb(170, 163, 68),
                ThemePreset::Catppuccin => Color::Rgb(122, 128, 176),
                ThemePreset::TokyoNight => Color::Rgb(78, 106, 164),
                ThemePreset::CharmRose => Color::Rgb(176, 94, 152),
                ThemePreset::Auto | ThemePreset::Mono => Color::Rgb(74, 96, 130),
            }),
            ColorSupport::Ansi256 => Style::new().fg(Color::Indexed(67)),
            ColorSupport::Ansi16 => Style::new().fg(match self.preset {
                ThemePreset::CapyWarm => Color::Yellow,
                ThemePreset::CharmRose => Color::Magenta,
                _ => Color::Cyan,
            }),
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
        match self.effective_color() {
            ColorSupport::TrueColor => Some(match self.preset {
                ThemePreset::CapyWarm => Color::Rgb(34, 32, 24),
                ThemePreset::Catppuccin => Color::Rgb(30, 30, 46),
                ThemePreset::TokyoNight => Color::Rgb(26, 30, 46),
                ThemePreset::CharmRose => Color::Rgb(36, 26, 38),
                ThemePreset::Auto | ThemePreset::Mono => Color::Rgb(28, 32, 40),
            }),
            ColorSupport::Ansi256 => Some(Color::Indexed(235)),
            ColorSupport::Ansi16 | ColorSupport::None => None,
        }
    }

    /// Border style for fenced code cards.
    pub const fn code_card_border(self) -> Style {
        match self.effective_color() {
            ColorSupport::TrueColor => Style::new().fg(match self.preset {
                ThemePreset::CapyWarm => Color::Rgb(118, 112, 58),
                ThemePreset::Catppuccin => Color::Rgb(88, 91, 112),
                ThemePreset::TokyoNight => Color::Rgb(66, 76, 108),
                ThemePreset::CharmRose => Color::Rgb(116, 76, 106),
                ThemePreset::Auto | ThemePreset::Mono => Color::Rgb(68, 76, 92),
            }),
            ColorSupport::Ansi256 => Style::new().fg(Color::Indexed(240)),
            ColorSupport::Ansi16 => Style::new().fg(Color::DarkGray),
            ColorSupport::None => Style::new().add_modifier(Modifier::DIM),
        }
    }

    /// Slightly lifted surface fill for the top header bar inside Capy-web code cards.
    pub const fn code_header_bg(self) -> Option<Color> {
        match self.effective_color() {
            ColorSupport::TrueColor => Some(match self.preset {
                ThemePreset::CapyWarm => Color::Rgb(42, 39, 29),
                ThemePreset::Catppuccin => Color::Rgb(36, 36, 54),
                ThemePreset::TokyoNight => Color::Rgb(32, 37, 56),
                ThemePreset::CharmRose => Color::Rgb(44, 32, 46),
                ThemePreset::Auto | ThemePreset::Mono => Color::Rgb(34, 39, 49),
            }),
            ColorSupport::Ansi256 => Some(Color::Indexed(236)),
            ColorSupport::Ansi16 | ColorSupport::None => None,
        }
    }

    /// Applies the code card header surface (when supported) onto `style`.
    pub const fn on_code_header_bg(self, style: Style) -> Style {
        match self.code_header_bg() {
            Some(bg) => style.bg(bg),
            None => style,
        }
    }

    /// Language badge style inside the two-zone code card header bar.
    pub const fn code_lang_badge(self) -> Style {
        let base = if self.has_color() {
            Style::new().fg(self.subtle()).add_modifier(Modifier::BOLD)
        } else {
            Style::new().add_modifier(Modifier::BOLD)
        };
        self.on_code_header_bg(base)
    }

    /// Quiet interactive `⧉ Copy` button style inside the code card header bar.
    pub const fn code_copy_button(self) -> Style {
        let base = if self.has_color() {
            Style::new().fg(self.subtle())
        } else {
            Style::new().add_modifier(Modifier::DIM)
        };
        self.on_code_header_bg(base)
    }

    /// Applies the code card background surface (when supported) onto a token style.
    pub const fn on_code_bg(self, style: Style) -> Style {
        match self.code_card_bg() {
            Some(bg) => style.bg(bg),
            None => style,
        }
    }

    /// Syntax highlighting color for keywords, shell commands, and Markdown headings (soft lavender).
    pub const fn syn_keyword(self) -> Style {
        let base = match self.effective_color() {
            ColorSupport::None => Style::new().add_modifier(Modifier::BOLD),
            ColorSupport::TrueColor => Style::new().fg(Color::Rgb(196, 154, 246)),
            ColorSupport::Ansi256 => Style::new().fg(Color::Indexed(183)),
            ColorSupport::Ansi16 => Style::new().fg(Color::Magenta),
        };
        self.on_code_bg(base)
    }

    /// Syntax highlighting color for types, `PascalCase` symbols, and Markdown inline code (cool mint).
    pub const fn syn_type(self) -> Style {
        let base = match self.effective_color() {
            ColorSupport::None => Style::new(),
            ColorSupport::TrueColor => Style::new().fg(Color::Rgb(118, 214, 198)),
            ColorSupport::Ansi256 => Style::new().fg(Color::Indexed(116)),
            ColorSupport::Ansi16 => Style::new().fg(Color::Cyan),
        };
        self.on_code_bg(base)
    }

    /// Syntax highlighting color for string literals and Markdown emphasis (warm peach/amber).
    pub const fn syn_string(self) -> Style {
        let base = match self.effective_color() {
            ColorSupport::None => Style::new(),
            ColorSupport::TrueColor => Style::new().fg(Color::Rgb(240, 188, 128)),
            ColorSupport::Ansi256 => Style::new().fg(Color::Indexed(216)),
            ColorSupport::Ansi16 => Style::new().fg(Color::Yellow),
        };
        self.on_code_bg(base)
    }

    /// Syntax highlighting color for comments and Markdown blockquotes (muted slate).
    pub const fn syn_comment(self) -> Style {
        let base = match self.effective_color() {
            ColorSupport::None => Style::new().add_modifier(Modifier::DIM),
            ColorSupport::TrueColor => Style::new()
                .fg(Color::Rgb(124, 134, 154))
                .add_modifier(Modifier::ITALIC),
            ColorSupport::Ansi256 => Style::new()
                .fg(Color::Indexed(244))
                .add_modifier(Modifier::ITALIC),
            ColorSupport::Ansi16 => Style::new().fg(Color::DarkGray),
        };
        self.on_code_bg(base)
    }

    /// Syntax highlighting color for numeric literals (warm coral/apricot).
    pub const fn syn_number(self) -> Style {
        let base = match self.effective_color() {
            ColorSupport::None => Style::new(),
            ColorSupport::TrueColor => Style::new().fg(Color::Rgb(236, 158, 126)),
            ColorSupport::Ansi256 => Style::new().fg(Color::Indexed(209)),
            ColorSupport::Ansi16 => Style::new().fg(Color::Yellow),
        };
        self.on_code_bg(base)
    }

    /// Syntax highlighting color for flags, macros, attributes, keys, and variables (cool mint/teal).
    pub const fn syn_macro(self) -> Style {
        let base = match self.effective_color() {
            ColorSupport::None => Style::new(),
            ColorSupport::TrueColor => Style::new().fg(Color::Rgb(108, 208, 194)),
            ColorSupport::Ansi256 => Style::new().fg(Color::Indexed(80)),
            ColorSupport::Ansi16 => Style::new().fg(Color::Cyan),
        };
        self.on_code_bg(base)
    }

    /// Syntax highlighting color for shell paths/arguments, identifiers, and Markdown links (soft blue).
    pub const fn syn_arg(self) -> Style {
        let base = match self.effective_color() {
            ColorSupport::None => Style::new(),
            ColorSupport::TrueColor => Style::new().fg(Color::Rgb(132, 186, 248)),
            ColorSupport::Ansi256 => Style::new().fg(Color::Indexed(111)),
            ColorSupport::Ansi16 => Style::new().fg(Color::Blue),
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
        let fg = match self.effective_color() {
            ColorSupport::None => return Style::new().add_modifier(Modifier::BOLD),
            ColorSupport::TrueColor => Color::Rgb(234, 179, 88),
            ColorSupport::Ansi256 => Color::Indexed(215),
            ColorSupport::Ansi16 => Color::Yellow,
        };
        Style::new().fg(fg)
    }

    /// Style for error / failed semantic emphasis.
    pub const fn error(self) -> Style {
        let fg = match self.effective_color() {
            ColorSupport::None => return Style::new().add_modifier(Modifier::BOLD),
            ColorSupport::TrueColor => Color::Rgb(232, 108, 108),
            ColorSupport::Ansi256 => Color::Indexed(203),
            ColorSupport::Ansi16 => Color::Red,
        };
        Style::new().fg(fg)
    }

    /// Style for done / confirmed semantic emphasis.
    pub const fn success(self) -> Style {
        let fg = match self.effective_color() {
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

    /// Deterministic harmonious pill style for a Project `[CODE]` badge in Overview.
    pub fn project_code_pill_style(self, code: &str) -> Style {
        const PALETTE: [(u8, u8, u8); 8] = [
            (170, 163, 68),  // warm olive
            (96, 165, 250),  // sky blue
            (90, 171, 107),  // sage green
            (174, 105, 177), // plum
            (217, 164, 65),  // amber
            (232, 126, 114), // coral
            (78, 192, 184),  // teal
            (152, 146, 234), // periwinkle
        ];
        if !self.has_color() {
            return Style::new().add_modifier(Modifier::BOLD);
        }
        let mut hash: u32 = 2_166_136_261;
        for b in code.trim().to_ascii_uppercase().bytes() {
            hash ^= u32::from(b);
            hash = hash.wrapping_mul(16_777_619);
        }
        let rgb = PALETTE[(hash as usize) % PALETTE.len()];
        Style::new()
            .fg(self.tint_color(rgb))
            .add_modifier(Modifier::BOLD)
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
        match self.theme.effective_color() {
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

/// Parses a CSS hex color string (`#RRGGBB`, `RRGGBB`, `#RGB`, or `RGB`) into `(r, g, b)`.
pub fn parse_hex_rgb(raw: &str) -> Option<(u8, u8, u8)> {
    let hex = raw.trim().strip_prefix('#').unwrap_or_else(|| raw.trim());
    match hex.len() {
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some((r, g, b))
        }
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()?;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()?;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()?;
            Some((r * 17, g * 17, b * 17))
        }
        _ => None,
    }
}

/// Extracts a valid `(r, g, b)` tint from a Captain's `avatar.background` hex string.
pub fn captain_avatar_rgb(avatar: Option<&CaptainAvatar>) -> Option<(u8, u8, u8)> {
    let bg = avatar?.background.as_deref()?;
    parse_hex_rgb(bg)
}

/// Renders a Captain's compact avatar badge (`☁️` for emoji, `[F]` monogram otherwise)
/// and its theme-aware style tinted by `avatar.background` (colorless in `Mono` / `--no-color`).
pub fn captain_avatar_badge(
    name: &str,
    avatar: Option<&CaptainAvatar>,
    theme: Theme,
) -> (String, Style) {
    let glyph = match avatar {
        Some(av) if av.kind == CaptainAvatarKind::Emoji => av
            .value
            .as_deref()
            .map(sanitize_single_line)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| monogram_badge(name)),
        _ => monogram_badge(name),
    };

    let style = if !theme.has_color() {
        Style::new().add_modifier(Modifier::BOLD)
    } else if let Some(rgb) = captain_avatar_rgb(avatar) {
        Style::new()
            .fg(theme.tint_color(rgb))
            .add_modifier(Modifier::BOLD)
    } else {
        theme.accent_style().add_modifier(Modifier::BOLD)
    };

    (glyph, style)
}

fn monogram_badge(name: &str) -> String {
    let initial = sanitize_single_line(name)
        .chars()
        .find(|c| c.is_ascii_alphanumeric() || c.is_alphanumeric())
        .map_or('•', |c| c.to_ascii_uppercase());
    format!("[{initial}]")
}

#[allow(clippy::cast_possible_truncation)]
const fn ensure_readable_rgb(rgb: (u8, u8, u8)) -> (u8, u8, u8) {
    let luma = ((rgb.0 as u16) * 54 + (rgb.1 as u16) * 183 + (rgb.2 as u16) * 19) / 256;
    if luma >= 64 {
        rgb
    } else {
        (
            rgb.0
                .saturating_add(((255 - rgb.0 as u16) * 38 / 100) as u8),
            rgb.1
                .saturating_add(((255 - rgb.1 as u16) * 38 / 100) as u8),
            rgb.2
                .saturating_add(((255 - rgb.2 as u16) * 38 / 100) as u8),
        )
    }
}

/// Nearest xterm-256 color index for an `(r, g, b)` triplet.
#[allow(clippy::cast_possible_truncation)]
pub const fn rgb_to_ansi256(r: u8, g: u8, b: u8) -> u8 {
    if r == g && g == b {
        if r < 8 {
            return 16;
        }
        if r > 248 {
            return 231;
        }
        return 232 + (((r as u16) - 8) * 24 / 247) as u8;
    }
    let ri = ((r as u16) * 5 / 255) as u8;
    let gi = ((g as u16) * 5 / 255) as u8;
    let bi = ((b as u16) * 5 / 255) as u8;
    16 + 36 * ri + 6 * gi + bi
}

const fn rgb_to_ansi16(r: u8, g: u8, b: u8) -> Color {
    let max_c = if r >= g && r >= b {
        r
    } else if g >= b {
        g
    } else {
        b
    };
    let min_c = if r <= g && r <= b {
        r
    } else if g <= b {
        g
    } else {
        b
    };
    if max_c.saturating_sub(min_c) < 28 {
        return if max_c >= 160 {
            Color::White
        } else if max_c >= 96 {
            Color::Gray
        } else {
            Color::DarkGray
        };
    }
    let hr = r >= 128;
    let hg = g >= 128;
    let hb = b >= 128;
    match (hr, hg, hb) {
        (true, false, false) => Color::Red,
        (false, true, false) => Color::Green,
        (true, true, false) => Color::Yellow,
        (false, false, true) => Color::Blue,
        (true, false, true) => Color::Magenta,
        (false, true, true) => Color::Cyan,
        (true, true, true) => Color::White,
        (false, false, false) => Color::DarkGray,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_parsing_and_captain_tinting_respect_mono_and_no_color() {
        assert_eq!(parse_hex_rgb("#AAA344"), Some((170, 163, 68)));
        assert_eq!(parse_hex_rgb("4471D0"), Some((68, 113, 208)));
        assert_eq!(parse_hex_rgb("#5AAB6B"), Some((90, 171, 107)));
        assert_eq!(parse_hex_rgb("#AE69B1"), Some((174, 105, 177)));
        assert_eq!(parse_hex_rgb("#f80"), Some((255, 136, 0)));
        assert_eq!(parse_hex_rgb("#badhex"), None);
        assert_eq!(parse_hex_rgb(""), None);

        let falcon_av = CaptainAvatar {
            kind: CaptainAvatarKind::Preset,
            value: Some("falcon".to_owned()),
            background: Some("#AAA344".to_owned()),
            image: None,
            library: None,
        };
        let kumo_av = CaptainAvatar {
            kind: CaptainAvatarKind::Emoji,
            value: Some("☁️".to_owned()),
            background: Some("#AE69B1".to_owned()),
            image: None,
            library: None,
        };

        let tc = Theme::with_preset(true, ColorSupport::TrueColor, ThemePreset::Auto);
        let (f_glyph, f_style) = captain_avatar_badge("Falcon", Some(&falcon_av), tc);
        assert_eq!(f_glyph, "[F]");
        assert_eq!(f_style.fg, Some(Color::Rgb(170, 163, 68)));

        let (k_glyph, k_style) = captain_avatar_badge("Kumo", Some(&kumo_av), tc);
        assert_eq!(k_glyph, "☁️");
        assert_eq!(k_style.fg, Some(Color::Rgb(174, 105, 177)));

        let tinted = tc.with_captain_tint(captain_avatar_rgb(Some(&falcon_av)));
        assert_eq!(tinted.effective_accent(), Color::Rgb(170, 163, 68));

        // Mono and --no-color stay completely colorless.
        let mono = Theme::with_preset(true, ColorSupport::TrueColor, ThemePreset::Mono)
            .with_captain_tint(Some((170, 163, 68)));
        assert!(!mono.has_color());
        assert_eq!(mono.accent(), Color::Reset);
        assert_eq!(mono.effective_accent(), Color::Reset);
        assert_eq!(mono.user_bubble_bg(), None);
        assert_eq!(mono.code_card_bg(), None);
        assert_eq!(
            captain_avatar_badge("Falcon", Some(&falcon_av), mono).1.fg,
            None
        );
        assert_eq!(mono.project_code_pill_style("REXC").fg, None);

        let no_color = Theme::with_preset(false, ColorSupport::TrueColor, ThemePreset::CapyWarm)
            .with_captain_tint(Some((170, 163, 68)));
        assert!(!no_color.has_color());
        assert_eq!(no_color.effective_accent(), Color::Reset);
        assert_eq!(
            captain_avatar_badge("Falcon", Some(&falcon_av), no_color)
                .1
                .fg,
            None
        );
    }

    #[test]
    fn theme_presets_have_distinct_accents_and_transparent_chrome() {
        let mut accents = Vec::new();
        for &preset in ThemePreset::ALL {
            let t = Theme::with_preset(true, ColorSupport::TrueColor, preset);
            assert_eq!(t.text().bg, None);
            assert_eq!(t.dim().bg, None);
            assert_eq!(t.dither_ink().bg, None);
            accents.push(t.accent());
        }
        // All 6 presets have distinct TrueColor accents.
        for i in 0..accents.len() {
            for j in (i + 1)..accents.len() {
                assert_ne!(accents[i], accents[j]);
            }
        }
    }
}
