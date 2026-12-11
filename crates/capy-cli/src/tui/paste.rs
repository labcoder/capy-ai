//! Safe bracketed-paste local file detection and explicit attach-chip lifecycle.

use std::path::PathBuf;

use capy_api::models::MessageFile;

use crate::term::sanitize::sanitize_single_line;
use crate::tui::keymap::Focus;
use crate::tui::modal::ModalKind;
use crate::tui::state::{AttachEffect, AttachState};

/// Lifecycle of a pasted local file attachment chip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttachChipStatus {
    /// Queued from bracketed paste; requires explicit `Enter` to upload or `Esc` to paste as text.
    Unconfirmed,
    /// User confirmed upload; `POST /files` + presigned `PUT` in flight.
    Uploading,
    /// Uploaded and ready to send with the next message.
    Uploaded(MessageFile),
    /// Upload failed with a sanitized error message.
    Failed(String),
}

/// One pending attachment chip surfaced above the composer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingAttachChip {
    pub id: u64,
    pub raw_paste: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub status: AttachChipStatus,
}

/// Handles a bracketed paste event without ever auto-uploading local file paths silently.
pub(crate) fn apply_paste(state: &mut AttachState, raw: String) {
    if raw.is_empty() {
        return;
    }

    match &mut state.modal {
        Some(
            ModalKind::CommandPalette { query, selected }
            | ModalKind::ModelPicker { query, selected },
        ) => {
            let clean = sanitize_single_line(&raw);
            if !clean.is_empty() {
                query.push_str(&clean);
                *selected = 0;
                state.dirty = true;
            }
            return;
        }
        Some(ModalKind::Help | ModalKind::ImageLightbox { .. }) => return,
        None => {}
    }

    state.focus = Focus::Composer;
    if let Some((path, size_bytes)) = detect_local_file_path(&raw) {
        let id = state.alloc_chip_id();
        state.pending_chips.push(PendingAttachChip {
            id,
            raw_paste: raw,
            path,
            size_bytes,
            status: AttachChipStatus::Unconfirmed,
        });
        state.status_toast = Some("Confirm attachment with Enter or Esc to paste text".to_owned());
    } else {
        state.composer.insert_str(&raw);
    }
    state.dirty = true;
}

/// Explicitly confirms the first unconfirmed attach chip and queues its upload effect.
pub(crate) fn confirm_next_chip(state: &mut AttachState, effects: &mut Vec<AttachEffect>) {
    if let Some(chip) = state
        .pending_chips
        .iter_mut()
        .find(|c| c.status == AttachChipStatus::Unconfirmed)
    {
        chip.status = AttachChipStatus::Uploading;
        effects.push(AttachEffect::UploadFile {
            chip_id: chip.id,
            path: chip.path.clone(),
        });
        state.status_toast = Some("Uploading attachment…".to_owned());
    }
}

/// Cancels the newest unconfirmed attach chip and inserts its raw pasted text into the composer.
///
/// Returns `true` if an unconfirmed chip was consumed.
pub(crate) fn cancel_unconfirmed_chip(state: &mut AttachState) -> bool {
    if let Some(pos) = state
        .pending_chips
        .iter()
        .rposition(|c| c.status == AttachChipStatus::Unconfirmed)
    {
        let chip = state.pending_chips.remove(pos);
        state.composer.insert_str(&chip.raw_paste);
        state.status_toast = Some("Pasted file path as plain text".to_owned());
        true
    } else {
        false
    }
}

/// Detects whether a single-line bracketed paste resolves to an existing local regular file.
pub fn detect_local_file_path(raw: &str) -> Option<(PathBuf, u64)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\n') || trimmed.contains('\r') {
        return None;
    }

    let unquoted = strip_matching_quotes(trimmed);
    if let Some(found) = check_regular_file(unquoted) {
        return Some(found);
    }

    if unquoted.contains('\\') {
        let unescaped = unescape_shell_path(unquoted);
        if let Some(found) = check_regular_file(&unescaped) {
            return Some(found);
        }
    }

    None
}

fn strip_matching_quotes(s: &str) -> &str {
    if s.len() >= 2
        && ((s.starts_with('\'') && s.ends_with('\'')) || (s.starts_with('"') && s.ends_with('"')))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

fn unescape_shell_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(next) = chars.next()
        {
            out.push(next);
            continue;
        }
        out.push(c);
    }
    out
}

fn check_regular_file(candidate: &str) -> Option<(PathBuf, u64)> {
    let path = PathBuf::from(candidate);
    let meta = std::fs::metadata(&path).ok()?;
    if meta.is_file() {
        Some((path, meta.len()))
    } else {
        None
    }
}
