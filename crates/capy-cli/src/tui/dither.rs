//! Capy signature 8x8 Bayer Braille dither fabric, 5-level hue-preserving image dither,
//! pixel-accurate Capy logo Braille art, and interactive screensaver/welcome splash.

use std::time::Duration;

use image::imageops::FilterType;
use image::{DynamicImage, RgbaImage};
use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};

use crate::term::ColorSupport;
use crate::tui::theme::{Theme, rgb_to_ansi256};

/// Maximum animation cadence for the breathing Braille fabric (`<= 8 fps`).
pub const DITHER_INTERVAL: Duration = Duration::from_millis(125);

/// Auto-dismiss duration for the startup Capy welcome splash.
pub const SPLASH_DURATION_MS: u64 = 800;

/// Width in terminal cells of the compact Braille Capybara head mascot.
pub const CAPY_MASCOT_WIDTH: u16 = 14;

/// Compact 14x5 Braille Capybara head mascot converted directly from `capy-logo.png`.
pub const CAPY_MASCOT_BRAILLE: [&str; 5] = [
    "⠀⠀⠀⢀⣀⡴⢚⣭⡓⠦⠤⠤⣄⠀",
    "⠀⡤⢞⣩⣴⣾⣿⣿⣿⣷⣾⡇⠈⡷",
    "⡾⢱⣏⡛⠿⠿⣿⣴⣶⣾⣿⡇⠀⡷",
    "⠻⣜⢿⣅⣿⣿⣿⣿⡿⠟⠋⣀⡼⠁",
    "⠀⠈⠓⠦⢭⣍⣩⣥⠤⠖⠊⠁⠀⠀",
];

/// Width in terminal cells of the full Braille Capy logo + wordmark lockup.
pub const CAPY_LOGO_FULL_WIDTH: u16 = 50;

/// Full 50x7 Braille Capy mascot + `capy` wordmark converted directly from `capy-logo.png`.
pub const CAPY_LOGO_FULL_BRAILLE: [&str; 7] = [
    "⠀⠀⠀⠀⠀⣠⡞⣛⠻⣦⣀⣀⡀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀",
    "⠀⠀⣠⡶⢛⣩⣼⣿⣧⣬⣭⣤⠙⢧⠀⠀⠀⠀⣀⣠⣤⣄⡀⠀⠀⠀⢀⣠⣤⣤⣀⠀⠀⢀⣀⡀⣀⣤⣄⡀⠀⢀⣀⣀⠀⠀⠀⠀⣀⣀",
    "⢀⡞⣡⣾⣿⣿⣿⡿⠿⢿⣿⣯⠀⣾⠀⠀⠀⣼⣿⠟⠛⠻⣿⣆⠀⢰⣿⠟⠉⠙⣿⣷⠀⢸⣿⣿⠛⠛⠻⣿⣦⠀⢻⣿⡆⠀⠀⣼⣿⠇",
    "⣾⢰⣏⡙⠿⠿⣿⣶⣾⣿⣿⣿⠀⢸⠀⠀⢸⣿⡏⠀⠀⠀⠉⠁⠀⢀⣴⣶⣶⣶⣿⣿⠀⢸⣿⡇⠀⠀⠀⣿⣿⡆⠈⢿⣿⡄⢰⣿⡟⠀",
    "⣿⠸⣿⡇⣴⣿⣿⣿⣿⣿⡿⠁⢀⡟⠀⠀⠘⣿⣷⡀⠀⢠⣶⡶⠀⣿⣿⠁⠀⢀⣿⣿⠀⢸⣿⣧⡀⠀⢀⣿⣿⠁⠀⠘⣿⣷⣿⡿⠀⠀",
    "⠘⢧⡙⠻⢿⣿⡿⠿⠛⠁⢀⡴⠏⠀⠀⠀⠀⠘⠻⢿⣿⠿⠟⠁⠀⠙⠿⣿⣿⠿⢿⣿⠀⢸⣿⡿⢿⣿⡿⠟⠁⠀⠀⠀⢘⣿⣿⠃⠀⠀",
    "⠀⠀⠙⠳⠦⣤⣤⡤⠶⠞⠋⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⢸⣿⡇⠀⠀⠀⠀⠀⠀⢾⣿⣿⠿⠃⠀⠀⠀",
];

/// Luminous harmonious accent palette for `ascii-magic`-inspired drifting color splashes.
const SPLASH_PALETTE: [(f32, f32, f32); 5] = [
    (217.0, 182.0, 78.0),  // warm Capy olive-gold #D9B64E
    (235.0, 123.0, 155.0), // coral-rose #EB7B9B
    (110.0, 178.0, 240.0), // electric sky #6EB2F0
    (95.0, 209.0, 155.0),  // fresh mint #5FD19B
    (181.0, 147.0, 248.0), // soft lavender #B593F8
];

/// Presentation mode for the Capy welcome / screensaver overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SplashMode {
    /// Brief startup welcome splash that auto-dismisses after [`SPLASH_DURATION_MS`].
    #[default]
    Startup,
    /// Interactive `/splash` screensaver that animates indefinitely until dismissed.
    Screensaver,
}

/// Standard stationary 8x8 Bayer threshold matrix (values `0..64`).
pub const BAYER_8X8: [[u8; 8]; 8] = [
    [0, 32, 8, 40, 2, 34, 10, 42],
    [48, 16, 56, 24, 50, 18, 58, 26],
    [12, 44, 4, 36, 14, 46, 6, 38],
    [60, 28, 52, 20, 62, 30, 54, 22],
    [3, 35, 11, 43, 1, 33, 9, 41],
    [51, 19, 59, 27, 49, 17, 57, 25],
    [15, 47, 7, 39, 13, 45, 5, 37],
    [63, 31, 55, 23, 61, 29, 53, 21],
];

/// Unicode Braille dot bitmasks indexed by `[dy][dx]` (`dy in 0..4`, `dx in 0..2`).
const BRAILLE_DOTS: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];

/// Lifecycle state for the Capy startup splash and indefinite `/splash` screensaver.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplashState {
    pub active: bool,
    pub enabled: bool,
    pub mode: SplashMode,
    pub phase: f32,
    pub elapsed_ms: u64,
}

impl Default for SplashState {
    fn default() -> Self {
        Self {
            active: false,
            enabled: true,
            mode: SplashMode::Startup,
            phase: 0.0,
            elapsed_ms: 0,
        }
    }
}

impl SplashState {
    /// Creates an initial startup splash state (`active = enabled`).
    pub const fn new(enabled: bool) -> Self {
        Self {
            active: enabled,
            enabled,
            mode: SplashMode::Startup,
            phase: 0.0,
            elapsed_ms: 0,
        }
    }

    /// Opens the indefinite interactive Capy screensaver (`/splash` or Command Palette).
    pub fn trigger(&mut self) {
        self.active = true;
        self.enabled = true;
        self.mode = SplashMode::Screensaver;
        self.elapsed_ms = 0;
        self.phase = 0.0;
    }

    /// Dismisses the active splash or screensaver immediately.
    pub fn dismiss(&mut self) {
        self.active = false;
        self.elapsed_ms = 0;
    }

    /// Advances elapsed time and phase; returns `true` only when a startup splash auto-dismisses.
    ///
    /// [`SplashMode::Screensaver`] never auto-dismisses regardless of elapsed time.
    #[allow(clippy::cast_precision_loss)]
    pub fn advance(&mut self, delta_ms: u64, reduced_motion: bool) -> bool {
        if !self.active {
            return false;
        }
        self.elapsed_ms = self.elapsed_ms.saturating_add(delta_ms);
        if !reduced_motion {
            self.phase = (self.phase + (delta_ms as f32 / 1000.0)) % 1024.0;
        }
        if self.mode == SplashMode::Startup && self.elapsed_ms >= SPLASH_DURATION_MS {
            self.active = false;
            return true;
        }
        false
    }
}

/// Converts an 8-dot Braille mask into a Unicode Braille character (`U+2800..=U+28FF`).
pub const fn braille_char(mask: u8) -> char {
    let code = 0x2800_u32 + (mask as u32);
    match char::from_u32(code) {
        Some(ch) => ch,
        None => '\u{2800}',
    }
}

/// Returns the stationary normalized 8x8 Bayer threshold in `(0.0, 1.0)` for sub-pixel `(px, py)`.
pub fn bayer_threshold(px: usize, py: usize) -> f32 {
    let raw = BAYER_8X8[py & 7][px & 7];
    (f32::from(raw) + 0.5) / 64.0
}

/// Deterministic smoothstep 2D value noise in `[0.0, 1.0]`.
#[allow(clippy::cast_possible_truncation)]
pub fn value_noise_2d(x: f32, y: f32, seed: u32) -> f32 {
    let xi = x.floor();
    let yi = y.floor();
    let fx = x - xi;
    let fy = y - yi;

    let ix = xi as i32;
    let iy = yi as i32;

    let u = fx * fx * (3.0 - 2.0 * fx);
    let v = fy * fy * (3.0 - 2.0 * fy);

    let n00 = hash_grid_01(ix, iy, seed);
    let n10 = hash_grid_01(ix.wrapping_add(1), iy, seed);
    let n01 = hash_grid_01(ix, iy.wrapping_add(1), seed);
    let n11 = hash_grid_01(ix.wrapping_add(1), iy.wrapping_add(1), seed);

    let nx0 = n00 + u * (n10 - n00);
    let nx1 = n01 + u * (n11 - n01);
    nx0 + v * (nx1 - nx0)
}

#[allow(clippy::cast_precision_loss, clippy::cast_sign_loss)]
fn hash_grid_01(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393)
        ^ (y as u32).wrapping_mul(668_265_263)
        ^ seed.wrapping_mul(2_246_822_519);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    ((h >> 8) as f32) / 16_777_215.0
}

/// Evaluates one terminal cell `(cell_x, cell_y)` of the counter-drifting two-scale
/// 8x8 Bayer Braille fabric at animation `phase`.
///
/// Cell boundaries and Bayer grid remain stationary in terminal coordinates; low-density
/// regions evaluate to `0` (completely blank).
#[allow(clippy::cast_precision_loss)]
pub fn fabric_cell_mask(cell_x: usize, cell_y: usize, phase: f32) -> u8 {
    let mut mask = 0u8;
    let origin_x = cell_x.saturating_mul(2);
    let origin_y = cell_y.saturating_mul(4);

    for (dy, dot_row) in BRAILLE_DOTS.iter().enumerate() {
        let py = origin_y + dy;
        let fy = py as f32;
        for (dx, &bit) in dot_row.iter().enumerate() {
            let px = origin_x + dx;
            let fx = px as f32;

            // Two counter-drifting noise fields at two spatial scales.
            let n_broad = value_noise_2d(
                fx * 0.052 + phase * 0.22,
                fy * 0.052 + phase * 0.11,
                0xC49A_1701,
            );
            let n_fine = value_noise_2d(
                fx * 0.135 - phase * 0.17,
                fy * 0.135 + phase * 0.19,
                0xC49A_1702,
            );
            let combined = 0.62 * n_broad + 0.38 * n_fine;
            // Low-density regions stay completely blank so text & wallpaper breathe.
            let density = ((combined - 0.48) / 0.52).clamp(0.0, 1.0) * 0.42;
            if density > bayer_threshold(px, py) {
                mask |= bit;
            }
        }
    }

    mask
}

/// Renders the calm stationary-grid 8x8 Bayer Braille fabric across `area` on a
/// transparent background (`Color::Reset`).
pub fn render_fabric(frame: &mut Frame<'_>, area: Rect, phase: f32, theme: Theme) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let ink = theme.dither_ink();
    let buf = frame.buffer_mut();
    for row in 0..area.height {
        let y = area.y.saturating_add(row);
        for col in 0..area.width {
            let x = area.x.saturating_add(col);
            let mask = fabric_cell_mask(usize::from(col), usize::from(row), phase);
            if mask == 0 {
                continue;
            }
            if let Some(cell) = buf.cell_mut((x, y)) {
                let mut ch_buf = [0u8; 4];
                let sym = braille_char(mask).encode_utf8(&mut ch_buf);
                cell.set_symbol(sym);
                cell.set_style(ink);
            }
        }
    }
}

/// Converts a `DynamicImage` into crisp, 5-level hue-preserving 8x8 Bayer-dithered
/// Unicode Braille `Line`s sized to `width x height` terminal cells.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn dither_image_to_lines(
    image: &DynamicImage,
    width: u16,
    height: u16,
    theme: Theme,
) -> Vec<Line<'static>> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let px_w = u32::from(width).saturating_mul(2);
    let px_h = u32::from(height).saturating_mul(4);
    let resized = image.resize_exact(px_w, px_h, FilterType::Triangle);
    let rgba = resized.to_rgba8();

    let mut lines = Vec::with_capacity(usize::from(height));
    for cy in 0..usize::from(height) {
        let mut spans: Vec<Span<'static>> = Vec::with_capacity(usize::from(width));
        for cx in 0..usize::from(width) {
            let (mask, color) = dither_cell(&rgba, cx, cy, theme);
            if mask == 0 {
                spans.push(Span::raw(" "));
            } else {
                let style = match color {
                    Some(c) => Style::new().fg(c),
                    None => Style::new(),
                };
                spans.push(Span::styled(braille_char(mask).to_string(), style));
            }
        }
        lines.push(Line::from(spans));
    }
    lines
}

/// Renders a `DynamicImage` into `area` using 5-level hue-preserving 8x8 Bayer Braille dithering.
pub fn render_bayer_braille_image(
    frame: &mut Frame<'_>,
    area: Rect,
    image: &DynamicImage,
    theme: Theme,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let lines = dither_image_to_lines(image, area.width, area.height, theme);
    frame.render_widget(Paragraph::new(lines), area);
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn dither_cell(rgba: &RgbaImage, cx: usize, cy: usize, theme: Theme) -> (u8, Option<Color>) {
    let origin_x = cx * 2;
    let origin_y = cy * 4;

    let mut mask = 0u8;
    let mut sum_r = 0.0f32;
    let mut sum_g = 0.0f32;
    let mut sum_b = 0.0f32;
    let mut sum_w = 0.0f32;
    let mut level_acc = 0.0f32;
    let mut opaque_count = 0.0f32;

    for (dy, dot_row) in BRAILLE_DOTS.iter().enumerate() {
        let py = origin_y + dy;
        for (dx, &bit) in dot_row.iter().enumerate() {
            let px = origin_x + dx;
            let pixel = rgba.get_pixel(px as u32, py as u32).0;
            let alpha = f32::from(pixel[3]) / 255.0;
            if alpha < 0.25 {
                continue;
            }
            let red = f32::from(pixel[0]) / 255.0;
            let green = f32::from(pixel[1]) / 255.0;
            let blue = f32::from(pixel[2]) / 255.0;
            let luma = (0.2126 * red + 0.7152 * green + 0.0722 * blue).clamp(0.0, 1.0);

            // 5-level ordered 8x8 Bayer threshold (levels 0..=4).
            let thresh = bayer_threshold(px, py) - 0.5;
            let level = (luma * 4.0 + thresh).round().clamp(0.0, 4.0);
            level_acc += level;
            opaque_count += 1.0;

            if level >= 1.0 {
                mask |= bit;
                let weight = alpha * (0.25 + 0.75 * luma);
                sum_r += red * weight;
                sum_g += green * weight;
                sum_b += blue * weight;
                sum_w += weight;
            }
        }
    }

    if mask == 0 || sum_w <= 0.0001 {
        return (0, None);
    }

    if !theme.has_color() {
        return (mask, None);
    }

    // Preserve hue while quantizing brightness to 5 clean perceptual levels.
    let avg_r = (sum_r / sum_w).clamp(0.0, 1.0);
    let avg_g = (sum_g / sum_w).clamp(0.0, 1.0);
    let avg_b = (sum_b / sum_w).clamp(0.0, 1.0);
    let max_c = avg_r.max(avg_g).max(avg_b);
    let avg_level = if opaque_count > 0.0 {
        (level_acc / opaque_count).round().clamp(1.0, 4.0)
    } else {
        4.0
    };
    let quant_scale = 0.35 + (avg_level / 4.0) * 0.65;

    let (r8, g8, b8) = if max_c > 0.001 {
        let nr = ((avg_r / max_c) * quant_scale * 255.0).round() as u8;
        let ng = ((avg_g / max_c) * quant_scale * 255.0).round() as u8;
        let nb = ((avg_b / max_c) * quant_scale * 255.0).round() as u8;
        (nr, ng, nb)
    } else {
        let v = (quant_scale * 255.0).round() as u8;
        (v, v, v)
    };

    let color = match theme.effective_color() {
        crate::term::ColorSupport::None => return (mask, None),
        crate::term::ColorSupport::TrueColor => Color::Rgb(r8, g8, b8),
        crate::term::ColorSupport::Ansi256 => Color::Indexed(rgb_to_ansi256(r8, g8, b8)),
        crate::term::ColorSupport::Ansi16 => theme.accent(),
    };
    (mask, Some(color))
}

/// Evaluates one terminal cell of the splash/screensaver Bayer Braille fabric.
///
/// Preserves the stationary 8x8 Bayer matrix and counter-drifting dual-scale noise
/// while lifting contrast slightly above calm empty-state backdrops.
#[allow(clippy::cast_precision_loss)]
pub fn splash_fabric_cell_mask(cell_x: usize, cell_y: usize, phase: f32) -> u8 {
    let mut mask = 0u8;
    let origin_x = cell_x.saturating_mul(2);
    let origin_y = cell_y.saturating_mul(4);

    for (dy, dot_row) in BRAILLE_DOTS.iter().enumerate() {
        let py = origin_y + dy;
        let fy = py as f32;
        for (dx, &bit) in dot_row.iter().enumerate() {
            let px = origin_x + dx;
            let fx = px as f32;

            let n_broad = value_noise_2d(
                fx * 0.052 + phase * 0.22,
                fy * 0.052 + phase * 0.11,
                0xC49A_1701,
            );
            let n_fine = value_noise_2d(
                fx * 0.135 - phase * 0.17,
                fy * 0.135 + phase * 0.19,
                0xC49A_1702,
            );
            let combined = 0.62 * n_broad + 0.38 * n_fine;
            let density = ((combined - 0.44) / 0.56).clamp(0.0, 1.0) * 0.54;
            if density > bayer_threshold(px, py) {
                mask |= bit;
            }
        }
    }

    mask
}

/// Evaluates the `ascii-magic`-inspired multi-hue splash RGB triplet at cell `(col, row)`.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn splash_field_rgb(
    col: usize,
    row: usize,
    width: usize,
    height: usize,
    phase: f32,
) -> (u8, u8, u8) {
    let width_f = (width.max(1)) as f32;
    let height_f = (height.max(1)) as f32;
    let norm_u = (col as f32 + 0.5) / width_f;
    let norm_v = (row as f32 + 0.5) / height_f;

    // 3rd & 4th slow-drifting value-noise fields warp the splash pockets organically.
    let warp_x = value_noise_2d(
        col as f32 * 0.055 + phase * 0.16,
        row as f32 * 0.110 - phase * 0.12,
        0xC49A_2903,
    ) - 0.5;
    let warp_y = value_noise_2d(
        col as f32 * 0.055 - phase * 0.14,
        row as f32 * 0.110 + phase * 0.18,
        0xC49A_2904,
    ) - 0.5;

    let wu = (norm_u + warp_x * 0.22).clamp(-0.2, 1.2);
    let wv = (norm_v + warp_y * 0.22).clamp(-0.2, 1.2);

    let centers: [(f32, f32); 5] = [
        (
            0.20 + 0.14 * (phase * 0.31).sin(),
            0.28 + 0.16 * (phase * 0.23).cos(),
        ),
        (
            0.80 + 0.13 * (phase * 0.27).cos(),
            0.25 + 0.15 * (phase * 0.35).sin(),
        ),
        (
            0.24 + 0.15 * (phase * 0.29 + 1.4).cos(),
            0.75 + 0.14 * (phase * 0.21).sin(),
        ),
        (
            0.76 + 0.14 * (phase * 0.24 + 2.1).sin(),
            0.73 + 0.15 * (phase * 0.32).cos(),
        ),
        (
            0.50 + 0.18 * (phase * 0.19 + 0.8).sin(),
            0.49 + 0.18 * (phase * 0.26 + 1.1).cos(),
        ),
    ];

    let aspect = (width_f / (height_f * 2.0)).clamp(0.6, 2.5);
    let mut sum_r = 0.0f32;
    let mut sum_g = 0.0f32;
    let mut sum_b = 0.0f32;
    let mut sum_w = 0.001f32;

    for (idx, &(cx, cy)) in centers.iter().enumerate() {
        let dx = (wu - cx) * aspect;
        let dy = wv - cy;
        let dist2 = dx * dx + dy * dy;
        let weight = (-dist2 / 0.18).exp();
        let (pr, pg, pb) = SPLASH_PALETTE[idx];
        sum_r += pr * weight;
        sum_g += pg * weight;
        sum_b += pb * weight;
        sum_w += weight;
    }

    let shimmer = 0.72
        + 0.22
            * value_noise_2d(
                col as f32 * 0.08 + phase * 0.21,
                row as f32 * 0.16 - phase * 0.15,
                0xC49A_2905,
            );
    let red = ((sum_r / sum_w) * shimmer).round().clamp(0.0, 255.0) as u8;
    let green = ((sum_g / sum_w) * shimmer).round().clamp(0.0, 255.0) as u8;
    let blue = ((sum_b / sum_w) * shimmer).round().clamp(0.0, 255.0) as u8;
    (red, green, blue)
}

fn splash_color_style(rgb: (u8, u8, u8), theme: Theme, bold: bool) -> Style {
    let base = match theme.effective_color() {
        ColorSupport::None => {
            return if bold {
                Style::new().add_modifier(Modifier::BOLD)
            } else {
                Style::new().add_modifier(Modifier::DIM)
            };
        }
        ColorSupport::TrueColor => Style::new().fg(Color::Rgb(rgb.0, rgb.1, rgb.2)),
        ColorSupport::Ansi256 => {
            Style::new().fg(Color::Indexed(rgb_to_ansi256(rgb.0, rgb.1, rgb.2)))
        }
        ColorSupport::Ansi16 => Style::new().fg(theme.tint_color(rgb)),
    };
    if bold {
        base.add_modifier(Modifier::BOLD)
    } else {
        base
    }
}

/// Renders the multi-hue drifting Bayer Braille fabric for the splash/screensaver overlay.
pub fn render_splash_fabric(frame: &mut Frame<'_>, area: Rect, phase: f32, theme: Theme) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let w = usize::from(area.width);
    let h = usize::from(area.height);
    let buf = frame.buffer_mut();

    for row in 0..area.height {
        let y = area.y.saturating_add(row);
        for col in 0..area.width {
            let x = area.x.saturating_add(col);
            let mask = splash_fabric_cell_mask(usize::from(col), usize::from(row), phase);
            if mask == 0 {
                continue;
            }
            let style = if theme.has_color() {
                let rgb = splash_field_rgb(usize::from(col), usize::from(row), w, h, phase);
                splash_color_style(rgb, theme, false)
            } else {
                theme.dither_ink()
            };
            if let Some(cell) = buf.cell_mut((x, y)) {
                let mut ch_buf = [0u8; 4];
                let sym = braille_char(mask).encode_utf8(&mut ch_buf);
                cell.set_symbol(sym);
                cell.set_style(style);
            }
        }
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn render_braille_logo(
    frame: &mut Frame<'_>,
    area: Rect,
    logo_rect: Rect,
    rows: &[&str],
    phase: f32,
    theme: Theme,
) {
    let logo_w = usize::from(logo_rect.width);
    let logo_h = rows.len();
    let mut active = vec![false; logo_w * logo_h];

    for (ry, line) in rows.iter().enumerate() {
        for (rx, ch) in line.chars().enumerate().take(logo_w) {
            if ch != '\u{2800}' && ch != ' ' {
                active[ry * logo_w + rx] = true;
            }
        }
    }

    let full_w = usize::from(area.width);
    let full_h = usize::from(area.height);
    let buf = frame.buffer_mut();

    for (ry, line) in rows.iter().enumerate() {
        let sy = logo_rect.y.saturating_add(u16::try_from(ry).unwrap_or(0));
        for (rx, ch) in line.chars().enumerate().take(logo_w) {
            let sx = logo_rect.x.saturating_add(u16::try_from(rx).unwrap_or(0));
            let is_active = active[ry * logo_w + rx];

            if is_active {
                let style = if theme.has_color() {
                    let field = splash_field_rgb(
                        usize::from(sx.saturating_sub(area.x)),
                        usize::from(sy.saturating_sub(area.y)),
                        full_w,
                        full_h,
                        phase,
                    );
                    // Luminous warm-ivory + splash hue shimmer keeps the mascot and wordmark crisp.
                    let rgb = (
                        (0.52 * 250.0 + 0.48 * f32::from(field.0)).round() as u8,
                        (0.52 * 246.0 + 0.48 * f32::from(field.1)).round() as u8,
                        (0.52 * 236.0 + 0.48 * f32::from(field.2)).round() as u8,
                    );
                    splash_color_style(rgb, theme, true)
                } else {
                    Style::new().add_modifier(Modifier::BOLD)
                };
                if let Some(cell) = buf.cell_mut((sx, sy)) {
                    let mut ch_buf = [0u8; 4];
                    cell.set_symbol(ch.encode_utf8(&mut ch_buf));
                    cell.set_style(style);
                }
            } else {
                // Keep a 1-cell breathing halo around active cells & preserve interior cutouts.
                let near_active = (-1isize..=1).any(|dy| {
                    (-1isize..=1).any(|dx| {
                        ry.checked_add_signed(dy)
                            .zip(rx.checked_add_signed(dx))
                            .is_some_and(|(ny, nx)| {
                                ny < logo_h && nx < logo_w && active[ny * logo_w + nx]
                            })
                    })
                });
                if near_active && let Some(cell) = buf.cell_mut((sx, sy)) {
                    cell.set_symbol(" ");
                    cell.set_style(Style::reset());
                }
            }
        }
    }
}

/// Renders the centered pixel-accurate Capy Braille splash/screensaver over the
/// `ascii-magic`-inspired multi-color 8x8 Bayer Braille fabric.
pub fn render_splash(
    frame: &mut Frame<'_>,
    area: Rect,
    phase: f32,
    mode: SplashMode,
    theme: Theme,
) {
    if area.width < 8 || area.height < 6 {
        return;
    }
    frame.render_widget(Clear, area);
    render_splash_fabric(frame, area, phase, theme);

    let caption_lines = splash_caption_lines(area.width, mode, theme);
    let caption_h = u16::try_from(caption_lines.len()).unwrap_or(1);

    let logo_spec: Option<(u16, &[&str])> = if area.width >= 60 && area.height >= 13 {
        Some((CAPY_LOGO_FULL_WIDTH, &CAPY_LOGO_FULL_BRAILLE))
    } else if area.width >= 20 && area.height >= 10 {
        Some((CAPY_MASCOT_WIDTH, &CAPY_MASCOT_BRAILLE))
    } else {
        None
    };

    if let Some((logo_w, logo_rows)) = logo_spec {
        let logo_h = u16::try_from(logo_rows.len()).unwrap_or(5);
        let total_h = logo_h.saturating_add(1).saturating_add(caption_h);
        let top_y = area.y + area.height.saturating_sub(total_h) / 2;
        let logo_x = area.x + area.width.saturating_sub(logo_w) / 2;
        let logo_rect = Rect::new(logo_x, top_y, logo_w.min(area.width), logo_h);
        render_braille_logo(frame, area, logo_rect, logo_rows, phase, theme);

        let cap_y = top_y.saturating_add(logo_h).saturating_add(1);
        let cap_rect = Rect::new(
            area.x,
            cap_y,
            area.width,
            caption_h.min(area.bottom().saturating_sub(cap_y)),
        );
        clear_caption_backdrop(frame, cap_rect, &caption_lines);
        frame.render_widget(
            Paragraph::new(caption_lines).alignment(Alignment::Center),
            cap_rect,
        );
    } else {
        let cap_y = area.y + area.height.saturating_sub(caption_h) / 2;
        let cap_rect = Rect::new(
            area.x,
            cap_y,
            area.width,
            caption_h.min(area.bottom().saturating_sub(cap_y)),
        );
        clear_caption_backdrop(frame, cap_rect, &caption_lines);
        frame.render_widget(
            Paragraph::new(caption_lines).alignment(Alignment::Center),
            cap_rect,
        );
    }
}

fn splash_caption_lines(avail_width: u16, mode: SplashMode, theme: Theme) -> Vec<Line<'static>> {
    let preset = theme.preset.as_str().to_owned();
    match mode {
        SplashMode::Startup => {
            let full_len = 4 + 1 + 1 + env!("CARGO_PKG_VERSION").len() + 10 + preset.len() + 16;
            if usize::from(avail_width) >= full_len + 2 {
                vec![Line::from(vec![
                    Span::styled("capy", theme.accent_style().add_modifier(Modifier::BOLD)),
                    Span::styled(format!(" v{}", env!("CARGO_PKG_VERSION")), theme.dim()),
                    Span::styled(" · theme: ", theme.dim()),
                    Span::styled(preset, theme.subtle_text()),
                    Span::styled(" · press any key", theme.dim()),
                ])]
            } else {
                vec![
                    Line::from(vec![
                        Span::styled("capy", theme.accent_style().add_modifier(Modifier::BOLD)),
                        Span::styled(format!(" v{}", env!("CARGO_PKG_VERSION")), theme.dim()),
                        Span::styled(" · theme: ", theme.dim()),
                        Span::styled(preset, theme.subtle_text()),
                    ]),
                    Line::from(Span::styled("press any key", theme.dim())),
                ]
            }
        }
        SplashMode::Screensaver => {
            let full_len = 16 + 10 + preset.len() + 31;
            if usize::from(avail_width) >= full_len + 2 {
                vec![Line::from(vec![
                    Span::styled(
                        "capy screensaver",
                        theme.accent_style().add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(" · theme: ", theme.dim()),
                    Span::styled(preset, theme.subtle_text()),
                    Span::styled(" · press any key or click to return", theme.dim()),
                ])]
            } else {
                vec![
                    Line::from(vec![
                        Span::styled(
                            "capy screensaver",
                            theme.accent_style().add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(" · theme: ", theme.dim()),
                        Span::styled(preset, theme.subtle_text()),
                    ]),
                    Line::from(Span::styled(
                        "press any key or click to return",
                        theme.dim(),
                    )),
                ]
            }
        }
    }
}

fn clear_caption_backdrop(frame: &mut Frame<'_>, rect: Rect, lines: &[Line<'_>]) {
    let buf = frame.buffer_mut();
    for (dy, line) in lines.iter().enumerate() {
        let sy = rect.y.saturating_add(u16::try_from(dy).unwrap_or(0));
        if sy >= rect.bottom() {
            break;
        }
        let text_w = u16::try_from(line.width()).unwrap_or(rect.width);
        let pad_w = text_w.saturating_add(2).min(rect.width);
        let start_x = rect.x + rect.width.saturating_sub(pad_w) / 2;
        for dx in 0..pad_w {
            if let Some(cell) = buf.cell_mut((start_x.saturating_add(dx), sy)) {
                cell.set_symbol(" ");
                cell.set_style(Style::reset());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ThemePreset;
    use crate::term::ColorSupport;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    #[test]
    fn bayer_8x8_has_all_unique_thresholds_and_is_stationary() {
        let mut seen = [false; 64];
        for row in BAYER_8X8 {
            for val in row {
                assert!(val < 64);
                seen[usize::from(val)] = true;
            }
        }
        assert!(seen.iter().all(|&v| v));
        assert_eq!(bayer_threshold(0, 0), bayer_threshold(8, 16));
        assert_ne!(bayer_threshold(0, 0), bayer_threshold(1, 0));
    }

    #[test]
    fn braille_fabric_uses_valid_braille_range_and_stays_static_under_reduced_motion() {
        for mask in 0..=u8::MAX {
            let ch = braille_char(mask);
            assert!(('⠀'..='⣿').contains(&ch), "out of Braille range: {ch:?}");
        }

        let theme = Theme::new(true, ColorSupport::TrueColor);
        let render_once = |phase: f32| {
            let backend = TestBackend::new(40, 12);
            let mut terminal = Terminal::new(backend).expect("terminal");
            terminal
                .draw(|f| render_fabric(f, f.area(), phase, theme))
                .expect("draw");
            let buf = terminal.backend().buffer().clone();
            let mut chars = String::new();
            for y in 0..buf.area.height {
                for x in 0..buf.area.width {
                    let sym = buf[(x, y)].symbol();
                    let ch = sym.chars().next().unwrap_or(' ');
                    assert!(
                        ch == ' ' || ('⠀'..='⣿').contains(&ch),
                        "unexpected symbol {sym:?} at ({x}, {y})"
                    );
                    chars.push(ch);
                }
            }
            chars
        };

        // Determinism + reduced-motion static invariance.
        let mut splash = SplashState::new(true);
        let frame_a = render_once(splash.phase);
        assert!(!splash.advance(125, true));
        let frame_b = render_once(splash.phase);
        assert_eq!(frame_a, frame_b, "reduced motion must freeze fabric phase");
        assert!(frame_a.chars().any(|c| c != ' '));
        assert!(frame_a.chars().any(|c| c == ' '));
    }

    #[test]
    fn bayer_braille_image_dither_preserves_hue_and_respects_mono() {
        let mut red_img = RgbaImage::new(8, 8);
        let mut blue_img = RgbaImage::new(8, 8);
        for pixel in red_img.pixels_mut() {
            *pixel = image::Rgba([220, 40, 40, 255]);
        }
        for pixel in blue_img.pixels_mut() {
            *pixel = image::Rgba([40, 60, 230, 255]);
        }

        let tc = Theme::new(true, ColorSupport::TrueColor);
        let red_lines = dither_image_to_lines(&DynamicImage::ImageRgba8(red_img.clone()), 4, 2, tc);
        let blue_lines = dither_image_to_lines(&DynamicImage::ImageRgba8(blue_img), 4, 2, tc);

        let first_red = red_lines[0]
            .spans
            .iter()
            .find_map(|s| match s.style.fg {
                Some(Color::Rgb(r, g, b)) => Some((r, g, b)),
                _ => None,
            })
            .expect("red rgb fg");
        assert!(first_red.0 > first_red.1 && first_red.0 > first_red.2);

        let first_blue = blue_lines[0]
            .spans
            .iter()
            .find_map(|s| match s.style.fg {
                Some(Color::Rgb(r, g, b)) => Some((r, g, b)),
                _ => None,
            })
            .expect("blue rgb fg");
        assert!(first_blue.2 > first_blue.0 && first_blue.2 > first_blue.1);

        let mono = Theme::with_preset(true, ColorSupport::TrueColor, ThemePreset::Mono);
        let mono_lines = dither_image_to_lines(&DynamicImage::ImageRgba8(red_img), 4, 2, mono);
        for line in mono_lines {
            for span in line.spans {
                assert_eq!(span.style.fg, None);
                assert_eq!(span.style.bg, None);
            }
        }
    }

    #[test]
    fn splash_startup_expires_and_screensaver_runs_indefinitely() {
        let mut startup = SplashState::new(true);
        assert_eq!(startup.mode, SplashMode::Startup);
        assert!(startup.active);
        assert!(!startup.advance(250, false));
        assert!(startup.active);
        assert!(startup.advance(SPLASH_DURATION_MS, false));
        assert!(!startup.active);

        let mut early = SplashState::new(true);
        early.dismiss();
        assert!(!early.active);

        let mut saver = SplashState::default();
        saver.trigger();
        assert!(saver.active);
        assert_eq!(saver.mode, SplashMode::Screensaver);
        assert!(!saver.advance(3_600_000, false));
        assert!(
            saver.active,
            "screensaver must never auto-dismiss after 1 hour"
        );
        assert!(saver.phase > 0.0);
        saver.dismiss();
        assert!(!saver.active);
    }

    #[test]
    fn splash_color_splashes_emit_multi_hue_and_respect_accessibility() {
        use std::collections::BTreeSet;

        let render_buf = |phase: f32, mode: SplashMode, theme: Theme, w: u16, h: u16| {
            let backend = TestBackend::new(w, h);
            let mut term = Terminal::new(backend).expect("test term");
            term.draw(|f| render_splash(f, f.area(), phase, mode, theme))
                .expect("draw splash");
            term.backend().buffer().clone()
        };

        let tc = Theme::with_preset(true, ColorSupport::TrueColor, ThemePreset::Auto);
        let buf = render_buf(0.0, SplashMode::Screensaver, tc, 100, 30);
        let mut distinct_rgb = BTreeSet::new();
        for cell in buf.content() {
            if let Color::Rgb(r, g, b) = cell.fg {
                distinct_rgb.insert((r, g, b));
            }
        }
        assert!(
            distinct_rgb.len() >= 3,
            "expected >= 3 distinct TrueColor RGB splash colors, got {}",
            distinct_rgb.len()
        );

        let ansi256 = Theme::with_preset(true, ColorSupport::Ansi256, ThemePreset::Auto);
        let buf256 = render_buf(0.5, SplashMode::Screensaver, ansi256, 80, 24);
        let mut distinct_idx = BTreeSet::new();
        for cell in buf256.content() {
            if let Color::Indexed(idx) = cell.fg {
                distinct_idx.insert(idx);
            }
        }
        assert!(
            distinct_idx.len() >= 3,
            "expected >= 3 distinct Ansi256 splash colors, got {}",
            distinct_idx.len()
        );

        for colorless in [
            Theme::with_preset(true, ColorSupport::TrueColor, ThemePreset::Mono),
            Theme::with_preset(false, ColorSupport::TrueColor, ThemePreset::CapyWarm),
        ] {
            let cbuf = render_buf(1.25, SplashMode::Screensaver, colorless, 80, 24);
            for cell in cbuf.content() {
                assert_eq!(cell.fg, Color::Reset, "colorless theme emitted fg color");
                assert_eq!(cell.bg, Color::Reset, "colorless theme emitted bg color");
            }
        }

        // Reduced motion freezes the multi-color splash frame deterministically.
        let mut saver = SplashState::default();
        saver.trigger();
        let frame_a = render_buf(saver.phase, saver.mode, tc, 80, 24);
        assert!(!saver.advance(125, true));
        let frame_b = render_buf(saver.phase, saver.mode, tc, 80, 24);
        assert_eq!(frame_a, frame_b);
    }

    #[test]
    fn splash_renders_full_logo_wide_and_compact_mascot_narrow_without_clipping() {
        let buf_to_lines = |buf: &ratatui::buffer::Buffer| -> Vec<String> {
            (0..buf.area.height)
                .map(|y| {
                    (0..buf.area.width)
                        .map(|x| buf.cell((x, y)).map_or(" ", |c| c.symbol()))
                        .collect::<String>()
                })
                .collect()
        };

        let tc = Theme::with_preset(true, ColorSupport::TrueColor, ThemePreset::CapyWarm);

        // Wide 100x30 screensaver: full 50x7 Image #9 Capy logo + wordmark.
        let mut wide_term = Terminal::new(TestBackend::new(100, 30)).expect("wide term");
        wide_term
            .draw(|f| render_splash(f, f.area(), 0.25, SplashMode::Screensaver, tc))
            .expect("draw wide splash");
        let wide_lines = buf_to_lines(wide_term.backend().buffer());
        let wide_text = wide_lines.join("\n");
        println!("=== WIDE 100x30 SCREENSAVER ===\n{wide_text}");
        for row in CAPY_LOGO_FULL_BRAILLE {
            let core: String = row.chars().filter(|&c| c != '\u{2800}').take(6).collect();
            assert!(
                wide_text.contains(&core),
                "wide splash missing full logo segment '{core}'"
            );
        }
        assert!(wide_text.contains("capy screensaver"));
        assert!(wide_text.contains("press any key or click to return"));

        // Narrow 50x18 screensaver: compact 14x5 mascot-only variant.
        let mut narrow_term = Terminal::new(TestBackend::new(50, 18)).expect("narrow term");
        narrow_term
            .draw(|f| render_splash(f, f.area(), 0.25, SplashMode::Screensaver, tc))
            .expect("draw narrow splash");
        let narrow_lines = buf_to_lines(narrow_term.backend().buffer());
        let narrow_text = narrow_lines.join("\n");
        println!("=== NARROW 50x18 SCREENSAVER ===\n{narrow_text}");
        for row in CAPY_MASCOT_BRAILLE {
            let rendered_row = row.trim_matches('\u{2800}').replace('\u{2800}', " ");
            assert!(
                narrow_text.contains(&rendered_row),
                "narrow splash missing mascot row '{rendered_row}'"
            );
        }
        assert!(narrow_text.contains("capy screensaver"));
        assert!(narrow_text.contains("press any key or click to return"));

        // Startup mode caption check.
        let mut start_term = Terminal::new(TestBackend::new(100, 30)).expect("startup term");
        start_term
            .draw(|f| render_splash(f, f.area(), 0.0, SplashMode::Startup, tc))
            .expect("draw startup splash");
        let start_text = buf_to_lines(start_term.backend().buffer()).join("\n");
        assert!(start_text.contains(&format!("capy v{}", env!("CARGO_PKG_VERSION"))));
        assert!(start_text.contains("press any key"));
    }
}
