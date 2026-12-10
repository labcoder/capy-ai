//! Incremental, bounded Server-Sent Events (SSE) byte-chunk frame parser.

use std::time::Duration;

use thiserror::Error;

use crate::error::ApiError;
use crate::stream::events::RawSseFrame;

/// Default maximum buffered bytes for a single in-flight SSE frame (4 MiB).
pub const DEFAULT_MAX_BUFFER_BYTES: usize = 4 * 1024 * 1024;

/// Default reconnect delay before a server advertises `retry:` (2000ms per Capy docs).
pub const DEFAULT_RETRY_DELAY: Duration = Duration::from_millis(2_000);

/// Framing error raised by [`SseParser`] on malformed or oversized SSE streams.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SseParseError {
    /// Buffered line/frame data exceeded the configured maximum byte limit.
    #[error("SSE frame exceeded buffer limit of {limit} bytes")]
    BufferExceeded {
        /// Configured maximum buffered byte count.
        limit: usize,
    },

    /// A completed SSE line was not valid UTF-8.
    #[error("SSE stream contained invalid UTF-8")]
    InvalidUtf8,
}

impl From<SseParseError> for ApiError {
    fn from(err: SseParseError) -> Self {
        Self::Stream {
            message: err.to_string(),
        }
    }
}

/// Incremental byte-chunk SSE parser compliant with WHATWG Server-Sent Events.
///
/// Handles arbitrary TCP chunk splits (including mid-UTF-8 codepoints and split
/// `\r\n` terminators), multi-line `data:` fields, comment lines (`: ...`),
/// `id:` resume cursors, `retry:` hints, and bounded buffering to prevent OOM
/// on malformed streams.
#[derive(Debug, Clone)]
pub struct SseParser {
    max_buffer_bytes: usize,
    line_buf: Vec<u8>,
    pending_cr: bool,
    saw_first_line: bool,
    event_type: Option<String>,
    frame_id: Option<String>,
    data_buf: String,
    has_data: bool,
    last_event_id: Option<String>,
    retry_delay: Option<Duration>,
}

impl Default for SseParser {
    fn default() -> Self {
        Self::new()
    }
}

impl SseParser {
    /// Creates a parser with [`DEFAULT_MAX_BUFFER_BYTES`] frame buffer limit.
    pub fn new() -> Self {
        Self::with_max_buffer_bytes(DEFAULT_MAX_BUFFER_BYTES)
    }

    /// Creates a parser with an explicit maximum frame buffer size in bytes.
    pub fn with_max_buffer_bytes(max_buffer_bytes: usize) -> Self {
        Self {
            max_buffer_bytes,
            line_buf: Vec::new(),
            pending_cr: false,
            saw_first_line: false,
            event_type: None,
            frame_id: None,
            data_buf: String::new(),
            has_data: false,
            last_event_id: None,
            retry_delay: None,
        }
    }

    /// Returns the most recent non-empty SSE `id:` cursor seen across frames.
    pub fn last_event_id(&self) -> Option<&str> {
        self.last_event_id.as_deref()
    }

    /// Returns the server-advertised `retry:` delay, if one was received.
    pub fn retry_delay(&self) -> Option<Duration> {
        self.retry_delay
    }

    /// Clears partial in-flight line/frame buffers after a connection drop while
    /// preserving [`Self::last_event_id`] and [`Self::retry_delay`] for resume.
    pub fn reset_connection_buffers(&mut self) {
        self.line_buf.clear();
        self.pending_cr = false;
        self.saw_first_line = false;
        self.event_type = None;
        self.frame_id = None;
        self.data_buf.clear();
        self.has_data = false;
    }

    /// Feeds an arbitrary chunk of raw bytes and returns all complete SSE frames
    /// dispatched by blank lines within this chunk.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<RawSseFrame>, SseParseError> {
        let mut frames = Vec::new();
        let mut idx = 0;

        while idx < chunk.len() {
            if self.pending_cr {
                self.pending_cr = false;
                if chunk[idx] == b'\n' {
                    idx += 1;
                    continue;
                }
            }

            let remaining = &chunk[idx..];
            if let Some(rel_end) = remaining.iter().position(|&b| b == b'\n' || b == b'\r') {
                let seg = &remaining[..rel_end];
                let term = remaining[rel_end];
                idx += rel_end + 1;
                if term == b'\r' {
                    self.pending_cr = true;
                }

                if self.line_buf.is_empty() {
                    self.check_capacity(seg.len())?;
                    self.process_line_bytes(seg, &mut frames)?;
                } else {
                    self.check_capacity(seg.len())?;
                    self.line_buf.extend_from_slice(seg);
                    let line_bytes = std::mem::take(&mut self.line_buf);
                    let result = self.process_line_bytes(&line_bytes, &mut frames);
                    self.line_buf = line_bytes;
                    self.line_buf.clear();
                    result?;
                }
            } else {
                self.check_capacity(remaining.len())?;
                self.line_buf.extend_from_slice(remaining);
                break;
            }
        }

        Ok(frames)
    }

    fn buffered_bytes(&self) -> usize {
        self.line_buf.len()
            + self.data_buf.len()
            + self.event_type.as_ref().map_or(0, String::len)
            + self.frame_id.as_ref().map_or(0, String::len)
    }

    fn check_capacity(&self, additional: usize) -> Result<(), SseParseError> {
        if self.buffered_bytes().saturating_add(additional) > self.max_buffer_bytes {
            return Err(SseParseError::BufferExceeded {
                limit: self.max_buffer_bytes,
            });
        }
        Ok(())
    }

    fn process_line_bytes(
        &mut self,
        bytes: &[u8],
        frames: &mut Vec<RawSseFrame>,
    ) -> Result<(), SseParseError> {
        let mut line = std::str::from_utf8(bytes).map_err(|_| SseParseError::InvalidUtf8)?;
        if !self.saw_first_line {
            self.saw_first_line = true;
            line = line.strip_prefix('\u{feff}').unwrap_or(line);
        }

        if line.is_empty() {
            if let Some(frame) = self.dispatch_frame() {
                frames.push(frame);
            }
            return Ok(());
        }

        // Comment / keep-alive line (": ...").
        if line.starts_with(':') {
            return Ok(());
        }

        let (field, raw_value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line, ""),
        };

        match field {
            "event" => {
                let prev_len = self.event_type.as_ref().map_or(0, String::len);
                let delta = raw_value.len().saturating_sub(prev_len);
                self.check_capacity(delta)?;
                self.event_type = Some(raw_value.to_owned());
            }
            "data" => {
                let sep = usize::from(self.has_data);
                self.check_capacity(raw_value.len() + sep)?;
                if self.has_data {
                    self.data_buf.push('\n');
                }
                self.data_buf.push_str(raw_value);
                self.has_data = true;
            }
            "id" => {
                if !raw_value.contains('\0') {
                    if raw_value.is_empty() {
                        self.last_event_id = None;
                        self.frame_id = None;
                    } else {
                        let prev_len = self.frame_id.as_ref().map_or(0, String::len);
                        let delta = raw_value.len().saturating_sub(prev_len);
                        self.check_capacity(delta)?;
                        self.last_event_id = Some(raw_value.to_owned());
                        self.frame_id = Some(raw_value.to_owned());
                    }
                }
            }
            "retry" => {
                if !raw_value.is_empty()
                    && raw_value.bytes().all(|b| b.is_ascii_digit())
                    && let Ok(ms) = raw_value.parse::<u64>()
                {
                    self.retry_delay = Some(Duration::from_millis(ms));
                }
            }
            _ => {}
        }

        Ok(())
    }

    fn dispatch_frame(&mut self) -> Option<RawSseFrame> {
        let event_type = self.event_type.take();
        let frame_id = self.frame_id.take();
        if !self.has_data {
            return None;
        }
        self.has_data = false;
        let data = std::mem::take(&mut self.data_buf);
        Some(RawSseFrame {
            event: event_type.unwrap_or_else(|| "message".to_owned()),
            id: frame_id,
            data,
        })
    }
}
