//! Single-thread live TUI pane (`capy attach <THREAD_ID>`).

pub mod keymap;
pub mod motion;
pub mod osc_backend;
pub mod runner;
pub mod state;
pub mod theme;
pub mod widgets;

pub use runner::run_attach;

/// Parameters passed from the `capy attach` CLI subcommand.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct AttachParams {
    pub thread_id: String,
    pub subagents: bool,
    pub reduced_motion: bool,
    pub no_mouse: bool,
}
