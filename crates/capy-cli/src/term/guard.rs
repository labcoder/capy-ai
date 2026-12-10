//! Panic-safe terminal mode setup and teardown guard built on `crossterm`.

use std::io::{self, Write};
use std::sync::{Mutex, Once};

use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, EnableMouseCapture, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};

use super::TermError;

/// Kitty keyboard flags pushed when Kitty keyboard enhancement is enabled.
///
/// Explicitly excludes `REPORT_ALL_KEYS_AS_ESCAPE_CODES` (flag 8) so IME
/// composition and dead keys continue working normally.
pub const KITTY_KEYBOARD_FLAGS: KeyboardEnhancementFlags =
    KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
        .union(KeyboardEnhancementFlags::REPORT_EVENT_TYPES)
        .union(KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS);

static PANIC_HOOK_INIT: Once = Once::new();
static ACTIVE_MODES: Mutex<Option<ActiveModes>> = Mutex::new(None);

/// Configuration selecting which terminal modes [`TerminalGuard`] manages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct TerminalGuardOptions {
    pub alternate_screen: bool,
    pub mouse_capture: bool,
    pub bracketed_paste: bool,
    pub focus_change: bool,
    pub kitty_keyboard: bool,
}

impl TerminalGuardOptions {
    /// Fullscreen TUI configuration (alternate screen, SGR mouse, bracketed paste,
    /// focus-out reporting `CSI ?1004`, and safe Kitty keyboard flags).
    pub const fn fullscreen() -> Self {
        Self {
            alternate_screen: true,
            mouse_capture: true,
            bracketed_paste: true,
            focus_change: true,
            kitty_keyboard: true,
        }
    }

    /// Inline viewport configuration (no alternate screen, no mouse capture).
    pub const fn inline() -> Self {
        Self {
            alternate_screen: false,
            mouse_capture: false,
            bracketed_paste: true,
            focus_change: true,
            kitty_keyboard: false,
        }
    }
}

impl Default for TerminalGuardOptions {
    fn default() -> Self {
        Self::fullscreen()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
struct ActiveModes {
    raw_mode: bool,
    alternate_screen: bool,
    mouse_capture: bool,
    bracketed_paste: bool,
    focus_change: bool,
    kitty_keyboard: bool,
}

impl ActiveModes {
    const fn from_options(opts: TerminalGuardOptions) -> Self {
        Self {
            raw_mode: true,
            alternate_screen: opts.alternate_screen,
            mouse_capture: opts.mouse_capture,
            bracketed_paste: opts.bracketed_paste,
            focus_change: opts.focus_change,
            kitty_keyboard: opts.kitty_keyboard,
        }
    }
}

/// RAII guard that enables raw mode and terminal protocols on entry and restores
/// every enabled mode cleanly on [`Drop`] or process panic.
#[derive(Debug)]
pub struct TerminalGuard {
    _private: (),
}

impl TerminalGuard {
    /// Enters raw mode and enables the requested terminal modes on `stdout`,
    /// installing a chain-preserving panic hook so a crash never wedges the
    /// user's terminal.
    pub fn enter(options: TerminalGuardOptions) -> Result<Self, TermError> {
        install_panic_hook();

        let mut stdout = io::stdout();
        let mut active = ActiveModes {
            raw_mode: false,
            alternate_screen: false,
            mouse_capture: false,
            bracketed_paste: false,
            focus_change: false,
            kitty_keyboard: false,
        };

        let setup: io::Result<()> = (|| {
            enable_raw_mode()?;
            active.raw_mode = true;

            if options.alternate_screen {
                execute!(stdout, EnterAlternateScreen)?;
                active.alternate_screen = true;
            }
            if options.mouse_capture {
                execute!(stdout, EnableMouseCapture)?;
                active.mouse_capture = true;
            }
            if options.bracketed_paste {
                execute!(stdout, EnableBracketedPaste)?;
                active.bracketed_paste = true;
            }
            if options.focus_change {
                execute!(stdout, EnableFocusChange)?;
                active.focus_change = true;
            }
            if options.kitty_keyboard {
                execute!(stdout, PushKeyboardEnhancementFlags(KITTY_KEYBOARD_FLAGS))?;
                active.kitty_keyboard = true;
            }
            stdout.flush()?;
            Ok(())
        })();

        if let Err(err) = setup {
            let _ = restore_modes(&mut stdout, active);
            return Err(TermError::Io(err));
        }

        *ACTIVE_MODES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(active);
        Ok(Self { _private: () })
    }

    /// Toggles SGR mouse capture at runtime and updates teardown tracking so
    /// both normal exit and panic hooks restore the terminal cleanly.
    pub fn set_mouse_capture(&mut self, enabled: bool) -> Result<(), TermError> {
        let mut stdout = io::stdout();
        if enabled {
            execute!(stdout, EnableMouseCapture)?;
        } else {
            execute!(stdout, DisableMouseCapture)?;
        }
        stdout.flush()?;

        if let Some(modes) = ACTIVE_MODES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut()
        {
            modes.mouse_capture = enabled;
        }
        Ok(())
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        if let Some(modes) = ACTIVE_MODES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            let mut stdout = io::stdout();
            let _ = restore_modes(&mut stdout, modes);
        }
    }
}

/// Writes the exact terminal-mode teardown escape sequences for `options` to `writer`
/// (without toggling OS raw mode), enabling deterministic verification in tests.
pub fn write_restore_sequences(
    writer: &mut impl Write,
    options: TerminalGuardOptions,
) -> io::Result<()> {
    write_disable_sequences(writer, ActiveModes::from_options(options))
}

fn install_panic_hook() {
    PANIC_HOOK_INIT.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if let Some(modes) = ACTIVE_MODES
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()
            {
                let mut stdout = io::stdout();
                let _ = restore_modes(&mut stdout, modes);
            }
            previous(info);
        }));
    });
}

fn restore_modes(writer: &mut impl Write, modes: ActiveModes) -> io::Result<()> {
    let seq_res = write_disable_sequences(writer, modes);
    let raw_res = if modes.raw_mode {
        disable_raw_mode()
    } else {
        Ok(())
    };
    seq_res.and(raw_res)
}

fn write_disable_sequences(writer: &mut impl Write, modes: ActiveModes) -> io::Result<()> {
    if modes.kitty_keyboard {
        execute!(writer, PopKeyboardEnhancementFlags)?;
    }
    if modes.focus_change {
        execute!(writer, DisableFocusChange)?;
    }
    if modes.bracketed_paste {
        execute!(writer, DisableBracketedPaste)?;
    }
    if modes.mouse_capture {
        execute!(writer, DisableMouseCapture)?;
    }
    if modes.alternate_screen {
        execute!(writer, LeaveAlternateScreen)?;
    }
    writer.flush()
}
