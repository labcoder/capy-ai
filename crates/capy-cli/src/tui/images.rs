//! Bounded pure-Rust inline image previews (Kitty Graphics `U=1` and Unicode half-blocks).
//!
//! Responsibilities:
//! - `ImageMode` CLI/env/runtime configuration (`auto`, `kitty`, `halfblocks`, `off`).
//! - Safe, non-mutating protocol selection from `TerminalCaps`, `OscPolicy`, and viewport width
//!   (never mutates tmux `allow-passthrough` and never runs blocking stdio queries).
//! - `ImageCache` with strict 10 MiB byte limit, off-thread image decoding, and bounded LRU
//!   eviction (max 16 decoded entries).

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use capy_api::models::MessageAttachmentFile;
use image::DynamicImage;
use image::imageops::FilterType;
use ratatui::Frame;
use ratatui::layout::{Rect, Size};
use ratatui_image::picker::ProtocolType;
use ratatui_image::protocol::halfblocks::Halfblocks;
use ratatui_image::protocol::kitty::Kitty;
use ratatui_image::sliced::{SignedPosition, SlicedImage, SlicedProtocol};
use ratatui_image::{FontSize, Resize};

use crate::term::{OscPolicy, TerminalCaps};

/// Environment variable overriding the default inline image mode.
pub const ENV_IMAGES: &str = "CAPY_IMAGES";

/// Strict upper bound on downloaded image attachment bytes (10 MiB).
pub const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;

/// Maximum number of decoded image entries retained in the LRU cache.
pub const MAX_CACHED_IMAGES: usize = 16;

/// Maximum number of non-ready status entries (failed / too large) retained in memory.
const MAX_STATUS_ENTRIES: usize = 256;

/// Maximum terminal rows occupied by a single inline image preview.
pub const MAX_IMAGE_ROWS: u16 = 12;

/// Minimum terminal columns required before enabling Kitty Graphics inline previews.
/// Below this threshold (e.g. Rex iOS narrow pane), previews render as half-blocks.
pub const NARROW_IMAGE_COLS: u16 = 60;

/// Minimum inner transcript columns needed to show an inline image preview beneath its card.
pub const MIN_PREVIEW_INNER_COLS: u16 = 12;

const MAX_DECODED_DIMENSION_PX: u32 = 1600;
const MAX_INPUT_DIMENSION_PX: u32 = 16_384;
const FALLBACK_FONT_SIZE: FontSize = FontSize::new(10, 20);
const MAX_ENCODINGS_PER_IMAGE: usize = 4;

/// Process-wide Kitty Graphics image ID counter shared by every `ImageCache` instance
/// (chat attachments, sidebar Captain avatars, Digest avatars, and the Lightbox).
static NEXT_KITTY_IMAGE_ID: AtomicU32 = AtomicU32::new(1);

/// Allocates a strictly non-zero, process-wide unique Kitty Graphics image ID.
pub fn alloc_global_kitty_id() -> u32 {
    loop {
        let cur = NEXT_KITTY_IMAGE_ID.load(Ordering::Relaxed);
        let id = if cur == 0 { 1 } else { cur };
        let next = id.wrapping_add(1);
        let next = if next == 0 { 1 } else { next };
        if NEXT_KITTY_IMAGE_ID
            .compare_exchange_weak(cur, next, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            return id;
        }
    }
}

/// User-configured inline image preview mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImageMode {
    #[default]
    Auto,
    Kitty,
    Halfblocks,
    Dither,
    Off,
}

impl ImageMode {
    /// Parses a case-insensitive mode name (`auto`, `kitty`, `halfblocks`, `dither`, `off`).
    pub fn from_str_opt(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "kitty" => Some(Self::Kitty),
            "halfblocks" | "half-blocks" | "halfblock" => Some(Self::Halfblocks),
            "dither" | "braille" | "bayer" => Some(Self::Dither),
            "off" | "none" | "disabled" => Some(Self::Off),
            _ => None,
        }
    }

    /// Resolves effective mode from CLI flag, `CAPY_IMAGES`, or `ImageMode::Auto`.
    pub fn resolve(cli_override: Option<Self>) -> Self {
        Self::resolve_with_env(cli_override, |key| std::env::var(key).ok())
    }

    /// Pure mode resolution helper parameterized over env lookup for testing.
    pub fn resolve_with_env<F>(cli_override: Option<Self>, mut env_lookup: F) -> Self
    where
        F: FnMut(&str) -> Option<String>,
    {
        if let Some(mode) = cli_override {
            return mode;
        }
        env_lookup(ENV_IMAGES)
            .as_deref()
            .and_then(Self::from_str_opt)
            .unwrap_or(Self::Auto)
    }

    /// Cycles runtime preview modes (`auto` -> `halfblocks` -> `off` -> `auto`).
    #[must_use]
    pub const fn cycle(self) -> Self {
        match self {
            Self::Auto | Self::Kitty => Self::Halfblocks,
            Self::Halfblocks | Self::Dither => Self::Off,
            Self::Off => Self::Auto,
        }
    }

    /// Human-readable mode label for UI toasts and badges.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Kitty => "kitty",
            Self::Halfblocks => "halfblocks",
            Self::Dither => "dither",
            Self::Off => "off",
        }
    }
}

/// Concrete rendering protocol selected for the current frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageProtocol {
    Kitty,
    Halfblocks,
    Dither,
    Off,
}

impl ImageProtocol {
    /// Maps to `ratatui_image::picker::ProtocolType`, or `None` when previews are disabled or dithered.
    pub const fn picker_protocol_type(self) -> Option<ProtocolType> {
        match self {
            Self::Kitty => Some(ProtocolType::Kitty),
            Self::Halfblocks => Some(ProtocolType::Halfblocks),
            Self::Dither | Self::Off => None,
        }
    }
}

/// Terminal image rendering configuration derived safely without mutating tmux or querying stdio.
#[derive(Debug, Clone, Copy)]
pub struct ImageConfig {
    pub caps: TerminalCaps,
    pub osc_policy: OscPolicy,
    pub font_size: FontSize,
}

impl ImageConfig {
    /// Derives `ImageConfig` from already-probed `TerminalCaps`, `OscPolicy`, and non-mutating
    /// `TIOCGWINSZ` cell dimensions.
    pub fn from_caps(caps: TerminalCaps, osc_policy: OscPolicy) -> Self {
        Self {
            caps,
            osc_policy,
            font_size: detect_font_size(caps.is_tty),
        }
    }

    /// Deterministic non-TTY config for `TestBackend` and unit tests.
    pub const fn for_tests() -> Self {
        Self {
            caps: TerminalCaps::non_tty(),
            osc_policy: OscPolicy::disabled(),
            font_size: FALLBACK_FONT_SIZE,
        }
    }
}

/// Selects the effective rendering protocol from `mode`, `TerminalCaps`, `OscPolicy`, and
/// viewport width without mutating tmux or querying terminal stdio.
///
/// Rules:
/// - `ImageMode::Off` -> `Off`
/// - `--no-osc` (`!osc_policy.is_enabled()`) -> never emits Kitty escapes; falls back to `Halfblocks`
/// - Narrow viewport (`< 60` cols) -> `Halfblocks`
/// - Non-TTY (`!caps.is_tty`) -> `Halfblocks`
/// - `Auto` -> `Kitty` only when `caps.is_tty && caps.kitty_graphics`, else `Halfblocks`
/// - `Kitty` -> `Kitty` when `caps.is_tty`, else `Halfblocks`
pub const fn select_image_protocol(
    mode: ImageMode,
    caps: TerminalCaps,
    osc_policy: OscPolicy,
    viewport_cols: u16,
) -> ImageProtocol {
    if matches!(mode, ImageMode::Off) {
        return ImageProtocol::Off;
    }
    if matches!(mode, ImageMode::Dither) {
        return ImageProtocol::Dither;
    }
    if !osc_policy.is_enabled() || !caps.is_tty || viewport_cols < NARROW_IMAGE_COLS {
        return ImageProtocol::Halfblocks;
    }

    match mode {
        ImageMode::Off => ImageProtocol::Off,
        ImageMode::Dither => ImageProtocol::Dither,
        ImageMode::Halfblocks => ImageProtocol::Halfblocks,
        ImageMode::Kitty => ImageProtocol::Kitty,
        ImageMode::Auto => {
            if caps.kitty_graphics {
                ImageProtocol::Kitty
            } else {
                ImageProtocol::Halfblocks
            }
        }
    }
}

/// Reads terminal cell dimensions via `ioctl(TIOCGWINSZ)` with a safe `10x20` fallback.
///
/// Never enters raw mode, never writes escape queries, and never spawns `tmux`.
pub fn detect_font_size(is_tty: bool) -> FontSize {
    if !is_tty {
        return FALLBACK_FONT_SIZE;
    }
    let Ok(ws) = crossterm::terminal::window_size() else {
        return FALLBACK_FONT_SIZE;
    };
    if ws.width == 0 || ws.height == 0 || ws.columns == 0 || ws.rows == 0 {
        return FALLBACK_FONT_SIZE;
    }
    let cell_w = (ws.width / ws.columns).max(1);
    let cell_h = (ws.height / ws.rows).max(1);
    FontSize::new(cell_w, cell_h)
}

/// Returns `true` when the attachment is a supported image (`png`, `jpeg`, `gif`, `webp`)
/// identified by MIME type or filename extension.
pub fn is_supported_image_attachment(file: &MessageAttachmentFile) -> bool {
    let mime = file
        .media_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    if matches!(
        mime.as_str(),
        "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp"
    ) {
        return true;
    }

    if mime.starts_with("text/") {
        return false;
    }

    Path::new(&file.name)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "webp"
            )
        })
}

/// Decodes raw image bytes off the UI thread, validating pixel bounds and downscaling huge
/// images to thumbnail bounds so resize/re-encode stays fast.
pub fn decode_image_bytes(bytes: &[u8]) -> Result<DynamicImage, String> {
    if bytes.is_empty() {
        return Err("empty image".to_owned());
    }
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err("exceeds 10 MiB limit".to_owned());
    }

    let img = image::load_from_memory(bytes).map_err(|err| format!("decode failed: {err}"))?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 || w > MAX_INPUT_DIMENSION_PX || h > MAX_INPUT_DIMENSION_PX {
        return Err(format!("unsupported dimensions {w}x{h}"));
    }

    if w > MAX_DECODED_DIMENSION_PX || h > MAX_DECODED_DIMENSION_PX {
        Ok(img.resize(
            MAX_DECODED_DIMENSION_PX,
            MAX_DECODED_DIMENSION_PX,
            FilterType::Triangle,
        ))
    } else {
        Ok(img)
    }
}

/// Request emitted during transcript layout when a visible image attachment needs lazy download.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageLoadRequest {
    pub file_id: String,
    pub size_bytes: f64,
}

/// Read-only inspection view of a cached attachment's current state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageStatus<'a> {
    Idle,
    Loading,
    Ready { width: u32, height: u32 },
    Failed(&'a str),
    TooLarge,
}

struct CachedProtocol {
    protocol: ImageProtocol,
    size: Size,
    is_tmux: bool,
    kitty_id: Option<u32>,
    sliced: SlicedProtocol,
}

enum CacheEntry {
    Loading,
    Ready {
        image: Arc<DynamicImage>,
        encoded: Vec<CachedProtocol>,
    },
    Failed(String),
    TooLarge,
}

/// Bounded LRU cache mapping attachment `file_id`s to decoded images and protocol encodings.
pub struct ImageCache {
    capacity: usize,
    entries: HashMap<String, CacheEntry>,
    ready_lru: VecDeque<String>,
    status_order: VecDeque<String>,
}

impl Default for ImageCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ImageCache {
    /// Creates an `ImageCache` bounded to [`MAX_CACHED_IMAGES`] decoded entries.
    pub fn new() -> Self {
        Self::with_capacity(MAX_CACHED_IMAGES)
    }

    /// Creates an `ImageCache` with an explicit decoded-entry capacity (at least 1).
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: HashMap::new(),
            ready_lru: VecDeque::new(),
            status_order: VecDeque::new(),
        }
    }

    /// Returns the number of currently cached decoded images.
    pub fn ready_count(&self) -> usize {
        self.ready_lru.len()
    }

    /// Returns the current lifecycle status for `file_id`.
    pub fn status(&self, file_id: &str) -> ImageStatus<'_> {
        match self.entries.get(file_id) {
            None => ImageStatus::Idle,
            Some(CacheEntry::Loading) => ImageStatus::Loading,
            Some(CacheEntry::Ready { image, .. }) => ImageStatus::Ready {
                width: image.width(),
                height: image.height(),
            },
            Some(CacheEntry::Failed(reason)) => ImageStatus::Failed(reason.as_str()),
            Some(CacheEntry::TooLarge) => ImageStatus::TooLarge,
        }
    }

    /// Marks `file_id` as `Loading` (if not already `Ready`).
    pub fn mark_loading(&mut self, file_id: impl Into<String>) {
        let id = file_id.into();
        if matches!(self.entries.get(&id), Some(CacheEntry::Ready { .. })) {
            return;
        }
        self.insert_status_entry(id, CacheEntry::Loading);
    }

    /// Marks `file_id` as `Failed(reason)`.
    pub fn mark_failed(&mut self, file_id: impl Into<String>, reason: impl Into<String>) {
        let id = file_id.into();
        self.remove_from_lru(&id);
        self.insert_status_entry(id, CacheEntry::Failed(reason.into()));
    }

    /// Marks `file_id` as `TooLarge`.
    pub fn mark_too_large(&mut self, file_id: impl Into<String>) {
        let id = file_id.into();
        self.remove_from_lru(&id);
        self.insert_status_entry(id, CacheEntry::TooLarge);
    }

    /// Resets any `Loading` entries back to `Idle` (used when switching away from a thread).
    pub fn reset_loading(&mut self) {
        let loading_ids: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, v)| matches!(v, CacheEntry::Loading))
            .map(|(k, _)| k.clone())
            .collect();
        for id in loading_ids {
            self.entries.remove(&id);
            self.status_order.retain(|item| item != &id);
        }
    }

    /// Validates, decodes, and caches raw bytes synchronously (useful for tests or small fixtures).
    pub fn insert_bytes(&mut self, file_id: impl Into<String>, bytes: &[u8]) {
        let id = file_id.into();
        if bytes.len() > MAX_IMAGE_BYTES {
            self.mark_too_large(id);
            return;
        }
        match decode_image_bytes(bytes) {
            Ok(img) => self.insert_decoded(id, Arc::new(img)),
            Err(reason) => self.mark_failed(id, reason),
        }
    }

    /// Stores an already-decoded `DynamicImage` and evicts the least-recently-used entry if full.
    pub fn insert_decoded(&mut self, file_id: impl Into<String>, image: Arc<DynamicImage>) {
        let id = file_id.into();
        self.status_order.retain(|item| item != &id);
        self.entries.insert(
            id.clone(),
            CacheEntry::Ready {
                image,
                encoded: Vec::new(),
            },
        );
        self.touch_lru(&id);
        self.evict_ready_over_capacity();
    }

    /// Returns an `Arc` handle to the cached decoded image for `file_id`, updating LRU recency.
    pub fn get_decoded(&mut self, file_id: &str) -> Option<Arc<DynamicImage>> {
        let img = match self.entries.get(file_id) {
            Some(CacheEntry::Ready { image, .. }) => Arc::clone(image),
            _ => return None,
        };
        self.touch_lru(file_id);
        Some(img)
    }

    /// Computes the aspect-preserving preview size in cells within `max_width x max_height`,
    /// clamped to [`MAX_IMAGE_ROWS`].
    pub fn preview_cell_size(
        &self,
        file_id: &str,
        max_width: u16,
        max_height: u16,
        font_size: FontSize,
    ) -> Option<Size> {
        self.fitted_cell_size(
            file_id,
            max_width,
            max_height.min(MAX_IMAGE_ROWS),
            font_size,
        )
    }

    /// Computes the aspect-preserving fitted cell size within `max_width x max_height`
    /// without the inline `MAX_IMAGE_ROWS` cap (used by thumbnail cards and the Lightbox).
    pub fn fitted_cell_size(
        &self,
        file_id: &str,
        max_width: u16,
        max_height: u16,
        font_size: FontSize,
    ) -> Option<Size> {
        if max_width == 0 || max_height == 0 {
            return None;
        }
        let Some(CacheEntry::Ready { image, .. }) = self.entries.get(file_id) else {
            return None;
        };
        let fitted = Resize::Fit(Some(FilterType::Triangle)).size_for(
            image,
            font_size,
            Size::new(max_width, max_height),
        );
        Some(Size::new(
            fitted.width.clamp(1, max_width),
            fitted.height.clamp(1, max_height),
        ))
    }

    /// Returns the process-wide unique Kitty image ID assigned to an already-encoded
    /// `(file_id, size, is_tmux)` entry, if present.
    pub fn cached_kitty_id(&self, file_id: &str, size: Size, is_tmux: bool) -> Option<u32> {
        match self.entries.get(file_id) {
            Some(CacheEntry::Ready { encoded, .. }) => encoded
                .iter()
                .find(|c| {
                    c.protocol == ImageProtocol::Kitty && c.size == size && c.is_tmux == is_tmux
                })
                .and_then(|c| c.kitty_id),
            _ => None,
        }
    }

    /// Returns a cached or freshly encoded `SlicedProtocol` for `(protocol, size, is_tmux)`,
    /// updating LRU recency.
    pub fn get_or_encode_sliced(
        &mut self,
        file_id: &str,
        protocol: ImageProtocol,
        size: Size,
        font_size: FontSize,
        is_tmux: bool,
    ) -> Option<&SlicedProtocol> {
        if matches!(protocol, ImageProtocol::Off) || size.width == 0 || size.height == 0 {
            return None;
        }

        let has_match = match self.entries.get(file_id) {
            Some(CacheEntry::Ready { encoded, .. }) => encoded
                .iter()
                .any(|c| c.protocol == protocol && c.size == size && c.is_tmux == is_tmux),
            _ => return None,
        };

        if !has_match {
            let image = match self.entries.get(file_id) {
                Some(CacheEntry::Ready { image, .. }) => Arc::clone(image),
                _ => return None,
            };
            let resized =
                Resize::Fit(Some(FilterType::Triangle)).resize(&image, font_size, size, None);
            // Construct protocol objects directly instead of Picker::from_query_stdio /
            // Picker::halfblocks, which shell out to `tmux set -p allow-passthrough on`.
            let (kitty_id, sliced) = match protocol {
                ImageProtocol::Halfblocks => {
                    let hb = Halfblocks::new(resized, size).ok()?;
                    (None, SlicedProtocol::Halfblocks(hb))
                }
                ImageProtocol::Kitty => {
                    let id = alloc_global_kitty_id();
                    let kitty = Kitty::new(resized, size, id, is_tmux, false, false).ok()?;
                    (Some(id), SlicedProtocol::Kitty(kitty))
                }
                ImageProtocol::Dither | ImageProtocol::Off => return None,
            };
            if let Some(CacheEntry::Ready { encoded, .. }) = self.entries.get_mut(file_id) {
                if encoded.len() >= MAX_ENCODINGS_PER_IMAGE {
                    encoded.remove(0);
                }
                encoded.push(CachedProtocol {
                    protocol,
                    size,
                    is_tmux,
                    kitty_id,
                    sliced,
                });
            }
        }

        self.touch_lru(file_id);
        match self.entries.get(file_id) {
            Some(CacheEntry::Ready { encoded, .. }) => encoded
                .iter()
                .find(|c| c.protocol == protocol && c.size == size && c.is_tmux == is_tmux)
                .map(|c| &c.sliced),
            _ => None,
        }
    }

    fn touch_lru(&mut self, file_id: &str) {
        self.ready_lru.retain(|item| item != file_id);
        self.ready_lru.push_back(file_id.to_owned());
    }

    fn remove_from_lru(&mut self, file_id: &str) {
        self.ready_lru.retain(|item| item != file_id);
    }

    fn evict_ready_over_capacity(&mut self) {
        while self.ready_lru.len() > self.capacity {
            if let Some(oldest) = self.ready_lru.pop_front() {
                self.entries.remove(&oldest);
            }
        }
    }

    fn insert_status_entry(&mut self, id: String, entry: CacheEntry) {
        self.status_order.retain(|item| item != &id);
        self.status_order.push_back(id.clone());
        self.entries.insert(id, entry);
        while self.status_order.len() > MAX_STATUS_ENTRIES {
            if let Some(oldest) = self.status_order.pop_front()
                && !matches!(self.entries.get(&oldest), Some(CacheEntry::Ready { .. }))
            {
                self.entries.remove(&oldest);
            }
        }
    }
}

/// Renders a pre-encoded `SlicedProtocol` inside `inner` at `(x_offset, rel_y)`.
pub fn render_sliced_image(
    frame: &mut Frame<'_>,
    inner: Rect,
    sliced: &SlicedProtocol,
    x_offset: u16,
    rel_y: i16,
) {
    let x = i16::try_from(x_offset).unwrap_or(i16::MAX);
    frame.render_widget(
        SlicedImage::new(sliced, SignedPosition::from((x, rel_y))),
        inner,
    );
}
