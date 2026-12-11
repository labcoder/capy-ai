//! Interactive terminal UI panes (`capy attach` and `capy tui` Mission Control).

pub mod dither;
pub mod images;
pub mod keymap;
pub mod mission;
pub mod modal;
pub mod motion;
pub mod osc_backend;
pub mod osc_sync;
pub mod paste;
pub mod runner;
pub mod selection;
pub mod slash;
pub mod state;
pub mod stream_worker;
pub mod theme;
pub mod widgets;

pub use mission::{MissionParams, MissionView, run_mission};
pub use runner::run_attach;

/// Parameters passed from the `capy attach` CLI subcommand.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct AttachParams {
    pub thread_id: String,
    pub subagents: bool,
    pub reduced_motion: bool,
    pub no_mouse: bool,
    pub images: images::ImageMode,
    pub compact: bool,
    pub theme: Option<crate::config::ThemePreset>,
}
