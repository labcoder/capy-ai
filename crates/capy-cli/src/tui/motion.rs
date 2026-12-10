//! Calm, bounded `tachyonfx` motion controller.
//!
//! Motion discipline:
//! - 0ms instant for high-frequency navigation and focus switches.
//! - Breathing luminance sweep on the active streaming rail (`▍`) capped at `<= 8 fps`.
//! - Crisp `150ms` ease-out transitions for modals and drawers.
//! - Pauses all timers on `FocusLost` (`CSI ?1004`) and under `--reduced-motion` /
//!   `CAPY_REDUCED_MOTION=1`, returning `None` (0 FPS) when idle.
//! - Excludes arbitrary `excluded_rects` (e.g. future Kitty Graphics U=1 placeholders)
//!   so cell effects never corrupt image cells.

use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use tachyonfx::{CellFilter, Effect, EffectTimer, Interpolation, fx};

/// Environment variable disabling motion transitions and the breathing rail.
pub const ENV_REDUCED_MOTION: &str = "CAPY_REDUCED_MOTION";

/// Streaming rail frame interval: 125ms == 8 fps maximum.
pub const STREAM_RAIL_INTERVAL: Duration = Duration::from_millis(125);

/// Short modal/drawer transition frame interval (~60 fps for 150ms, then 0 fps).
pub const TRANSITION_INTERVAL: Duration = Duration::from_millis(16);

/// Duration for crisp modal/drawer ease-out entrances.
pub const MODAL_TRANSITION_MS: u32 = 150;

/// Target screen rectangles supplied by the current frame's layout.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MotionRegions {
    pub backdrop: Option<Rect>,
    pub modal: Option<Rect>,
    pub drawer: Option<Rect>,
    pub streaming_rail: Option<Rect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EffectScope {
    Backdrop,
    Modal,
    Drawer,
}

struct ScopedEffect {
    scope: EffectScope,
    effect: Effect,
}

/// Manages bounded `tachyonfx` transitions and the calm streaming rail pulse.
#[allow(clippy::struct_excessive_bools)]
pub struct MotionController {
    reduced_motion: bool,
    focused: bool,
    streaming: bool,
    ambient_motion: bool,
    transitions: Vec<ScopedEffect>,
    rail_effect: Effect,
}

impl MotionController {
    /// Creates a new controller with explicit `reduced_motion` preference.
    pub fn new(reduced_motion: bool) -> Self {
        Self {
            reduced_motion,
            focused: true,
            streaming: false,
            ambient_motion: false,
            transitions: Vec::new(),
            rail_effect: build_breathing_rail_effect(),
        }
    }

    /// Resolves reduced motion from CLI flag or `CAPY_REDUCED_MOTION`.
    pub fn resolve_reduced_motion(cli_flag: bool) -> bool {
        if cli_flag {
            return true;
        }
        std::env::var(ENV_REDUCED_MOTION).is_ok_and(|val| {
            let trimmed = val.trim();
            matches!(trimmed, "1" | "true" | "TRUE" | "yes" | "YES")
        })
    }

    /// Returns `true` when reduced motion is enabled.
    pub const fn is_reduced_motion(&self) -> bool {
        self.reduced_motion
    }

    /// Returns `true` when the terminal window currently holds focus.
    pub const fn is_focused(&self) -> bool {
        self.focused
    }

    /// Updates terminal window focus (`FocusGained` / `FocusLost`).
    pub fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    /// Updates whether the streaming blockquote rail is active.
    pub fn set_streaming(&mut self, streaming: bool) {
        if self.streaming && !streaming {
            self.rail_effect.reset();
        }
        self.streaming = streaming;
    }

    /// Updates whether an ambient 8 fps Bayer dither fabric (splash or empty state) is visible.
    pub fn set_ambient_motion(&mut self, active: bool) {
        self.ambient_motion = active;
    }

    /// Queues a crisp `150ms` ease-out dim-behind + fade-in for a modal overlay.
    pub fn trigger_modal_open(&mut self) {
        if self.reduced_motion {
            return;
        }
        self.transitions
            .retain(|t| !matches!(t.scope, EffectScope::Backdrop | EffectScope::Modal));

        let backdrop = fx::hsl_shift_fg(
            [0.0, -25.0, -32.0],
            EffectTimer::from_ms(MODAL_TRANSITION_MS, Interpolation::QuadOut),
        );
        let modal = fx::fade_from_fg(
            Color::DarkGray,
            EffectTimer::from_ms(MODAL_TRANSITION_MS, Interpolation::QuadOut),
        );

        self.transitions.push(ScopedEffect {
            scope: EffectScope::Backdrop,
            effect: backdrop,
        });
        self.transitions.push(ScopedEffect {
            scope: EffectScope::Modal,
            effect: modal,
        });
    }

    /// Queues a crisp `150ms` ease-out entrance for the subagent drawer.
    pub fn trigger_drawer_open(&mut self) {
        if self.reduced_motion {
            return;
        }
        self.transitions.retain(|t| t.scope != EffectScope::Drawer);
        let drawer = fx::fade_from_fg(
            Color::DarkGray,
            EffectTimer::from_ms(MODAL_TRANSITION_MS, Interpolation::CubicOut),
        );
        self.transitions.push(ScopedEffect {
            scope: EffectScope::Drawer,
            effect: drawer,
        });
    }

    /// Drops any in-flight modal/drawer transition (e.g. when closed immediately).
    pub fn clear_modal_transitions(&mut self) {
        self.transitions
            .retain(|t| !matches!(t.scope, EffectScope::Backdrop | EffectScope::Modal));
    }

    /// Returns the next required animation tick interval, or `None` (0 FPS) when
    /// idle, unfocused, or under reduced motion.
    pub fn next_tick(&self) -> Option<Duration> {
        if self.reduced_motion || !self.focused {
            return None;
        }
        if !self.transitions.is_empty() {
            return Some(TRANSITION_INTERVAL);
        }
        if self.streaming || self.ambient_motion {
            return Some(STREAM_RAIL_INTERVAL);
        }
        None
    }

    /// Applies active `tachyonfx` cell effects to `buf`, strictly skipping any
    /// cell inside `excluded_rects`.
    pub fn apply(
        &mut self,
        elapsed: Duration,
        buf: &mut Buffer,
        regions: &MotionRegions,
        excluded_rects: &[Rect],
    ) {
        if self.reduced_motion || !self.focused {
            return;
        }

        let exclusion_filter = build_exclusion_filter(excluded_rects);

        for scoped in &mut self.transitions {
            let target_area = match scoped.scope {
                EffectScope::Backdrop => regions.backdrop,
                EffectScope::Modal => regions.modal,
                EffectScope::Drawer => regions.drawer,
            };
            if let Some(area) = target_area.filter(|a| a.width > 0 && a.height > 0) {
                let filter = match (scoped.scope, regions.modal) {
                    (EffectScope::Backdrop, Some(modal_rect)) => {
                        let mut skip = Vec::with_capacity(excluded_rects.len() + 1);
                        skip.push(CellFilter::Area(modal_rect));
                        skip.extend(excluded_rects.iter().copied().map(CellFilter::Area));
                        CellFilter::NoneOf(skip)
                    }
                    _ => exclusion_filter.clone(),
                };
                scoped.effect.filter(filter);
                scoped.effect.process(elapsed, buf, area);
            }
        }
        self.transitions.retain(|scoped| !scoped.effect.done());

        if self.streaming
            && let Some(rail_area) = regions
                .streaming_rail
                .filter(|a| a.width > 0 && a.height > 0)
        {
            let filter = if excluded_rects.is_empty() {
                CellFilter::Text
            } else {
                CellFilter::AllOf(vec![CellFilter::Text, exclusion_filter])
            };
            self.rail_effect.filter(filter);
            if self.rail_effect.process(elapsed, buf, rail_area).is_some() {
                // Reverse directly instead of wrapping in fx::ping_pong, whose
                // filter() in tachyonfx 0.25.3 does not forward to its inner shader.
                self.rail_effect.reset();
                self.rail_effect.reverse();
            }
        }
    }
}

fn build_breathing_rail_effect() -> Effect {
    fx::hsl_shift_fg(
        [0.0, 0.0, 24.0],
        EffectTimer::from_ms(900, Interpolation::SineInOut),
    )
}

fn build_exclusion_filter(excluded_rects: &[Rect]) -> CellFilter {
    if excluded_rects.is_empty() {
        CellFilter::All
    } else {
        CellFilter::NoneOf(
            excluded_rects
                .iter()
                .copied()
                .map(CellFilter::Area)
                .collect(),
        )
    }
}
