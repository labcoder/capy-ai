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
    keyboard_enhanced: bool,
}

impl TerminalGuard {
    /// Enters raw mode and enables the requested terminal modes on `stdout`,
    /// installing a chain-preserving panic hook so a crash never wedges the
    /// user's terminal.
    ///
    /// Optional enhancements (Kitty keyboard flags, focus-change, bracketed paste)
    /// degrade gracefully when unsupported by legacy consoles (e.g. `conhost.exe`).
    pub fn enter(options: TerminalGuardOptions) -> Result<Self, TermError> {
        install_panic_hook();

        let mut ops = RealTerminalOps {
            stdout: io::stdout(),
        };
        let active = enter_with_ops(options, &mut ops)?;

        *ACTIVE_MODES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(active);
        Ok(Self {
            keyboard_enhanced: active.kitty_keyboard,
        })
    }

    /// Returns `true` when Kitty keyboard enhancement flags were successfully pushed.
    pub const fn keyboard_enhanced(&self) -> bool {
        self.keyboard_enhanced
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

/// Writes the exact ANSI terminal-mode teardown escape sequences for `options` to
/// `writer` (without toggling OS raw mode or calling `WinAPI` console handles),
/// enabling deterministic verification in tests across all platforms.
pub fn write_restore_sequences(
    writer: &mut impl Write,
    options: TerminalGuardOptions,
) -> io::Result<()> {
    write_ansi_disable_sequences(writer, ActiveModes::from_options(options))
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
    let seq_res = execute_disable_sequences(writer, modes);
    let raw_res = if modes.raw_mode {
        disable_raw_mode()
    } else {
        Ok(())
    };
    seq_res.and(raw_res)
}

fn execute_disable_sequences(writer: &mut impl Write, modes: ActiveModes) -> io::Result<()> {
    let mut first_err: Option<io::Error> = None;
    let mut record = |res: io::Result<()>| {
        if let Err(err) = res
            && first_err.is_none()
        {
            first_err = Some(err);
        }
    };

    if modes.kitty_keyboard {
        record(execute!(writer, PopKeyboardEnhancementFlags));
    }
    if modes.focus_change {
        record(execute!(writer, DisableFocusChange));
    }
    if modes.bracketed_paste {
        record(execute!(writer, DisableBracketedPaste));
    }
    if modes.mouse_capture {
        record(execute!(writer, DisableMouseCapture));
    }
    if modes.alternate_screen {
        record(execute!(writer, LeaveAlternateScreen));
    }
    record(writer.flush());

    match first_err {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

fn write_ansi_disable_sequences(writer: &mut impl Write, modes: ActiveModes) -> io::Result<()> {
    use crossterm::Command as _;

    let mut seq = String::new();
    if modes.kitty_keyboard {
        let _ = PopKeyboardEnhancementFlags.write_ansi(&mut seq);
    }
    if modes.focus_change {
        let _ = DisableFocusChange.write_ansi(&mut seq);
    }
    if modes.bracketed_paste {
        let _ = DisableBracketedPaste.write_ansi(&mut seq);
    }
    if modes.mouse_capture {
        let _ = DisableMouseCapture.write_ansi(&mut seq);
    }
    if modes.alternate_screen {
        let _ = LeaveAlternateScreen.write_ansi(&mut seq);
    }
    writer.write_all(seq.as_bytes())?;
    writer.flush()
}

trait TerminalBackendOps {
    fn enable_raw_mode(&mut self) -> io::Result<()>;
    fn enter_alternate_screen(&mut self) -> io::Result<()>;
    fn enable_mouse_capture(&mut self) -> io::Result<()>;
    fn enable_bracketed_paste(&mut self) -> io::Result<()>;
    fn enable_focus_change(&mut self) -> io::Result<()>;
    fn push_keyboard_enhancement(&mut self) -> io::Result<()>;
    fn flush(&mut self) -> io::Result<()>;
    fn restore(&mut self, modes: ActiveModes) -> io::Result<()>;
}

struct RealTerminalOps {
    stdout: io::Stdout,
}

impl TerminalBackendOps for RealTerminalOps {
    fn enable_raw_mode(&mut self) -> io::Result<()> {
        enable_raw_mode()
    }

    fn enter_alternate_screen(&mut self) -> io::Result<()> {
        execute!(self.stdout, EnterAlternateScreen)
    }

    fn enable_mouse_capture(&mut self) -> io::Result<()> {
        execute!(self.stdout, EnableMouseCapture)
    }

    fn enable_bracketed_paste(&mut self) -> io::Result<()> {
        execute!(self.stdout, EnableBracketedPaste)
    }

    fn enable_focus_change(&mut self) -> io::Result<()> {
        execute!(self.stdout, EnableFocusChange)
    }

    fn push_keyboard_enhancement(&mut self) -> io::Result<()> {
        if cfg!(windows) && !crossterm::terminal::supports_keyboard_enhancement().unwrap_or(false) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "keyboard enhancement not supported on this Windows console",
            ));
        }
        execute!(
            self.stdout,
            PushKeyboardEnhancementFlags(KITTY_KEYBOARD_FLAGS)
        )
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stdout.flush()
    }

    fn restore(&mut self, modes: ActiveModes) -> io::Result<()> {
        restore_modes(&mut self.stdout, modes)
    }
}

fn enter_with_ops(
    options: TerminalGuardOptions,
    ops: &mut impl TerminalBackendOps,
) -> io::Result<ActiveModes> {
    let mut active = ActiveModes {
        raw_mode: false,
        alternate_screen: false,
        mouse_capture: false,
        bracketed_paste: false,
        focus_change: false,
        kitty_keyboard: false,
    };

    let setup: io::Result<()> = (|| {
        ops.enable_raw_mode()?;
        active.raw_mode = true;

        if options.alternate_screen {
            ops.enter_alternate_screen()?;
            active.alternate_screen = true;
        }
        if options.mouse_capture {
            ops.enable_mouse_capture()?;
            active.mouse_capture = true;
        }
        if options.bracketed_paste && ops.enable_bracketed_paste().is_ok() {
            active.bracketed_paste = true;
        }
        if options.focus_change && ops.enable_focus_change().is_ok() {
            active.focus_change = true;
        }
        if options.kitty_keyboard && ops.push_keyboard_enhancement().is_ok() {
            active.kitty_keyboard = true;
        }
        ops.flush()?;
        Ok(())
    })();

    if let Err(err) = setup {
        let _ = ops.restore(active);
        return Err(err);
    }

    Ok(active)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockOps {
        fail_paste: bool,
        fail_focus: bool,
        fail_kitty: bool,
    }

    impl TerminalBackendOps for MockOps {
        fn enable_raw_mode(&mut self) -> io::Result<()> {
            Ok(())
        }
        fn enter_alternate_screen(&mut self) -> io::Result<()> {
            Ok(())
        }
        fn enable_mouse_capture(&mut self) -> io::Result<()> {
            Ok(())
        }
        fn enable_bracketed_paste(&mut self) -> io::Result<()> {
            if self.fail_paste {
                return Err(io::Error::new(io::ErrorKind::Unsupported, "no paste"));
            }
            Ok(())
        }
        fn enable_focus_change(&mut self) -> io::Result<()> {
            if self.fail_focus {
                return Err(io::Error::new(io::ErrorKind::Unsupported, "no focus"));
            }
            Ok(())
        }
        fn push_keyboard_enhancement(&mut self) -> io::Result<()> {
            if self.fail_kitty {
                return Err(io::Error::new(io::ErrorKind::Unsupported, "no kitty"));
            }
            Ok(())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
        fn restore(&mut self, _modes: ActiveModes) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn degrades_gracefully_when_keyboard_enhancement_or_optional_modes_are_unsupported() {
        let mut ops = MockOps {
            fail_paste: true,
            fail_focus: true,
            fail_kitty: true,
        };
        let active = enter_with_ops(TerminalGuardOptions::fullscreen(), &mut ops)
            .expect("unsupported optional modes must not fail guard entry");

        assert!(active.raw_mode);
        assert!(active.alternate_screen);
        assert!(active.mouse_capture);
        assert!(!active.bracketed_paste);
        assert!(!active.focus_change);
        assert!(!active.kitty_keyboard);

        let mut buf = Vec::new();
        write_ansi_disable_sequences(&mut buf, active).unwrap();
        let seq = String::from_utf8(buf).unwrap();

        assert!(!seq.contains("\x1b[<1u"));
        assert!(!seq.contains("\x1b[?1004l"));
        assert!(!seq.contains("\x1b[?2004l"));
        assert!(seq.contains("\x1b[?1006l"));
        assert!(seq.contains("\x1b[?1049l"));
    }
}
