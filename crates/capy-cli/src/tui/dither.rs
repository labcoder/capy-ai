//! Capy signature 8x8 Bayer Braille dither fabric, 5-level hue-preserving image dither,
//! and optional welcome splash overlay.

use std::time::Duration;

use image::imageops::FilterType;
use image::{DynamicImage, RgbaImage};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};

use crate::tui::theme::{Theme, rgb_to_ansi256};

/// Maximum animation cadence for the breathing Braille fabric (`<= 8 fps`).
pub const DITHER_INTERVAL: Duration = Duration::from_millis(125);

/// Auto-dismiss duration for the startup Capy welcome splash.
pub const SPLASH_DURATION_MS: u64 = 650;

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

/// Lifecycle state for the optional `capy tui` welcome splash.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplashState {
    pub active: bool,
    pub enabled: bool,
    pub phase: f32,
    pub elapsed_ms: u64,
}

impl Default for SplashState {
    fn default() -> Self {
        Self {
            active: false,
            enabled: true,
            phase: 0.0,
            elapsed_ms: 0,
        }
    }
}

impl SplashState {
    /// Creates an initial splash state (`active = enabled` at startup).
    pub const fn new(enabled: bool) -> Self {
        Self {
            active: enabled,
            enabled,
            phase: 0.0,
            elapsed_ms: 0,
        }
    }

    /// Triggers or replays the welcome splash on demand (`/splash`).
    pub fn trigger(&mut self) {
        self.active = true;
        self.enabled = true;
        self.elapsed_ms = 0;
        self.phase = 0.0;
    }

    /// Dismisses the splash immediately.
    pub fn dismiss(&mut self) {
        self.active = false;
        self.elapsed_ms = 0;
    }

    /// Advances splash elapsed time and phase; returns `true` if it auto-dismissed.
    #[allow(clippy::cast_precision_loss)]
    pub fn advance(&mut self, delta_ms: u64, reduced_motion: bool) -> bool {
        if !self.active {
            return false;
        }
        self.elapsed_ms = self.elapsed_ms.saturating_add(delta_ms);
        if !reduced_motion {
            self.phase = (self.phase + (delta_ms as f32 / 1000.0)) % 1024.0;
        }
        if self.elapsed_ms >= SPLASH_DURATION_MS {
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

/// Builds a crisp procedural Capy emblem image for the Bayer-dithered welcome splash.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
pub fn capy_emblem_image(theme: Theme) -> DynamicImage {
    let width = 36u32;
    let height = 24u32;
    let mut img = RgbaImage::new(width, height);
    let (ar, ag, ab) = match theme.accent() {
        Color::Rgb(red, green, blue) => (f32::from(red), f32::from(green), f32::from(blue)),
        _ => (217.0, 164.0, 65.0),
    };

    for py in 0..height {
        for px in 0..width {
            let nx = (px as f32 + 0.5) / (width as f32) * 2.0 - 1.0;
            let ny = (py as f32 + 0.5) / (height as f32) * 2.0 - 1.0;

            // Rounded Capybara silhouette: warm body ellipse + snout + ear.
            let body = ((nx + 0.12) / 0.72).powi(2) + ((ny - 0.18) / 0.58).powi(2);
            let head = ((nx - 0.34) / 0.44).powi(2) + ((ny + 0.22) / 0.40).powi(2);
            let ear = ((nx - 0.10) / 0.13).powi(2) + ((ny + 0.56) / 0.16).powi(2);
            let inside = body <= 1.0 || head <= 1.0 || ear <= 1.0;

            if !inside {
                continue;
            }

            // Calm eye dot.
            let eye = ((nx - 0.38) / 0.075).powi(2) + ((ny + 0.28) / 0.095).powi(2);
            if eye <= 1.0 {
                img.put_pixel(px, py, image::Rgba([32, 34, 42, 255]));
                continue;
            }

            let highlight = (1.0 - (ny * 0.35 + 0.45)).clamp(0.45, 1.0);
            let red_u8 = (ar * highlight).clamp(0.0, 255.0) as u8;
            let green_u8 = (ag * highlight).clamp(0.0, 255.0) as u8;
            let blue_u8 = (ab * highlight).clamp(0.0, 255.0) as u8;
            img.put_pixel(px, py, image::Rgba([red_u8, green_u8, blue_u8, 255]));
        }
    }

    DynamicImage::ImageRgba8(img)
}

/// Renders the centered Capy Bayer-dithered welcome splash over the breathing Braille fabric.
pub fn render_splash(frame: &mut Frame<'_>, area: Rect, phase: f32, theme: Theme) {
    if area.width < 8 || area.height < 6 {
        return;
    }
    frame.render_widget(Clear, area);
    render_fabric(frame, area, phase, theme);

    let show_emblem = area.width >= 26 && area.height >= 13;
    let emblem_w = 18u16;
    let emblem_h = 6u16;

    let title_line = Line::from(vec![
        Span::styled("capy", theme.accent_style().add_modifier(Modifier::BOLD)),
        Span::styled(format!("  v{}", env!("CARGO_PKG_VERSION")), theme.dim()),
    ]);
    let subtitle_line = Line::from(vec![
        Span::styled("theme: ", theme.dim()),
        Span::styled(theme.preset.as_str(), theme.subtle_text()),
        Span::styled("  ·  press any key", theme.dim()),
    ]);

    let card_w = area.width.min(40);
    let card_h = if show_emblem { emblem_h + 4 } else { 3 };
    let card_x = area.x + area.width.saturating_sub(card_w) / 2;
    let card_y = area.y + area.height.saturating_sub(card_h) / 2;
    let card_rect = Rect::new(card_x, card_y, card_w, card_h);
    frame.render_widget(Clear, card_rect);

    if show_emblem {
        let emb_x = card_x + card_w.saturating_sub(emblem_w) / 2;
        let emb_rect = Rect::new(emb_x, card_y, emblem_w, emblem_h);
        let emblem = capy_emblem_image(theme);
        render_bayer_braille_image(frame, emb_rect, &emblem, theme);

        let text_rect = Rect::new(card_x, card_y + emblem_h + 1, card_w, 2);
        frame.render_widget(
            Paragraph::new(vec![title_line, subtitle_line])
                .alignment(ratatui::layout::Alignment::Center),
            text_rect,
        );
    } else {
        frame.render_widget(
            Paragraph::new(vec![title_line, subtitle_line])
                .alignment(ratatui::layout::Alignment::Center),
            card_rect,
        );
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
}
