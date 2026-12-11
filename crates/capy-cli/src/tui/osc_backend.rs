//! Post-render OSC 8 hyperlink wrapper around any Ratatui `Backend`.
//!
//! Keeps Ratatui `Buffer` cells pure printable text so cell widths, wrapping,
//! and diffing stay exact, then stamps validated OSC 8 hyperlinks over the
//! registered `LinkSpan` cell ranges after each frame draw.

use std::io::{self, Write};

use crossterm::cursor::{MoveTo, RestorePosition, SavePosition};
use crossterm::queue;
use crossterm::style::{
    Attribute, Color as CtColor, Print, ResetColor, SetAttribute, SetBackgroundColor,
    SetForegroundColor,
};
use ratatui::backend::{Backend, ClearType, WindowSize};
use ratatui::buffer::{Buffer, Cell, CellDiffOption};
use ratatui::layout::{Position, Rect, Size};
use ratatui::style::{Color, Modifier};

use crate::term::OscPolicy;
use crate::term::osc8::{self, LinkSpan};

/// DEC Mode 2026 synchronized output open sequence.
pub const SYNC_UPDATE_BEGIN: &[u8] = b"[?2026h";
/// DEC Mode 2026 synchronized output close sequence.
pub const SYNC_UPDATE_END: &[u8] = b"[?2026l";

/// Thin Ratatui `Backend` wrapper that records validated `LinkSpan`s and emits
/// OSC 8 hyperlink sequences post-render without mutating `Buffer` cells.
#[derive(Debug)]
pub struct Osc8Backend<B: Backend> {
    inner: B,
    policy: OscPolicy,
    links: Vec<LinkSpan>,
}

impl<B: Backend> Osc8Backend<B> {
    /// Wraps `inner` with the given `OscPolicy`.
    pub const fn new(inner: B, policy: OscPolicy) -> Self {
        Self {
            inner,
            policy,
            links: Vec::new(),
        }
    }

    /// Replaces the link spans scheduled for post-render OSC 8 emission.
    pub fn set_links(&mut self, links: Vec<LinkSpan>) {
        self.links = links;
    }

    /// Returns the currently registered post-render link spans.
    pub fn links(&self) -> &[LinkSpan] {
        &self.links
    }

    /// Returns the OSC policy configured on this backend.
    pub const fn policy(&self) -> OscPolicy {
        self.policy
    }

    /// Returns a reference to the inner Ratatui backend.
    pub const fn inner(&self) -> &B {
        &self.inner
    }

    /// Returns a mutable reference to the inner Ratatui backend.
    pub const fn inner_mut(&mut self) -> &mut B {
        &mut self.inner
    }

    /// Emits validated OSC 8 sequences for every registered `LinkSpan` by
    /// re-printing each span's pure-text cells from `buffer` wrapped in
    /// `ESC ] 8 ; ... ; <url> ST ... ESC ] 8 ; ; ST`.
    ///
    /// No-op when `OscPolicy` is disabled or no links are registered.
    pub fn flush_links_to<W: Write>(&self, buffer: &Buffer, writer: &mut W) -> io::Result<()> {
        flush_links(self.policy, &self.links, buffer, writer)
    }
}

impl<B: Backend> Backend for Osc8Backend<B> {
    type Error = B::Error;

    fn draw<'a, I>(&mut self, content: I) -> Result<(), Self::Error>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        self.inner.draw(content)
    }

    fn append_lines(&mut self, n: u16) -> Result<(), Self::Error> {
        self.inner.append_lines(n)
    }

    fn hide_cursor(&mut self) -> Result<(), Self::Error> {
        self.inner.hide_cursor()
    }

    fn show_cursor(&mut self) -> Result<(), Self::Error> {
        self.inner.show_cursor()
    }

    fn get_cursor_position(&mut self) -> Result<Position, Self::Error> {
        self.inner.get_cursor_position()
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> Result<(), Self::Error> {
        self.inner.set_cursor_position(position)
    }

    fn clear(&mut self) -> Result<(), Self::Error> {
        self.inner.clear()
    }

    fn clear_region(&mut self, clear_type: ClearType) -> Result<(), Self::Error> {
        self.inner.clear_region(clear_type)
    }

    fn size(&self) -> Result<Size, Self::Error> {
        self.inner.size()
    }

    fn window_size(&mut self) -> Result<WindowSize, Self::Error> {
        self.inner.window_size()
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        self.inner.flush()
    }
}

/// Drops any `LinkSpan` whose screen cells intersect an occluding overlay
/// (such as an open modal or floating `/` slash popup) so post-render OSC 8
/// stamping never overwrites overlay rows.
pub fn filter_occluded_links(links: &mut Vec<LinkSpan>, occluding_rects: &[Rect]) {
    if occluding_rects.is_empty() || links.is_empty() {
        return;
    }
    links.retain(|span| {
        if span.width == 0 {
            return false;
        }
        let span_rect = Rect::new(span.x, span.y, span.width, 1);
        !occluding_rects
            .iter()
            .any(|occ| occ.width > 0 && occ.height > 0 && occ.intersects(span_rect))
    });
}

/// Emits validated OSC 8 sequences for `links` by re-printing pure-text cells
/// from `buffer` wrapped in OSC 8 open/close sequences.
///
/// Callers must pass the just-rendered frame buffer (`CompletedFrame::buffer`),
/// never Ratatui's post-swap `current_buffer_mut()`, so link cells retain their
/// exact characters and styling.
pub fn flush_links<W: Write>(
    policy: OscPolicy,
    links: &[LinkSpan],
    buffer: &Buffer,
    writer: &mut W,
) -> io::Result<()> {
    if !policy.is_enabled() || links.is_empty() {
        return Ok(());
    }

    let area = buffer.area;
    let Some(close_seq) = osc8::close(policy) else {
        return Ok(());
    };

    queue!(writer, SavePosition)?;
    for span in links {
        if span.width == 0
            || span.y < area.y
            || span.y >= area.bottom()
            || span.x < area.x
            || span.x >= area.right()
        {
            continue;
        }
        let Ok(Some(open_seq)) = osc8::open(&span.url, span.id.as_deref(), policy) else {
            continue;
        };

        let end_x = span.x.saturating_add(span.width).min(area.right());
        queue!(writer, MoveTo(span.x, span.y), Print(&open_seq))?;
        for x in span.x..end_x {
            if let Some(cell) = buffer.cell((x, span.y))
                && cell.diff_option != CellDiffOption::Skip
            {
                write_styled_cell(writer, cell)?;
            }
        }
        queue!(
            writer,
            Print(&close_seq),
            SetAttribute(Attribute::Reset),
            ResetColor
        )?;
    }
    queue!(writer, RestorePosition)?;
    writer.flush()
}

fn write_styled_cell<W: Write>(writer: &mut W, cell: &Cell) -> io::Result<()> {
    queue!(
        writer,
        SetAttribute(Attribute::Reset),
        SetForegroundColor(to_crossterm_color(cell.fg)),
        SetBackgroundColor(to_crossterm_color(cell.bg))
    )?;
    if cell.modifier.contains(Modifier::BOLD) {
        queue!(writer, SetAttribute(Attribute::Bold))?;
    }
    if cell.modifier.contains(Modifier::DIM) {
        queue!(writer, SetAttribute(Attribute::Dim))?;
    }
    if cell.modifier.contains(Modifier::ITALIC) {
        queue!(writer, SetAttribute(Attribute::Italic))?;
    }
    if cell.modifier.contains(Modifier::UNDERLINED) {
        queue!(writer, SetAttribute(Attribute::Underlined))?;
    }
    if cell.modifier.contains(Modifier::REVERSED) {
        queue!(writer, SetAttribute(Attribute::Reverse))?;
    }
    queue!(writer, Print(cell.symbol()))
}

const fn to_crossterm_color(color: Color) -> CtColor {
    match color {
        Color::Reset => CtColor::Reset,
        Color::Black => CtColor::Black,
        Color::Red => CtColor::DarkRed,
        Color::Green => CtColor::DarkGreen,
        Color::Yellow => CtColor::DarkYellow,
        Color::Blue => CtColor::DarkBlue,
        Color::Magenta => CtColor::DarkMagenta,
        Color::Cyan => CtColor::DarkCyan,
        Color::Gray => CtColor::Grey,
        Color::DarkGray => CtColor::DarkGrey,
        Color::LightRed => CtColor::Red,
        Color::LightGreen => CtColor::Green,
        Color::LightYellow => CtColor::Yellow,
        Color::LightBlue => CtColor::Blue,
        Color::LightMagenta => CtColor::Magenta,
        Color::LightCyan => CtColor::Cyan,
        Color::White => CtColor::White,
        Color::Rgb(r, g, b) => CtColor::Rgb { r, g, b },
        Color::Indexed(i) => CtColor::AnsiValue(i),
    }
}
