//! Calm, bounded `tachyonfx` motion controller.
//!
//! Motion discipline:
//! - 0ms instant for high-frequency navigation and focus switches.
//! - Breathing luminance sweep on the active streaming rail (`▍`) capped at `<= 8 fps`.
//! - Crisp `120ms` ease-out transitions for modals and drawers.
//! - Pauses all timers on `FocusLost` (`CSI ?1004`) and under `--reduced-motion` /
//!   `CAPY_REDUCED_MOTION=1`, returning `None` (0 FPS) when idle.
//! - Excludes arbitrary `excluded_rects` (e.g. future Kitty Graphics U=1 placeholders)
//!   so cell effects never corrupt image cells.

use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};
use tachyonfx::{CellFilter, Effect, EffectTimer, Interpolation, fx};

use crate::tui::theme::Theme;

/// Environment variable disabling motion transitions and the breathing rail.
pub const ENV_REDUCED_MOTION: &str = "CAPY_REDUCED_MOTION";

/// Streaming rail frame interval: 125ms == 8 fps maximum.
pub const STREAM_RAIL_INTERVAL: Duration = Duration::from_millis(125);

/// Short modal/drawer transition frame interval (~60 fps for 120ms, then 0 fps).
pub const TRANSITION_INTERVAL: Duration = Duration::from_millis(16);

/// Duration for crisp modal/drawer ease-out entrances.
pub const MODAL_TRANSITION_MS: u32 = 120;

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

    /// Queues a crisp `120ms` ease-out fade-in for a modal overlay.
    ///
    /// Backdrop dimming is applied persistently every frame via [`dim_modal_backdrop`]
    /// so it never un-dims after the entrance timer settles or on Up/Down navigation.
    pub fn trigger_modal_open(&mut self) {
        if self.reduced_motion {
            return;
        }
        self.transitions.retain(|t| t.scope != EffectScope::Modal);

        let modal = fx::fade_from_fg(
            Color::DarkGray,
            EffectTimer::from_ms(MODAL_TRANSITION_MS, Interpolation::QuadOut),
        );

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
        self.transitions.retain(|t| t.scope != EffectScope::Modal);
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
                EffectScope::Modal => regions.modal,
                EffectScope::Drawer => regions.drawer,
            };
            if let Some(area) = target_area.filter(|a| a.width > 0 && a.height > 0) {
                scoped.effect.filter(exclusion_filter.clone());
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

/// Persistently dims every cell inside `area` outside `modal_rect` and `excluded_rects`.
///
/// Runs on every frame while a modal is open so the backdrop stays consistently dimmed
/// across Up/Down navigation, typing, and under `--reduced-motion`, while leaving
/// Kitty Graphics `U=1` / inline image `excluded_rects` untouched.
pub fn dim_modal_backdrop(
    buf: &mut Buffer,
    area: Rect,
    modal_rect: Rect,
    excluded_rects: &[Rect],
    theme: Theme,
) {
    let target = area.intersection(buf.area);
    let dim_fg = theme.backdrop_dim_fg();
    for y in target.y..target.bottom() {
        for x in target.x..target.right() {
            if point_in_rect(modal_rect, x, y)
                || excluded_rects.iter().any(|r| point_in_rect(*r, x, y))
            {
                continue;
            }
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.modifier.insert(Modifier::DIM);
                if theme.has_color() {
                    cell.fg = darken_fg(cell.fg, dim_fg);
                    if let Color::Rgb(r, g, b) = cell.bg {
                        cell.bg = scale_rgb(r, g, b, 50);
                    }
                }
            }
        }
    }
}

const fn point_in_rect(rect: Rect, x: u16, y: u16) -> bool {
    rect.width > 0
        && rect.height > 0
        && x >= rect.x
        && x < rect.x.saturating_add(rect.width)
        && y >= rect.y
        && y < rect.y.saturating_add(rect.height)
}

const fn darken_fg(fg: Color, fallback: Option<Color>) -> Color {
    match fg {
        Color::Rgb(r, g, b) => scale_rgb(r, g, b, 45),
        _ => match fallback {
            Some(c) => c,
            None => fg,
        },
    }
}

#[allow(clippy::cast_possible_truncation)]
const fn scale_rgb(r: u8, g: u8, b: u8, pct: u16) -> Color {
    Color::Rgb(
        ((r as u16) * pct / 100) as u8,
        ((g as u16) * pct / 100) as u8,
        ((b as u16) * pct / 100) as u8,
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
