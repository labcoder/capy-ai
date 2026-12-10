//! Server-Sent Events (SSE) parser, typed frames, transcript reducer, and resume engine.

pub mod connection;
pub mod events;
pub mod parser;
pub mod reducer;

pub use connection::{DEFAULT_MAX_STREAM_RECONNECTS, EventStream, RunCompletion, StreamOptions};
pub use events::{
    AssistantFrame, RawSseFrame, RunFrame, RunPhase, StreamErrorCode, StreamErrorFrame,
    StreamEvent, StreamFrame, SubagentStatusFrame, ThreadStatusFrame, ToolCallFrame, TurnFrame,
    TurnOutcome, TurnPhase,
};
pub use parser::{DEFAULT_MAX_BUFFER_BYTES, DEFAULT_RETRY_DELAY, SseParseError, SseParser};
pub use reducer::{AssistantPreview, ToolCallPreview, TranscriptReducer};
