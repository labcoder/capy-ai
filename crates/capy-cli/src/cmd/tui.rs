//! CLI entrypoint for `capy tui` Mission Control.

use crate::cli::{ImageModeArg, ThemePresetArg, TuiViewArg};
use crate::exit::{CliError, ExitCode};
use crate::output::OutputConfig;
use crate::tui::images::ImageMode;
use crate::tui::{MissionParams, MissionView, run_mission};

/// Parsed arguments for `capy tui`.
#[allow(clippy::struct_excessive_bools)]
pub struct TuiCmdParams {
    pub project: Option<String>,
    pub captain: Option<String>,
    pub thread: Option<String>,
    pub view: TuiViewArg,
    pub reduced_motion: bool,
    pub no_mouse: bool,
    pub images: Option<ImageModeArg>,
    pub compact: bool,
    pub theme: Option<ThemePresetArg>,
    pub no_splash: bool,
}

/// Runs `capy tui` Mission Control.
pub async fn run(params: TuiCmdParams, out: OutputConfig) -> Result<ExitCode, CliError> {
    let view = match params.view {
        TuiViewArg::Captains => MissionView::Captains,
        TuiViewArg::Inbox => MissionView::Inbox,
        TuiViewArg::Overview => MissionView::Overview,
        TuiViewArg::Map => MissionView::Map,
    };
    run_mission(
        MissionParams {
            project: params.project,
            captain: params.captain,
            thread: params.thread,
            view,
            reduced_motion: params.reduced_motion,
            no_mouse: params.no_mouse,
            images: ImageMode::resolve(params.images.map(ImageModeArg::to_tui)),
            compact: params.compact,
            theme: params.theme.map(ThemePresetArg::to_config),
            no_splash: params.no_splash,
        },
        out,
    )
    .await
}
