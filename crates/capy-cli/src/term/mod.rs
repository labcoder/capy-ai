//! Terminal protocols, capability detection, and panic-safe terminal mode guards.

pub mod caps;
pub mod guard;
pub mod osc52;
pub mod osc7501;
pub mod osc7577;
pub mod osc8;
pub mod sanitize;

use thiserror::Error;

pub use caps::{ColorSupport, TerminalCaps};
pub use guard::{KITTY_KEYBOARD_FLAGS, TerminalGuard, TerminalGuardOptions};
pub use osc8::LinkSpan;
pub use osc7501::{BlockedKind, OwnershipMode, StatusId, StatusRecord, StatusState, StatusTracker};
pub use osc7577::ResumeCommand;

/// Controls whether OSC escape sequences (7501, 7577, 8, 52) may be emitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OscPolicy {
    pub enabled: bool,
}

impl OscPolicy {
    /// Policy allowing OSC sequences to be emitted.
    pub const fn enabled() -> Self {
        Self { enabled: true }
    }

    /// Policy suppressing all OSC sequences (e.g. `--no-osc` or piped output).
    pub const fn disabled() -> Self {
        Self { enabled: false }
    }

    /// Builds a policy from the `--no-osc` CLI flag.
    pub const fn from_no_osc(no_osc: bool) -> Self {
        Self { enabled: !no_osc }
    }

    /// Returns `true` when OSC output is allowed.
    pub const fn is_enabled(self) -> bool {
        self.enabled
    }
}

impl Default for OscPolicy {
    fn default() -> Self {
        Self::enabled()
    }
}

/// Errors produced when validating or emitting terminal protocol sequences.
#[derive(Debug, Error)]
pub enum TermError {
    #[error("invalid OSC 7501 status id: {0}")]
    InvalidStatusId(String),

    #[error("invalid OSC 7501 app identifier: {0}")]
    InvalidAppId(String),

    #[error("invalid OSC 7501 progress value {0}: expected 0..=100")]
    InvalidProgress(u8),

    #[error("invalid OSC 8 hyperlink URL: {0}")]
    InvalidUrl(String),

    #[error("OSC 52 clipboard payload too large: {bytes} bytes exceeds limit of {max_bytes}")]
    PayloadTooLarge { bytes: usize, max_bytes: usize },

    #[error("invalid OSC 7577 {field}: {reason}")]
    InvalidResumeField {
        field: &'static str,
        reason: &'static str,
    },

    #[error("terminal I/O error: {0}")]
    Io(#[from] std::io::Error),
}
