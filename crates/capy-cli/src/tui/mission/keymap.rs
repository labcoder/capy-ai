//! Strict focus-modal key router for `capy tui` Mission Control.
//!
//! Printable keys (`1`, `2`, `d`, `s`, `r`, `j`, `k`, `q`, `b`, `o`, `Tab`)
//! never trigger navigation while `MissionFocus::Composer` is active.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::tui::mission::MissionView;

/// Active focus pane in `capy tui`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissionFocus {
    /// Left rail (Captains & Crew tree) in View 1, or Needs-You list in View 2.
    Sidebar,
    /// Right-pane live chat transcript.
    Transcript,
    /// Multiline chat composer (View 1) or inline Inbox reply box (View 2).
    Composer,
    /// Subagents drawer inside the active chat pane.
    Subagents,
    /// Captain Digest (`NOTES.md` / `DIGEST.md`) inspector drawer.
    Digest,
    /// Centered modal overlay (Command Palette, Model Picker, Help).
    Modal,
}

/// Semantic UI action produced from `(MissionFocus, MissionView, KeyEvent)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissionKeyAction {
    Quit,
    ToggleMouseCapture,
    CycleDelivery,
    OpenModelPicker,
    OpenCommandPalette,
    ToggleHelp,
    Refresh,
    SwitchView(MissionView),
    ToggleDigest,
    ToggleSubagents,
    ToggleToolCalls,
    CopySelection,
    CycleImageMode,
    OpenExternalUrl,
    FocusComposer,
    FocusSidebar,
    FocusChat,
    MoveUp,
    MoveDown,
    MoveLeft,
    MoveRight,
    PageUp,
    PageDown,
    ScrollTop,
    ScrollBottom,
    Select,
    ToggleExpand,
    Expand,
    Collapse,
    ConfirmAttachChip,
    ComposerNewline,
    ComposerSubmit,
    ComposerInput(KeyEvent),
    CancelOrEscape,
    ModalUp,
    ModalDown,
    ModalConfirm,
    ModalInput(KeyEvent),
    Noop,
}

/// Pure focus-modal key router for Mission Control.
///
/// Ignores `KeyEventKind::Release` so Kitty `REPORT_EVENT_TYPES` never double-fires.
pub fn map_mission_key(
    focus: MissionFocus,
    view: MissionView,
    key: KeyEvent,
    has_unconfirmed_chip: bool,
) -> MissionKeyAction {
    if key.kind == KeyEventKind::Release {
        return MissionKeyAction::Noop;
    }

    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);

    // Universal safe chords that never collide with Emacs composer editing.
    if ctrl && !alt && matches!(key.code, KeyCode::Char('c' | 'C')) {
        return MissionKeyAction::Quit;
    }
    if alt && !ctrl && matches!(key.code, KeyCode::Char('x' | 'X')) {
        return MissionKeyAction::ToggleMouseCapture;
    }

    if focus != MissionFocus::Modal {
        if (alt && !ctrl && matches!(key.code, KeyCode::Char('d' | 'D')))
            || key.code == KeyCode::F(2)
        {
            return MissionKeyAction::CycleDelivery;
        }
        if (alt && !ctrl && matches!(key.code, KeyCode::Char('m' | 'M')))
            || key.code == KeyCode::F(3)
        {
            return MissionKeyAction::OpenModelPicker;
        }
    }

    match focus {
        MissionFocus::Composer => map_composer_key(key, has_unconfirmed_chip),
        MissionFocus::Modal => map_modal_key(key, ctrl),
        MissionFocus::Sidebar => map_sidebar_key(view, key, ctrl, alt),
        MissionFocus::Transcript => map_transcript_key(key, ctrl, alt),
        MissionFocus::Subagents => map_subagents_key(key, ctrl, alt),
        MissionFocus::Digest => map_digest_key(key, ctrl, alt),
    }
}

fn map_composer_key(key: KeyEvent, has_unconfirmed_chip: bool) -> MissionKeyAction {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    match key.code {
        KeyCode::Esc => MissionKeyAction::CancelOrEscape,
        KeyCode::Enter if shift || alt => MissionKeyAction::ComposerNewline,
        KeyCode::Char('j' | 'J') if ctrl && !alt => MissionKeyAction::ComposerNewline,
        KeyCode::Enter => {
            if has_unconfirmed_chip {
                MissionKeyAction::ConfirmAttachChip
            } else {
                MissionKeyAction::ComposerSubmit
            }
        }
        // Printable keys (1, 2, 3, d, s, r, j, k, q, b, Tab) stay literal inside the editor.
        _ => MissionKeyAction::ComposerInput(key),
    }
}

fn map_common_nav(key: KeyEvent, ctrl: bool, alt: bool) -> Option<MissionKeyAction> {
    if ctrl && !alt {
        return match key.code {
            KeyCode::Char('p' | 'P') => Some(MissionKeyAction::OpenCommandPalette),
            KeyCode::Char('u' | 'U') => Some(MissionKeyAction::PageUp),
            KeyCode::Char('d' | 'D') => Some(MissionKeyAction::PageDown),
            _ => None,
        };
    }
    if alt {
        return None;
    }
    match key.code {
        KeyCode::Char('q') => Some(MissionKeyAction::Quit),
        KeyCode::Char('1') => Some(MissionKeyAction::SwitchView(MissionView::Captains)),
        KeyCode::Char('2') => Some(MissionKeyAction::SwitchView(MissionView::Inbox)),
        KeyCode::Char('3') => Some(MissionKeyAction::SwitchView(MissionView::Overview)),
        KeyCode::Char('4') => Some(MissionKeyAction::SwitchView(MissionView::Map)),
        KeyCode::Char('g') => Some(MissionKeyAction::CycleImageMode),
        KeyCode::Char('r') => Some(MissionKeyAction::Refresh),
        KeyCode::Char(':') => Some(MissionKeyAction::OpenCommandPalette),
        KeyCode::Char('?') => Some(MissionKeyAction::ToggleHelp),
        _ => None,
    }
}

fn map_sidebar_key(view: MissionView, key: KeyEvent, ctrl: bool, alt: bool) -> MissionKeyAction {
    if let Some(common) = map_common_nav(key, ctrl, alt) {
        return common;
    }
    if ctrl || alt {
        return MissionKeyAction::Noop;
    }

    match key.code {
        KeyCode::Char('j') | KeyCode::Down => MissionKeyAction::MoveDown,
        KeyCode::Char('k') | KeyCode::Up => MissionKeyAction::MoveUp,
        KeyCode::PageUp => MissionKeyAction::PageUp,
        KeyCode::PageDown => MissionKeyAction::PageDown,
        KeyCode::Home => MissionKeyAction::ScrollTop,
        KeyCode::Char('G') | KeyCode::End => MissionKeyAction::ScrollBottom,
        KeyCode::Enter if view != MissionView::Overview => MissionKeyAction::Select,
        KeyCode::Char('i') if matches!(view, MissionView::Captains | MissionView::Inbox) => {
            MissionKeyAction::FocusComposer
        }
        KeyCode::Tab => match view {
            MissionView::Captains => MissionKeyAction::FocusChat,
            MissionView::Inbox => MissionKeyAction::FocusComposer,
            MissionView::Overview => MissionKeyAction::Noop,
            MissionView::Map => MissionKeyAction::MoveRight,
        },
        KeyCode::Char(' ') if view == MissionView::Captains => MissionKeyAction::ToggleExpand,
        KeyCode::Right if view == MissionView::Captains => MissionKeyAction::Expand,
        KeyCode::Right | KeyCode::Char('l') if view == MissionView::Map => {
            MissionKeyAction::MoveRight
        }
        KeyCode::Left | KeyCode::Char('h') if view == MissionView::Captains => {
            MissionKeyAction::Collapse
        }
        KeyCode::Left | KeyCode::Char('h') if view == MissionView::Map => {
            MissionKeyAction::MoveLeft
        }
        KeyCode::Char('l') if view == MissionView::Captains => MissionKeyAction::FocusChat,
        KeyCode::Char('d') if matches!(view, MissionView::Captains | MissionView::Map) => {
            MissionKeyAction::ToggleDigest
        }
        KeyCode::Char('s') if view == MissionView::Captains => MissionKeyAction::ToggleSubagents,
        KeyCode::Char('o') if view != MissionView::Overview => MissionKeyAction::OpenExternalUrl,
        KeyCode::Esc => MissionKeyAction::CancelOrEscape,
        _ => MissionKeyAction::Noop,
    }
}

fn map_transcript_key(key: KeyEvent, ctrl: bool, alt: bool) -> MissionKeyAction {
    if let Some(common) = map_common_nav(key, ctrl, alt) {
        return common;
    }
    if ctrl || alt {
        return MissionKeyAction::Noop;
    }

    match key.code {
        KeyCode::Char('i') | KeyCode::Tab => MissionKeyAction::FocusComposer,
        KeyCode::Char('j') | KeyCode::Down => MissionKeyAction::MoveDown,
        KeyCode::Char('k') | KeyCode::Up => MissionKeyAction::MoveUp,
        KeyCode::PageUp => MissionKeyAction::PageUp,
        KeyCode::PageDown | KeyCode::Char(' ') => MissionKeyAction::PageDown,
        KeyCode::Home => MissionKeyAction::ScrollTop,
        KeyCode::Char('G') | KeyCode::End => MissionKeyAction::ScrollBottom,
        KeyCode::Char('d') => MissionKeyAction::ToggleDigest,
        KeyCode::Char('s') => MissionKeyAction::ToggleSubagents,
        KeyCode::Char('t') => MissionKeyAction::ToggleToolCalls,
        KeyCode::Char('y') => MissionKeyAction::CopySelection,
        KeyCode::Char('o') => MissionKeyAction::OpenExternalUrl,
        KeyCode::Char('b' | 'h') | KeyCode::Left => MissionKeyAction::FocusSidebar,
        KeyCode::Esc => MissionKeyAction::CancelOrEscape,
        _ => MissionKeyAction::Noop,
    }
}

fn map_subagents_key(key: KeyEvent, ctrl: bool, alt: bool) -> MissionKeyAction {
    if let Some(common) = map_common_nav(key, ctrl, alt) {
        return common;
    }
    if ctrl || alt {
        return MissionKeyAction::Noop;
    }

    match key.code {
        KeyCode::Char('i') | KeyCode::Tab => MissionKeyAction::FocusComposer,
        KeyCode::Char('s') => MissionKeyAction::ToggleSubagents,
        KeyCode::Char('d') => MissionKeyAction::ToggleDigest,
        KeyCode::Char('j') | KeyCode::Down => MissionKeyAction::MoveDown,
        KeyCode::Char('k') | KeyCode::Up => MissionKeyAction::MoveUp,
        KeyCode::Enter => MissionKeyAction::Select,
        KeyCode::Char('o') => MissionKeyAction::OpenExternalUrl,
        KeyCode::Char('b') => MissionKeyAction::FocusSidebar,
        KeyCode::Esc => MissionKeyAction::CancelOrEscape,
        _ => MissionKeyAction::Noop,
    }
}

fn map_digest_key(key: KeyEvent, ctrl: bool, alt: bool) -> MissionKeyAction {
    if let Some(common) = map_common_nav(key, ctrl, alt) {
        return common;
    }
    if ctrl || alt {
        return MissionKeyAction::Noop;
    }

    match key.code {
        KeyCode::Char('d') | KeyCode::Esc => MissionKeyAction::ToggleDigest,
        KeyCode::Char('j') | KeyCode::Down => MissionKeyAction::MoveDown,
        KeyCode::Char('k') | KeyCode::Up => MissionKeyAction::MoveUp,
        KeyCode::PageUp => MissionKeyAction::PageUp,
        KeyCode::PageDown | KeyCode::Char(' ') => MissionKeyAction::PageDown,
        KeyCode::Home => MissionKeyAction::ScrollTop,
        KeyCode::Char('G') | KeyCode::End => MissionKeyAction::ScrollBottom,
        KeyCode::Char('b') => MissionKeyAction::FocusSidebar,
        KeyCode::Char('i') => MissionKeyAction::FocusComposer,
        _ => MissionKeyAction::Noop,
    }
}

fn map_modal_key(key: KeyEvent, ctrl: bool) -> MissionKeyAction {
    match key.code {
        KeyCode::Esc => MissionKeyAction::CancelOrEscape,
        KeyCode::Enter => MissionKeyAction::ModalConfirm,
        KeyCode::Up => MissionKeyAction::ModalUp,
        KeyCode::Down => MissionKeyAction::ModalDown,
        KeyCode::Char('p' | 'P' | 'k' | 'K') if ctrl => MissionKeyAction::ModalUp,
        KeyCode::Char('n' | 'N' | 'j' | 'J') if ctrl => MissionKeyAction::ModalDown,
        _ => MissionKeyAction::ModalInput(key),
    }
}
