//! Strict focus-modal keymap with zero terminal or Emacs composer collisions.
//!
//! Avoids `Ctrl+M` (legacy Enter `0x0D`), `Ctrl+D` (Emacs delete-char), and
//! `Ctrl+K` (Emacs kill-line) while the composer is focused.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

/// Active input focus pane in `capy attach`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Transcript,
    Composer,
    Subagents,
    Modal,
}

/// Semantic UI action mapped from a terminal `KeyEvent` under the current `Focus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    Quit,
    FocusComposer,
    FocusTranscript,
    ToggleSubagents,
    ScrollUp(u16),
    ScrollDown(u16),
    PageUp,
    PageDown,
    ScrollTop,
    ScrollBottom,
    SubagentUp,
    SubagentDown,
    SubagentSelect,
    ToggleToolCalls,
    CopySelection,
    CycleImageMode,
    OpenExternalUrl,
    ToggleMouseCapture,
    OpenCommandPalette,
    OpenModelPicker,
    ToggleHelp,
    Refresh,
    CycleDelivery,
    ConfirmAttachChip,
    CancelOrEscape,
    ComposerNewline,
    ComposerSubmit,
    ComposerInput(KeyEvent),
    ModalUp,
    ModalDown,
    ModalConfirm,
    ModalInput(KeyEvent),
    Noop,
}

/// Pure focus-modal key router.
///
/// Key release events (emitted under Kitty keyboard `REPORT_EVENT_TYPES`) are
/// ignored so every physical keystroke triggers at most once.
pub fn map_key(focus: Focus, key: KeyEvent, has_unconfirmed_chip: bool) -> KeyAction {
    if key.kind == KeyEventKind::Release {
        return KeyAction::Noop;
    }

    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);

    // Universal safe chords that never collide with ratatui-textarea Emacs bindings.
    if ctrl && !alt && matches!(key.code, KeyCode::Char('c' | 'C')) {
        return KeyAction::Quit;
    }
    if alt && !ctrl && matches!(key.code, KeyCode::Char('x' | 'X')) {
        return KeyAction::ToggleMouseCapture;
    }

    if focus != Focus::Modal {
        if (alt && !ctrl && matches!(key.code, KeyCode::Char('d' | 'D')))
            || key.code == KeyCode::F(2)
        {
            return KeyAction::CycleDelivery;
        }
        if (alt && !ctrl && matches!(key.code, KeyCode::Char('m' | 'M')))
            || key.code == KeyCode::F(3)
        {
            return KeyAction::OpenModelPicker;
        }
    }

    match focus {
        Focus::Composer => map_composer_key(key, has_unconfirmed_chip),
        Focus::Transcript => map_transcript_key(key, ctrl, alt),
        Focus::Subagents => map_subagents_key(key, ctrl, alt),
        Focus::Modal => map_modal_key(key, ctrl),
    }
}

fn map_composer_key(key: KeyEvent, has_unconfirmed_chip: bool) -> KeyAction {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    match key.code {
        KeyCode::Esc => KeyAction::CancelOrEscape,
        KeyCode::Enter if shift || alt => KeyAction::ComposerNewline,
        KeyCode::Char('j' | 'J') if ctrl && !alt => KeyAction::ComposerNewline,
        KeyCode::Enter => {
            if has_unconfirmed_chip {
                KeyAction::ConfirmAttachChip
            } else {
                KeyAction::ComposerSubmit
            }
        }
        // Explicitly never bind Ctrl+M (Enter 0x0D), Ctrl+D, Ctrl+K, 1-5, q, j/k, or Tab here.
        _ => KeyAction::ComposerInput(key),
    }
}

fn map_transcript_key(key: KeyEvent, ctrl: bool, alt: bool) -> KeyAction {
    if ctrl && !alt {
        return match key.code {
            KeyCode::Char('p' | 'P') => KeyAction::OpenCommandPalette,
            KeyCode::Char('u' | 'U') => KeyAction::PageUp,
            KeyCode::Char('d' | 'D') => KeyAction::PageDown,
            _ => KeyAction::Noop,
        };
    }
    if alt {
        return KeyAction::Noop;
    }

    match key.code {
        KeyCode::Char('q') => KeyAction::Quit,
        KeyCode::Char('i') | KeyCode::Tab => KeyAction::FocusComposer,
        KeyCode::Char('j') | KeyCode::Down => KeyAction::ScrollDown(1),
        KeyCode::Char('k') | KeyCode::Up => KeyAction::ScrollUp(1),
        KeyCode::PageUp => KeyAction::PageUp,
        KeyCode::PageDown | KeyCode::Char(' ') => KeyAction::PageDown,
        KeyCode::Home => KeyAction::ScrollTop,
        KeyCode::Char('G') | KeyCode::End => KeyAction::ScrollBottom,
        KeyCode::Char('g') => KeyAction::CycleImageMode,
        KeyCode::Char('s') => KeyAction::ToggleSubagents,
        KeyCode::Char('t') => KeyAction::ToggleToolCalls,
        KeyCode::Char('y') => KeyAction::CopySelection,
        KeyCode::Char('o') => KeyAction::OpenExternalUrl,
        KeyCode::Char('r') => KeyAction::Refresh,
        KeyCode::Char(':') => KeyAction::OpenCommandPalette,
        KeyCode::Char('?') => KeyAction::ToggleHelp,
        KeyCode::Esc => KeyAction::CancelOrEscape,
        _ => KeyAction::Noop,
    }
}

fn map_subagents_key(key: KeyEvent, ctrl: bool, alt: bool) -> KeyAction {
    if ctrl && !alt {
        return match key.code {
            KeyCode::Char('p' | 'P') => KeyAction::OpenCommandPalette,
            _ => KeyAction::Noop,
        };
    }
    if alt {
        return KeyAction::Noop;
    }

    match key.code {
        KeyCode::Char('q') => KeyAction::Quit,
        KeyCode::Char('i') | KeyCode::Tab => KeyAction::FocusComposer,
        KeyCode::Char('s') => KeyAction::ToggleSubagents,
        KeyCode::Char('g') => KeyAction::CycleImageMode,
        KeyCode::Esc => KeyAction::FocusTranscript,
        KeyCode::Char('j') | KeyCode::Down => KeyAction::SubagentDown,
        KeyCode::Char('k') | KeyCode::Up => KeyAction::SubagentUp,
        KeyCode::Enter => KeyAction::SubagentSelect,
        KeyCode::Char('o') => KeyAction::OpenExternalUrl,
        KeyCode::Char('r') => KeyAction::Refresh,
        KeyCode::Char(':') => KeyAction::OpenCommandPalette,
        KeyCode::Char('?') => KeyAction::ToggleHelp,
        _ => KeyAction::Noop,
    }
}

fn map_modal_key(key: KeyEvent, ctrl: bool) -> KeyAction {
    match key.code {
        KeyCode::Esc => KeyAction::CancelOrEscape,
        KeyCode::Enter => KeyAction::ModalConfirm,
        KeyCode::Up => KeyAction::ModalUp,
        KeyCode::Down => KeyAction::ModalDown,
        KeyCode::Char('p' | 'P' | 'k' | 'K') if ctrl => KeyAction::ModalUp,
        KeyCode::Char('n' | 'N' | 'j' | 'J') if ctrl => KeyAction::ModalDown,
        _ => KeyAction::ModalInput(key),
    }
}
