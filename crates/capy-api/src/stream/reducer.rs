//! Pure, synchronous transcript and lifecycle reducer for Capy SSE streams.

use std::collections::{BTreeMap, HashSet};

use crate::models::message::{Message, MessageSource};
use crate::models::thread::ThreadStatus;
use crate::stream::events::{
    RunPhase, StreamErrorFrame, StreamEvent, StreamFrame, SubagentStatusFrame, TurnOutcome,
    TurnPhase,
};

/// In-flight assistant reply preview accumulated from `assistant` fragments by `callId`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssistantPreview {
    pub call_id: String,
    pub text: String,
}

/// In-flight tool call preview created from a `tool_call` frame by `callId`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCallPreview {
    pub call_id: String,
    pub name: String,
    pub text: String,
}

/// Pure, synchronous state machine reducing Capy SSE events into committed
/// messages, active previews, thread/run/turn state, and subagent snapshots.
///
/// Designed with zero async or I/O dependencies so both CLI renderers and the
/// TUI event loop can drive it deterministically.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TranscriptReducer {
    messages: Vec<Message>,
    seen_sse_ids: HashSet<String>,
    seen_message_ids: HashSet<String>,
    assistant_previews: Vec<AssistantPreview>,
    tool_call_previews: Vec<ToolCallPreview>,
    thread_status: Option<ThreadStatus>,
    in_run: bool,
    in_turn: bool,
    subagents: BTreeMap<String, SubagentStatusFrame>,
    last_event_id: Option<String>,
    done: bool,
    last_error: Option<StreamErrorFrame>,
}

impl TranscriptReducer {
    /// Creates an empty reducer with no prior transcript history.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a reducer seeded with committed history (e.g. from `GET /messages`),
    /// registering each message's `id` so overlapping stream replays deduplicate cleanly.
    pub fn with_messages(messages: Vec<Message>) -> Self {
        let mut seen_message_ids = HashSet::with_capacity(messages.len());
        for message in &messages {
            seen_message_ids.insert(message.id.clone());
        }
        Self {
            messages,
            seen_message_ids,
            ..Self::default()
        }
    }

    /// Prepends an older page of committed messages before existing history,
    /// deduplicating against previously seen message IDs and preserving order.
    ///
    /// Returns the number of newly prepended messages.
    pub fn prepend_messages(&mut self, older: Vec<Message>) -> usize {
        let mut fresh = Vec::with_capacity(older.len());
        for message in older {
            if self.seen_message_ids.insert(message.id.clone()) {
                fresh.push(message);
            }
        }
        let added = fresh.len();
        if added > 0 {
            self.messages.splice(0..0, fresh);
        }
        added
    }

    /// Applies a [`StreamFrame`] (passing both its SSE `id:` and decoded [`StreamEvent`]).
    pub fn apply_frame(&mut self, frame: &StreamFrame) {
        self.apply(frame.id(), &frame.event);
    }

    /// Applies one decoded [`StreamEvent`] with its optional SSE `id:` cursor.
    pub fn apply(&mut self, sse_id: Option<&str>, event: &StreamEvent) {
        if let Some(id) = sse_id.filter(|id| !id.is_empty()) {
            self.last_event_id = Some(id.to_owned());
        }

        match event {
            StreamEvent::Status(frame) => {
                self.thread_status = Some(frame.status.clone());
            }
            StreamEvent::SubagentStatus(frame) => {
                self.subagents
                    .insert(frame.subagent_id.clone(), frame.clone());
            }
            StreamEvent::Run(frame) => match frame.phase {
                RunPhase::Start => {
                    self.in_run = true;
                }
                RunPhase::End => {
                    self.in_run = false;
                    self.in_turn = false;
                    self.clear_previews();
                }
                RunPhase::Unknown(_) => {}
            },
            StreamEvent::Turn(frame) => match frame.phase {
                TurnPhase::Start => {
                    self.in_turn = true;
                }
                TurnPhase::End => {
                    self.in_turn = false;
                    if matches!(
                        frame.outcome,
                        Some(TurnOutcome::Dropped | TurnOutcome::Aborted)
                    ) {
                        self.clear_previews();
                    }
                }
                TurnPhase::Unknown(_) => {}
            },
            StreamEvent::Assistant(frame) => {
                if let Some(existing) = self
                    .assistant_previews
                    .iter_mut()
                    .find(|p| p.call_id == frame.call_id)
                {
                    existing.text.push_str(&frame.text);
                } else {
                    self.assistant_previews.push(AssistantPreview {
                        call_id: frame.call_id.clone(),
                        text: frame.text.clone(),
                    });
                }
            }
            StreamEvent::ToolCall(frame) => {
                if let Some(existing) = self
                    .tool_call_previews
                    .iter_mut()
                    .find(|p| p.call_id == frame.call_id)
                {
                    existing.name.clone_from(&frame.name);
                    existing.text.clone_from(&frame.text);
                } else {
                    self.tool_call_previews.push(ToolCallPreview {
                        call_id: frame.call_id.clone(),
                        name: frame.name.clone(),
                        text: frame.text.clone(),
                    });
                }
            }
            StreamEvent::Transcript(message) => {
                self.settle_previews_for(message);
                self.commit_message(sse_id, message);
            }
            StreamEvent::Done => {
                self.done = true;
                self.in_run = false;
                self.in_turn = false;
            }
            StreamEvent::Error(err) => {
                self.last_error = Some(err.clone());
                self.in_run = false;
                self.in_turn = false;
            }
            StreamEvent::Heartbeat | StreamEvent::Unknown { .. } => {}
        }
    }

    /// Returns committed transcript entries in order, deduplicated across replays.
    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    /// Returns the most recent committed assistant message, if any.
    pub fn last_assistant_message(&self) -> Option<&Message> {
        self.messages
            .iter()
            .rev()
            .find(|m| m.source == MessageSource::Assistant)
    }

    /// Returns active in-flight assistant previews in arrival order.
    pub fn assistant_previews(&self) -> &[AssistantPreview] {
        &self.assistant_previews
    }

    /// Looks up an active in-flight assistant preview by `callId`.
    pub fn assistant_preview(&self, call_id: &str) -> Option<&AssistantPreview> {
        self.assistant_previews
            .iter()
            .find(|p| p.call_id == call_id)
    }

    /// Returns active in-flight tool call previews in arrival order.
    pub fn tool_call_previews(&self) -> &[ToolCallPreview] {
        &self.tool_call_previews
    }

    /// Looks up an active in-flight tool call preview by `callId`.
    pub fn tool_call_preview(&self, call_id: &str) -> Option<&ToolCallPreview> {
        self.tool_call_previews
            .iter()
            .find(|p| p.call_id == call_id)
    }

    /// Returns the latest thread status reported by `status` frames.
    pub fn thread_status(&self) -> Option<&ThreadStatus> {
        self.thread_status.as_ref()
    }

    /// Returns `true` while inside an active `run` boundary.
    pub fn in_run(&self) -> bool {
        self.in_run
    }

    /// Returns `true` while inside an active `turn` boundary.
    pub fn in_turn(&self) -> bool {
        self.in_turn
    }

    /// Returns the latest subagent lifecycle snapshots keyed by `subagentId`.
    pub fn subagents(&self) -> &BTreeMap<String, SubagentStatusFrame> {
        &self.subagents
    }

    /// Returns the last SSE `id:` cursor observed by this reducer.
    pub fn last_event_id(&self) -> Option<&str> {
        self.last_event_id.as_deref()
    }

    /// Returns `true` once a terminal `done` frame has been observed.
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Returns the terminal `error` frame if the stream reported one.
    pub fn last_error(&self) -> Option<&StreamErrorFrame> {
        self.last_error.as_ref()
    }

    fn clear_previews(&mut self) {
        self.assistant_previews.clear();
        self.tool_call_previews.clear();
    }

    fn settle_previews_for(&mut self, message: &Message) {
        match message.source {
            MessageSource::Assistant => {
                if let Some(call_id) = message.call_id.as_deref() {
                    self.assistant_previews.retain(|p| p.call_id != call_id);
                }
            }
            MessageSource::Tool => {
                let extra_call_id = message.call_id.as_deref();
                self.tool_call_previews.retain(|p| {
                    p.call_id != message.id && extra_call_id.is_none_or(|cid| p.call_id != cid)
                });
            }
            MessageSource::User | MessageSource::Unknown(_) => {}
        }
    }

    fn commit_message(&mut self, sse_id: Option<&str>, message: &Message) {
        let non_empty_sse_id = sse_id.filter(|id| !id.is_empty());
        let dup_sse = non_empty_sse_id.is_some_and(|id| self.seen_sse_ids.contains(id));
        let dup_msg = self.seen_message_ids.contains(&message.id);

        if let Some(id) = non_empty_sse_id {
            self.seen_sse_ids.insert(id.to_owned());
        }
        self.seen_message_ids.insert(message.id.clone());

        if dup_sse || dup_msg {
            return;
        }
        self.messages.push(message.clone());
    }
}
