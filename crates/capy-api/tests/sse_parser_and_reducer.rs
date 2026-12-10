use std::time::Duration;

use capy_api::models::{Message, MessageSource, SubagentStatus, ThreadStatus};
use capy_api::stream::{
    AssistantFrame, RawSseFrame, RunFrame, RunPhase, SseParseError, SseParser, StreamErrorCode,
    StreamEvent, SubagentStatusFrame, ThreadStatusFrame, ToolCallFrame, TranscriptReducer,
    TurnFrame, TurnOutcome, TurnPhase,
};

fn sample_message(id: &str, source: MessageSource, text: &str, call_id: Option<&str>) -> Message {
    Message {
        id: id.to_owned(),
        source,
        tool: None,
        feedback_request: None,
        calls: Vec::new(),
        text: text.to_owned(),
        author_name: None,
        sender: None,
        client_key: None,
        edit_of: None,
        model: None,
        model_default: None,
        call_id: call_id.map(ToOwned::to_owned),
        attachments: Vec::new(),
        references: Vec::new(),
        created_at: "2026-12-10T05:00:00Z".to_owned(),
    }
}

#[test]
fn parser_handles_mid_utf8_mid_line_crlf_bom_comments_retry_id_and_multiline_data() {
    let mut parser = SseParser::new();

    // Feed a realistic stream split into adversarial 1-3 byte chunks, including:
    // - UTF-8 BOM split across chunks
    // - CRLF split across chunks
    // - 4-byte UTF-8 emoji (🦀) and 3-byte CJK (日本語) split mid-codepoint
    // - comment/heartbeat lines (: ...)
    // - standalone retry: 1500 block (and invalid retry ignored)
    // - multi-line data: joined with '\n'
    // - id: cursor persisted across subsequent frames without id:
    let payload = concat!(
        "\u{feff}",
        ": keep-alive comment\r\n",
        "\r\n",
        "retry: 1500\r\n",
        "retry: not-a-number\r\n",
        "\r\n",
        "id: 01J_EVT_001\r\n",
        "event: assistant\r\n",
        "data: {\"callId\":\"c1\",\r\n",
        "data: \"text\":\"Rust 🦀 日本語\"}\r\n",
        "\r\n",
        "event: future_metric\n",
        "data: line 1\n",
        "data: line 2\n",
        "\n",
        "event: heartbeat\n",
        "data: {}\n",
        "\n",
    );

    let bytes = payload.as_bytes();
    let mut frames = Vec::new();
    let mut i = 0;
    let step_pattern = [1, 2, 1, 3, 2, 1];
    let mut pat = 0;
    while i < bytes.len() {
        let step = step_pattern[pat % step_pattern.len()];
        pat += 1;
        let end = (i + step).min(bytes.len());
        frames.extend(parser.push(&bytes[i..end]).expect("valid SSE chunks"));
        i = end;
    }

    assert_eq!(parser.retry_delay(), Some(Duration::from_millis(1500)));
    assert_eq!(parser.last_event_id(), Some("01J_EVT_001"));
    assert_eq!(frames.len(), 3);

    assert_eq!(frames[0].event, "assistant");
    assert_eq!(frames[0].id.as_deref(), Some("01J_EVT_001"));
    assert_eq!(
        frames[0].decode().expect("decode assistant"),
        StreamEvent::Assistant(AssistantFrame {
            call_id: "c1".to_owned(),
            text: "Rust 🦀 日本語".to_owned(),
        })
    );

    // Subsequent frame without id: keeps id == None on RawSseFrame while parser keeps cursor.
    assert_eq!(frames[1].event, "future_metric");
    assert_eq!(frames[1].id, None);
    assert_eq!(frames[1].data, "line 1\nline 2");
    assert_eq!(
        frames[1].decode().expect("unknown event never fails"),
        StreamEvent::Unknown {
            event: "future_metric".to_owned(),
            data: "line 1\nline 2".to_owned(),
        }
    );

    // Verify RawSseFrame serializes NDJSON shape {event, id?, data} omitting absent id.
    let ndjson_without_id = serde_json::to_value(&frames[1]).expect("serialize raw frame");
    assert!(ndjson_without_id.get("id").is_none());
    assert_eq!(ndjson_without_id["event"], "future_metric");

    assert_eq!(
        frames[2].decode().expect("decode heartbeat"),
        StreamEvent::Heartbeat
    );
}

#[test]
fn parser_enforces_bounded_buffer_limit_and_handles_extra_json_fields() {
    let mut parser = SseParser::with_max_buffer_bytes(64);

    // Multiple small frames in one chunk stay under the per-frame 64-byte limit.
    let three_small =
        b"event: done\ndata: {}\n\nevent: done\ndata: {}\n\nevent: done\ndata: {}\n\n";
    let parsed = parser.push(three_small).expect("small frames fit");
    assert_eq!(parsed.len(), 3);

    // Unterminated line exceeding 64 bytes fails immediately with BufferExceeded.
    let err = parser.push(&[b'a'; 65]).unwrap_err();
    assert_eq!(err, SseParseError::BufferExceeded { limit: 64 });

    // Extra fields on known Capy frames are ignored leniently.
    let frame = RawSseFrame {
        event: "status".to_owned(),
        id: None,
        data: r#"{"threadId":"jam_1","status":"working","extraServerField":true}"#.to_owned(),
    };
    assert_eq!(
        frame.decode().expect("lenient decode"),
        StreamEvent::Status(ThreadStatusFrame {
            thread_id: "jam_1".to_owned(),
            status: ThreadStatus::Working,
        })
    );

    // Legacy task frame aliases normalize into SubagentStatusFrame.
    let legacy_task = RawSseFrame {
        event: "task".to_owned(),
        id: None,
        data: r#"{"taskId":"sub_1","taskPath":"1.2","status":"done","archived":false,"future":1}"#
            .to_owned(),
    };
    assert_eq!(
        legacy_task.decode().expect("decode legacy task"),
        StreamEvent::SubagentStatus(SubagentStatusFrame {
            subagent_id: "sub_1".to_owned(),
            subagent_path: "1.2".to_owned(),
            status: SubagentStatus::Done,
            archived: false,
        })
    );
}

#[test]
fn reducer_replaces_tool_preview_when_committed_row_arrives() {
    let seeded = sample_message("msg_0", MessageSource::User, "Run tests", None);
    let mut reducer = TranscriptReducer::with_messages(vec![seeded]);

    reducer.apply(
        None,
        &StreamEvent::Status(ThreadStatusFrame {
            thread_id: "jam_1".to_owned(),
            status: ThreadStatus::Working,
        }),
    );
    reducer.apply(
        None,
        &StreamEvent::Run(RunFrame {
            phase: RunPhase::Start,
        }),
    );
    reducer.apply(
        None,
        &StreamEvent::Turn(TurnFrame {
            phase: TurnPhase::Start,
            outcome: None,
        }),
    );

    reducer.apply(
        None,
        &StreamEvent::ToolCall(ToolCallFrame {
            call_id: "toolu_01A".to_owned(),
            name: "bash".to_owned(),
            text: "Running tests".to_owned(),
        }),
    );
    assert_eq!(reducer.tool_call_previews().len(), 1);
    assert!(reducer.in_run());
    assert!(reducer.in_turn());

    // Turn ends settled BEFORE transcript commits -> preview stays visible until commit.
    reducer.apply(
        None,
        &StreamEvent::Turn(TurnFrame {
            phase: TurnPhase::End,
            outcome: Some(TurnOutcome::Settled),
        }),
    );
    assert_eq!(reducer.tool_call_previews().len(), 1);
    assert!(!reducer.in_turn());

    // Committed tool transcript has SSE id: 01J_TOOL_EVT and data.id == toolu_01A.
    let mut committed_tool =
        sample_message("toolu_01A", MessageSource::Tool, "Running tests", None);
    committed_tool.tool = Some("bash".to_owned());
    reducer.apply(
        Some("01J_TOOL_EVT"),
        &StreamEvent::Transcript(Box::new(committed_tool)),
    );
    assert_eq!(reducer.tool_call_previews(), []);
    assert_eq!(reducer.messages().len(), 2);
    assert_eq!(reducer.last_event_id(), Some("01J_TOOL_EVT"));
}

#[test]
fn reducer_replaces_assistant_chunks_when_committed_row_arrives() {
    let mut reducer = TranscriptReducer::new();
    reducer.apply(
        None,
        &StreamEvent::Turn(TurnFrame {
            phase: TurnPhase::Start,
            outcome: None,
        }),
    );
    reducer.apply(
        None,
        &StreamEvent::Assistant(AssistantFrame {
            call_id: "call_asst_1".to_owned(),
            text: "Tests pass. ".to_owned(),
        }),
    );
    reducer.apply(
        None,
        &StreamEvent::Assistant(AssistantFrame {
            call_id: "call_asst_1".to_owned(),
            text: "PR is up.".to_owned(),
        }),
    );
    assert_eq!(
        reducer.assistant_preview("call_asst_1").unwrap().text,
        "Tests pass. PR is up."
    );

    // Settled turn keeps preview until committed assistant row arrives.
    reducer.apply(
        None,
        &StreamEvent::Turn(TurnFrame {
            phase: TurnPhase::End,
            outcome: Some(TurnOutcome::Settled),
        }),
    );
    assert_eq!(reducer.assistant_previews().len(), 1);

    let committed_asst = sample_message(
        "01J_ASST_MSG",
        MessageSource::Assistant,
        "Tests pass. PR is up.",
        Some("call_asst_1"),
    );
    reducer.apply(
        Some("01J_ASST_EVT"),
        &StreamEvent::Transcript(Box::new(committed_asst)),
    );
    assert_eq!(reducer.assistant_previews(), []);
    assert_eq!(reducer.messages().len(), 1);
    assert_eq!(
        reducer.last_assistant_message().unwrap().text,
        "Tests pass. PR is up."
    );
}

#[test]
fn reducer_deduplicates_replays_and_tracks_subagent_snapshots() {
    let seeded = sample_message("msg_seeded", MessageSource::User, "hi", None);
    let mut reducer = TranscriptReducer::with_messages(vec![seeded.clone()]);

    let first = sample_message("msg_1", MessageSource::Assistant, "hello", None);
    reducer.apply(
        Some("01J_SSE_1"),
        &StreamEvent::Transcript(Box::new(first.clone())),
    );
    assert_eq!(reducer.messages().len(), 2);

    // Duplicate SSE id (even with a different message id) is skipped.
    reducer.apply(
        Some("01J_SSE_1"),
        &StreamEvent::Transcript(Box::new(sample_message(
            "msg_other",
            MessageSource::Assistant,
            "duplicate sse",
            None,
        ))),
    );
    // Duplicate committed message id (seeded or previously streamed) is skipped.
    reducer.apply(Some("01J_SSE_2"), &StreamEvent::Transcript(Box::new(first)));
    reducer.apply(
        Some("01J_SSE_3"),
        &StreamEvent::Transcript(Box::new(seeded)),
    );
    assert_eq!(reducer.messages().len(), 2);

    // Parent stream subagent lifecycle snapshots upsert in place.
    reducer.apply(
        None,
        &StreamEvent::SubagentStatus(SubagentStatusFrame {
            subagent_id: "sub_1".to_owned(),
            subagent_path: "1".to_owned(),
            status: SubagentStatus::Working,
            archived: false,
        }),
    );
    reducer.apply(
        None,
        &StreamEvent::SubagentStatus(SubagentStatusFrame {
            subagent_id: "sub_1".to_owned(),
            subagent_path: "1".to_owned(),
            status: SubagentStatus::Done,
            archived: false,
        }),
    );
    assert_eq!(reducer.subagents().len(), 1);
    assert_eq!(reducer.subagents()["sub_1"].status, SubagentStatus::Done);
}

#[test]
fn reducer_clears_unsettled_previews_on_dropped_aborted_turn_and_run_end() {
    let mut reducer = TranscriptReducer::new();

    reducer.apply(
        None,
        &StreamEvent::Run(RunFrame {
            phase: RunPhase::Start,
        }),
    );
    reducer.apply(
        None,
        &StreamEvent::Assistant(AssistantFrame {
            call_id: "c_drop".to_owned(),
            text: "partial...".to_owned(),
        }),
    );
    reducer.apply(
        None,
        &StreamEvent::ToolCall(ToolCallFrame {
            call_id: "t_drop".to_owned(),
            name: "read".to_owned(),
            text: "Reading".to_owned(),
        }),
    );
    assert_eq!(reducer.assistant_previews().len(), 1);
    assert_eq!(reducer.tool_call_previews().len(), 1);

    // Dropped turn discards unsettled previews.
    reducer.apply(
        None,
        &StreamEvent::Turn(TurnFrame {
            phase: TurnPhase::End,
            outcome: Some(TurnOutcome::Dropped),
        }),
    );
    assert_eq!(reducer.assistant_previews(), []);
    assert_eq!(reducer.tool_call_previews(), []);

    // Aborted turn discards unsettled previews.
    reducer.apply(
        None,
        &StreamEvent::Assistant(AssistantFrame {
            call_id: "c_abort".to_owned(),
            text: "interrupted".to_owned(),
        }),
    );
    reducer.apply(
        None,
        &StreamEvent::Turn(TurnFrame {
            phase: TurnPhase::End,
            outcome: Some(TurnOutcome::Aborted),
        }),
    );
    assert_eq!(reducer.assistant_previews(), []);

    // Run end also discards any lingering unsettled previews.
    reducer.apply(
        None,
        &StreamEvent::Assistant(AssistantFrame {
            call_id: "c_linger".to_owned(),
            text: "never committed".to_owned(),
        }),
    );
    reducer.apply(
        None,
        &StreamEvent::Run(RunFrame {
            phase: RunPhase::End,
        }),
    );
    assert_eq!(reducer.assistant_previews(), []);
    assert!(!reducer.in_run());

    // Terminal error frame records last_error cleanly.
    let err_raw = RawSseFrame {
        event: "error".to_owned(),
        id: None,
        data: r#"{"code":"unauthorized","message":"key revoked"}"#.to_owned(),
    };
    let err_event = err_raw.decode().expect("decode error");
    reducer.apply(None, &err_event);
    assert_eq!(
        reducer.last_error().unwrap().code,
        StreamErrorCode::Unauthorized
    );
}
