//! Full-screen Mission Control TUI (`capy tui`).
//!
//! Coordinates Captains & indented Crew Tree, live single-thread Chat (reusing
//! `capy attach` widgets and SSE workers), Captain Digest Inspector, and the
//! unified Needs-You Inbox under a strict `1 + 1` SSE stream budget.

pub mod actions;
pub mod digest;
pub mod inbox;
pub mod keymap;
pub mod loader;
pub mod map;
pub mod modal;
pub mod overview;
pub mod runner;
pub mod state;
pub mod tree;
pub mod view;

pub use runner::run_mission;

/// Top-level Mission Control view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MissionView {
    #[default]
    Captains,
    Inbox,
    Overview,
    Map,
}

/// Parameters passed from the `capy tui` CLI subcommand.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct MissionParams {
    pub project: Option<String>,
    pub captain: Option<String>,
    pub thread: Option<String>,
    pub view: MissionView,
    pub reduced_motion: bool,
    pub no_mouse: bool,
    pub images: crate::tui::images::ImageMode,
    pub compact: bool,
    pub theme: Option<crate::config::ThemePreset>,
    pub no_splash: bool,
}
