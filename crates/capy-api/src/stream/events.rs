//! Typed raw SSE frames and decoded Capy stream events.

use serde::{Deserialize, Serialize};

use crate::error::{ApiError, preview_body};
use crate::models::message::Message;
use crate::models::subagent::SubagentStatus;
use crate::models::thread::ThreadStatus;

/// Raw Server-Sent Event frame as delivered on the wire.
///
/// Serializes as `{ "event": ..., "id"?: ..., "data": ... }` for CLI `--json` NDJSON output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawSseFrame {
    /// SSE `event:` name (defaults to `"message"` when omitted).
    pub event: String,
    /// SSE `id:` cursor present on this frame, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Joined `data:` payload lines.
    pub data: String,
}

impl RawSseFrame {
    /// Decodes this raw SSE frame into a typed [`StreamEvent`].
    ///
    /// Unknown event names and extra JSON fields never fail: unrecognized events
    /// return [`StreamEvent::Unknown`].
    pub fn decode(&self) -> Result<StreamEvent, ApiError> {
        match self.event.as_str() {
            "status" => self.decode_status(),
            "subagent" | "task" => {
                let frame: SubagentStatusFrame = self.decode_json()?;
                Ok(StreamEvent::SubagentStatus(frame))
            }
            "transcript" => {
                let message: Message = self.decode_json()?;
                Ok(StreamEvent::Transcript(Box::new(message)))
            }
            "run" => Ok(StreamEvent::Run(self.decode_json()?)),
            "turn" => Ok(StreamEvent::Turn(self.decode_json()?)),
            "assistant" => Ok(StreamEvent::Assistant(self.decode_json()?)),
            "tool_call" => Ok(StreamEvent::ToolCall(self.decode_json()?)),
            "heartbeat" => Ok(StreamEvent::Heartbeat),
            "done" => Ok(StreamEvent::Done),
            "error" => Ok(StreamEvent::Error(self.decode_json()?)),
            _ => Ok(StreamEvent::Unknown {
                event: self.event.clone(),
                data: self.data.clone(),
            }),
        }
    }

    fn decode_status(&self) -> Result<StreamEvent, ApiError> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum StatusPayload {
            Thread(ThreadStatusFrame),
            Subagent(SubagentStatusFrame),
        }

        match self.decode_json::<StatusPayload>()? {
            StatusPayload::Thread(frame) => Ok(StreamEvent::Status(frame)),
            StatusPayload::Subagent(frame) => Ok(StreamEvent::SubagentStatus(frame)),
        }
    }

    fn decode_json<T: serde::de::DeserializeOwned>(&self) -> Result<T, ApiError> {
        serde_json::from_str(&self.data).map_err(|source| ApiError::Decode {
            status: 200,
            source,
            body_preview: preview_body(&self.data),
        })
    }
}

/// Pair of raw SSE frame and its decoded [`StreamEvent`] yielded by [`crate::stream::EventStream`].
#[derive(Debug, Clone, PartialEq)]
pub struct StreamFrame {
    /// Original raw SSE frame (preserving `event`, optional `id`, and `data`).
    pub raw: RawSseFrame,
    /// Decoded typed event.
    pub event: StreamEvent,
}

impl StreamFrame {
    /// Returns the SSE `id:` cursor on this frame, when present.
    pub fn id(&self) -> Option<&str> {
        self.raw.id.as_deref()
    }

    /// Returns the raw SSE `event:` name.
    pub fn event_name(&self) -> &str {
        &self.raw.event
    }
}

/// Thread status frame (`event: status` on thread streams).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadStatusFrame {
    pub thread_id: String,
    pub status: ThreadStatus,
}

/// Subagent status frame (`event: subagent` on thread streams, `event: status` on subagent streams,
/// and legacy `event: task` frames via `taskId`/`taskPath` aliases).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentStatusFrame {
    #[serde(alias = "taskId")]
    pub subagent_id: String,
    #[serde(alias = "taskPath")]
    pub subagent_path: String,
    pub status: SubagentStatus,
    #[serde(default)]
    pub archived: bool,
}

/// Lifecycle phase of an agent run (`event: run`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunPhase {
    Start,
    End,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Run boundary frame (`event: run`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunFrame {
    pub phase: RunPhase,
}

/// Lifecycle phase of a single model turn (`event: turn`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnPhase {
    Start,
    End,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Outcome carried on a `turn` end frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnOutcome {
    Settled,
    Aborted,
    Dropped,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Model generation turn frame (`event: turn`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnFrame {
    pub phase: TurnPhase,
    #[serde(default)]
    pub outcome: Option<TurnOutcome>,
}

/// Live assistant reply fragment (`event: assistant`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantFrame {
    pub call_id: String,
    pub text: String,
}

/// Live tool call preview (`event: tool_call`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallFrame {
    pub call_id: String,
    pub name: String,
    pub text: String,
}

/// Error code carried by an in-stream `event: error` frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamErrorCode {
    Unauthorized,
    Forbidden,
    StreamUnavailable,
    Internal,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Terminal server error frame (`event: error`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamErrorFrame {
    pub code: StreamErrorCode,
    #[serde(default)]
    pub message: String,
}

impl StreamErrorFrame {
    /// Converts a terminal in-stream error frame into a typed [`ApiError`].
    pub fn into_api_error(self) -> ApiError {
        match self.code {
            StreamErrorCode::Unauthorized => ApiError::Unauthorized,
            StreamErrorCode::Forbidden => ApiError::Forbidden {
                tag: "capy/Forbidden".to_owned(),
                message: self.message,
            },
            StreamErrorCode::StreamUnavailable => ApiError::ServerError {
                status: 503,
                tag: Some("capy/StreamUnavailable".to_owned()),
                message: self.message,
            },
            StreamErrorCode::Internal | StreamErrorCode::Unknown(_) => ApiError::Stream {
                message: self.message,
            },
        }
    }
}

/// Decoded Capy SSE stream event matching the `OpenAPI` `StreamEvent` union.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    /// Thread status update (`event: status` on thread streams).
    Status(ThreadStatusFrame),
    /// Subagent lifecycle update (`event: subagent`, legacy `event: task`, or `event: status` on subagent streams).
    SubagentStatus(SubagentStatusFrame),
    /// Committed transcript entry (`event: transcript`).
    Transcript(Box<Message>),
    /// Agent run start/end boundary (`event: run`).
    Run(RunFrame),
    /// Single model turn start/end boundary (`event: turn`).
    Turn(TurnFrame),
    /// Live assistant reply fragment (`event: assistant`).
    Assistant(AssistantFrame),
    /// Live tool call preview (`event: tool_call`).
    ToolCall(ToolCallFrame),
    /// Periodic keep-alive frame (`event: heartbeat`).
    Heartbeat,
    /// Terminal completion frame (`event: done`).
    Done,
    /// Terminal error frame (`event: error`).
    Error(StreamErrorFrame),
    /// Forward-compatible fallback for unrecognized SSE event names.
    Unknown {
        /// Unrecognized SSE `event:` name.
        event: String,
        /// Unparsed `data:` payload.
        data: String,
    },
}
