//! Offline, deterministic tests for `capy attach` TUI contracts.

use std::process::{Command, Stdio};
use std::time::Duration;

use capy_ai::term::osc8::LinkSpan;
use capy_ai::term::{ColorSupport, OscPolicy};
use capy_ai::tui::images::{
    ImageCache, ImageConfig, ImageMode, ImageProtocol, ImageStatus, MAX_IMAGE_BYTES,
    is_supported_image_attachment, select_image_protocol,
};
use capy_ai::tui::keymap::{Focus, KeyAction, map_key};
use capy_ai::tui::motion::{MotionController, MotionRegions, STREAM_RAIL_INTERVAL};
use capy_ai::tui::osc_backend::Osc8Backend;
use capy_ai::tui::state::{
    AskReplyState, AttachAction, AttachChipStatus, AttachEffect, AttachState, ModalKind, reduce,
};
use capy_ai::tui::theme::Theme;
use capy_ai::tui::widgets;
use capy_api::models::{
    DeliveryMode, Message, MessageAttachment, MessageAttachmentFile, MessageFile, MessageSource,
    Subagent, SubagentStatus, Thread, ThreadAsk, ThreadAskKind, ThreadStatus, ThreadUsage,
};
use capy_api::stream::{AssistantFrame, RawSseFrame, StreamEvent, StreamFrame, ToolCallFrame};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};

fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent {
        code,
        modifiers,
        kind: KeyEventKind::Press,
        state: KeyEventState::empty(),
    }
}

fn sample_thread(ask: Option<ThreadAsk>) -> Thread {
    let needs_you = ask.is_some();
    Thread {
        id: "jam_01M9TESTTHREAD0000000001".to_owned(),
        project_id: Some("proj_1".to_owned()),
        author_id: None,
        previous_author_id: None,
        title: Some("Ship capy attach TUI".to_owned()),
        title_custom: false,
        status: ThreadStatus::Working,
        archived: false,
        last_model_id: Some("anthropic/claude-sonnet-4-6".to_owned()),
        model_default: None,
        queued_at: None,
        linear_issue: None,
        pull_request_author: None,
        usage: ThreadUsage {
            llm_credits: 3.0,
            vm_credits: 0.5,
            image_credits: 0.25,
            total_credits: 3.75,
        },
        created_at: "2026-12-10T00:00:00Z".to_owned(),
        updated_at: "2026-12-10T00:01:00Z".to_owned(),
        last_activity_at: None,
        has_unreads: false,
        mention_count: 0,
        owed: false,
        needs_you,
        ask,
        crew_needs_you: 0,
        participated: true,
        crew_mention_count: 0,
        captain: None,
        crew_count: None,
        member: true,
        subscribed: true,
        personal: false,
        visibility: None,
    }
}

fn sample_subagent(id: &str, path: &str, title: &str, status: SubagentStatus) -> Subagent {
    Subagent {
        id: id.to_owned(),
        thread_id: "jam_01M9TESTTHREAD0000000001".to_owned(),
        parent_id: "jam_01M9TESTTHREAD0000000001".to_owned(),
        subagent_path: path.to_owned(),
        task_path: path.to_owned(),
        project_id: Some("proj_1".to_owned()),
        title: Some(title.to_owned()),
        status,
        archived: false,
        usage: ThreadUsage {
            llm_credits: 0.42,
            vm_credits: 0.0,
            image_credits: 0.0,
            total_credits: 0.42,
        },
        created_at: "2026-12-10T00:00:00Z".to_owned(),
        updated_at: "2026-12-10T00:01:00Z".to_owned(),
        last_activity_at: None,
    }
}

fn sample_message(id: &str, source: MessageSource, text: &str, tool: Option<&str>) -> Message {
    Message {
        id: id.to_owned(),
        source,
        tool: tool.map(ToOwned::to_owned),
        feedback_request: None,
        calls: Vec::new(),
        text: text.to_owned(),
        author_name: None,
        sender: None,
        client_key: None,
        edit_of: None,
        model: None,
        model_default: None,
        call_id: None,
        attachments: Vec::new(),
        references: Vec::new(),
        created_at: "2026-12-10T00:00:00Z".to_owned(),
    }
}

fn buffer_to_string(buf: &Buffer) -> String {
    let mut out = String::new();
    for y in buf.area.y..buf.area.bottom() {
        for x in buf.area.x..buf.area.right() {
            if let Some(cell) = buf.cell((x, y)) {
                out.push_str(cell.symbol());
            }
        }
        out.push('\n');
    }
    out
}

#[test]
fn focus_modal_keymap_keeps_composer_typing_literal_and_avoids_terminal_collisions() {
    // Printable navigation keys and digits MUST remain literal in Composer.
    for ch in ['j', 'k', 'q', 's', 'o', '?', ':', '1', '2', '3', '4', '5'] {
        let ev = key(KeyCode::Char(ch), KeyModifiers::NONE);
        assert_eq!(
            map_key(Focus::Composer, ev, false),
            KeyAction::ComposerInput(ev),
            "char '{ch}' must stay literal in Composer"
        );
    }
    // Tab stays literal in Composer, while focusing Composer from Transcript.
    let tab = key(KeyCode::Tab, KeyModifiers::NONE);
    assert_eq!(
        map_key(Focus::Composer, tab, false),
        KeyAction::ComposerInput(tab)
    );
    assert_eq!(
        map_key(Focus::Transcript, tab, false),
        KeyAction::FocusComposer
    );

    // Emacs composer bindings Ctrl+D / Ctrl+K / Ctrl+M must NOT hijack composer shortcuts.
    for ch in ['d', 'k', 'm'] {
        let ctrl_ev = key(KeyCode::Char(ch), KeyModifiers::CONTROL);
        assert_eq!(
            map_key(Focus::Composer, ctrl_ev, false),
            KeyAction::ComposerInput(ctrl_ev),
            "Ctrl+{ch} must never trigger modal/delivery actions in Composer"
        );
    }

    // Enter sends (or confirms pending attach chip) and NEVER opens model picker.
    assert_eq!(
        map_key(
            Focus::Composer,
            key(KeyCode::Enter, KeyModifiers::NONE),
            false
        ),
        KeyAction::ComposerSubmit
    );
    assert_eq!(
        map_key(
            Focus::Composer,
            key(KeyCode::Enter, KeyModifiers::NONE),
            true
        ),
        KeyAction::ConfirmAttachChip
    );

    // Shift+Enter, Alt+Enter, and Ctrl+J all insert newlines.
    assert_eq!(
        map_key(
            Focus::Composer,
            key(KeyCode::Enter, KeyModifiers::SHIFT),
            false
        ),
        KeyAction::ComposerNewline
    );
    assert_eq!(
        map_key(
            Focus::Composer,
            key(KeyCode::Enter, KeyModifiers::ALT),
            false
        ),
        KeyAction::ComposerNewline
    );
    assert_eq!(
        map_key(
            Focus::Composer,
            key(KeyCode::Char('j'), KeyModifiers::CONTROL),
            false
        ),
        KeyAction::ComposerNewline
    );

    // Alt+D / F2 cycle delivery; Alt+M / F3 open model picker.
    assert_eq!(
        map_key(
            Focus::Composer,
            key(KeyCode::Char('d'), KeyModifiers::ALT),
            false
        ),
        KeyAction::CycleDelivery
    );
    assert_eq!(
        map_key(
            Focus::Composer,
            key(KeyCode::F(2), KeyModifiers::NONE),
            false
        ),
        KeyAction::CycleDelivery
    );
    assert_eq!(
        map_key(
            Focus::Composer,
            key(KeyCode::Char('m'), KeyModifiers::ALT),
            false
        ),
        KeyAction::OpenModelPicker
    );
    assert_eq!(
        map_key(
            Focus::Composer,
            key(KeyCode::F(3), KeyModifiers::NONE),
            false
        ),
        KeyAction::OpenModelPicker
    );

    // Key release events under Kitty REPORT_EVENT_TYPES are ignored.
    let mut release = key(KeyCode::Char('q'), KeyModifiers::NONE);
    release.kind = KeyEventKind::Release;
    assert_eq!(map_key(Focus::Transcript, release, false), KeyAction::Noop);
}

#[test]
fn reducer_cycles_delivery_opens_model_picker_and_inserts_newlines_in_composer() {
    let mut state = AttachState::new("jam_1", false, true);
    assert_eq!(state.delivery, DeliveryMode::Steer);

    // Focus composer with 'i'.
    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('i'), KeyModifiers::NONE)),
    );
    assert_eq!(state.focus, Focus::Composer);

    // Type "hello", Shift+Enter newline, "world", Alt+Enter newline, "q".
    for ch in "hello".chars() {
        reduce(
            &mut state,
            AttachAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Enter, KeyModifiers::SHIFT)),
    );
    for ch in "world".chars() {
        reduce(
            &mut state,
            AttachAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Enter, KeyModifiers::ALT)),
    );
    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('q'), KeyModifiers::NONE)),
    );

    assert!(!state.should_quit, "'q' in composer must never quit");
    assert_eq!(state.composer.lines(), &["hello", "world", "q"]);

    // Cycle delivery with Alt+D: Steer -> Interrupt -> Queue -> Steer.
    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('d'), KeyModifiers::ALT)),
    );
    assert_eq!(state.delivery, DeliveryMode::Interrupt);
    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::F(2), KeyModifiers::NONE)),
    );
    assert_eq!(state.delivery, DeliveryMode::Queue);
    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('d'), KeyModifiers::ALT)),
    );
    assert_eq!(state.delivery, DeliveryMode::Steer);

    // Alt+M opens model picker modal; Esc returns to Composer.
    let fx = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('m'), KeyModifiers::ALT)),
    );
    assert!(matches!(state.modal, Some(ModalKind::ModelPicker { .. })));
    assert_eq!(state.focus, Focus::Modal);
    assert!(fx.contains(&AttachEffect::TriggerModalMotion));

    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Esc, KeyModifiers::NONE)),
    );
    assert!(state.modal.is_none());
    assert_eq!(state.focus, Focus::Composer);
}

#[test]
fn paste_local_file_path_queues_unconfirmed_chip_without_uploading_until_confirmed() {
    let dir = std::env::temp_dir().join(format!("capy-tui-paste-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let file_path = dir.join("diagram.png");
    std::fs::write(&file_path, b"fake-png-bytes").expect("write temp file");
    let raw_paste = file_path.to_string_lossy().into_owned();

    let mut state = AttachState::new("jam_paste", false, true);

    // 1. Bracketed paste of a local file path queues an unconfirmed chip and emits ZERO effects.
    let effects = reduce(&mut state, AttachAction::Paste(raw_paste.clone()));
    assert!(effects.is_empty(), "paste must never auto-upload silently");
    assert_eq!(state.focus, Focus::Composer);
    assert_eq!(state.pending_chips.len(), 1);
    assert_eq!(state.pending_chips[0].status, AttachChipStatus::Unconfirmed);

    // 2. Pressing Esc cancels the unconfirmed chip and pastes raw text literally into composer.
    let esc_effects = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Esc, KeyModifiers::NONE)),
    );
    assert!(esc_effects.is_empty(), "Esc must not trigger upload");
    assert_eq!(state.pending_chips.len(), 0);
    assert_eq!(state.composer.lines().join("\n"), raw_paste);
    assert_eq!(state.focus, Focus::Composer);

    // 3. Clear composer, paste again, then press Enter to explicitly confirm upload.
    state.composer = ratatui_textarea::TextArea::default();
    let effects2 = reduce(&mut state, AttachAction::Paste(raw_paste));
    assert_eq!(effects2.len(), 0);
    assert_eq!(state.pending_chips.len(), 1);
    let chip_id = state.pending_chips[0].id;

    let confirm_effects = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert_eq!(
        confirm_effects,
        vec![AttachEffect::UploadFile {
            chip_id,
            path: file_path.clone(),
        }]
    );
    assert_eq!(state.pending_chips[0].status, AttachChipStatus::Uploading);

    // 4. Complete upload, then Enter submits message with uploaded MessageFile attached.
    let uploaded = MessageFile {
        file_id: "file_123".to_owned(),
        name: "diagram.png".to_owned(),
    };
    reduce(
        &mut state,
        AttachAction::ChipUploaded {
            chip_id,
            file: uploaded.clone(),
        },
    );
    let send_effects = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert!(send_effects.iter().any(|e| matches!(
        e,
        AttachEffect::SendMessage { files, delivery, .. }
            if files == &vec![uploaded.clone()] && *delivery == DeliveryMode::Steer
    )));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn conversation_ask_shows_refreshing_until_refetch_confirms_cleared() {
    let mut state = AttachState::new("jam_ask", false, true);
    let ask_thread = sample_thread(Some(ThreadAsk {
        key: "ask_1".to_owned(),
        kind: ThreadAskKind::Conversation,
        request_kind: None,
        text: Some("Approve deploy?".to_owned()),
        cause_key: None,
    }));
    reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(ask_thread),
            messages: Vec::new(),
            subagents: Vec::new(),
            before_cursor: None,
        },
    );

    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('i'), KeyModifiers::NONE)),
    );
    state.composer.insert_str("Yes, deploy now");
    let send_fx = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert!(send_fx.iter().any(|e| matches!(
        e,
        AttachEffect::SendMessage {
            was_conversation_ask: true,
            ..
        }
    )));

    let ack_fx = reduce(
        &mut state,
        AttachAction::MessageSent {
            receipt_id: "01M9SENT000000000000000001".to_owned(),
            deduped: false,
            was_conversation_ask: true,
        },
    );
    assert_eq!(state.ask_reply_state, AskReplyState::RefreshingAfterReply);
    assert!(ack_fx.contains(&AttachEffect::RefreshThread));

    // Refetch still reporting needs_you=true keeps RefreshingAfterReply intact.
    let still_waiting = sample_thread(Some(ThreadAsk {
        key: "ask_1".to_owned(),
        kind: ThreadAskKind::Conversation,
        request_kind: None,
        text: Some("Approve deploy?".to_owned()),
        cause_key: None,
    }));
    reduce(
        &mut state,
        AttachAction::ThreadRefreshed(Box::new(still_waiting)),
    );
    assert_eq!(state.ask_reply_state, AskReplyState::RefreshingAfterReply);

    // Refetch reporting needs_you=false clears RefreshingAfterReply.
    let cleared = sample_thread(None);
    reduce(&mut state, AttachAction::ThreadRefreshed(Box::new(cleared)));
    assert_eq!(state.ask_reply_state, AskReplyState::None);
}

#[test]
fn motion_controller_obeys_idle_focus_reduced_motion_and_excluded_rects() {
    let mut ctrl = MotionController::new(false);

    // 0 FPS when idle.
    assert_eq!(ctrl.next_tick(), None);

    // Streaming rail capped at <= 8 fps (>= 125ms).
    ctrl.set_streaming(true);
    let tick = ctrl.next_tick().expect("streaming tick");
    assert!(
        tick >= STREAM_RAIL_INTERVAL,
        "streaming rail must stay <= 8 fps"
    );

    // FocusLost immediately pauses all timers (0 FPS).
    ctrl.set_focused(false);
    assert_eq!(ctrl.next_tick(), None);
    ctrl.set_focused(true);
    assert!(ctrl.next_tick().is_some());

    // Reduced motion always returns None even when streaming or opening modal.
    let mut reduced = MotionController::new(true);
    reduced.set_streaming(true);
    reduced.trigger_modal_open();
    assert_eq!(reduced.next_tick(), None);

    // apply() MUST NOT mutate cells inside excluded_rects (Kitty Graphics U=1 safety).
    let area = Rect::new(0, 0, 20, 10);
    let excluded = Rect::new(4, 2, 6, 4);
    let mut buf = Buffer::empty(area);
    for y in 0..10 {
        for x in 0..20 {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_char('X');
                cell.set_style(Style::new().fg(Color::Rgb(120, 180, 240)));
            }
        }
    }
    let snapshot_excluded: Vec<_> = (excluded.y..excluded.bottom())
        .flat_map(|y| (excluded.x..excluded.right()).map(move |x| (x, y)))
        .map(|(x, y)| buf.cell((x, y)).unwrap().clone())
        .collect();

    ctrl.trigger_modal_open();
    ctrl.apply(
        Duration::from_millis(60),
        &mut buf,
        &MotionRegions {
            backdrop: Some(area),
            modal: Some(Rect::new(12, 2, 6, 4)),
            drawer: None,
            streaming_rail: Some(Rect::new(0, 0, 20, 10)),
        },
        &[excluded],
    );

    let after_excluded: Vec<_> = (excluded.y..excluded.bottom())
        .flat_map(|y| (excluded.x..excluded.right()).map(move |x| (x, y)))
        .map(|(x, y)| buf.cell((x, y)).unwrap().clone())
        .collect();
    assert_eq!(
        snapshot_excluded, after_excluded,
        "excluded_rects must remain completely untouched by tachyonfx effects"
    );
    assert_ne!(
        buf.cell((0, 0)).unwrap().fg,
        Color::Rgb(120, 180, 240),
        "non-excluded cells must still receive tachyonfx effects"
    );
}

#[test]
fn osc8_backend_keeps_buffer_cells_pure_text_and_emits_links_post_render() {
    let mut backend = Osc8Backend::new(TestBackend::new(40, 4), OscPolicy::enabled());
    let link = LinkSpan::new(2, 1, 15, "https://capy.ai/thread/jam_1").expect("valid link");
    backend.set_links(vec![link]);

    let mut terminal = Terminal::new(backend).expect("terminal");
    terminal
        .draw(|frame| {
            frame.render_widget(
                ratatui::widgets::Paragraph::new("  Open in capy.ai"),
                Rect::new(0, 1, 40, 1),
            );
        })
        .expect("draw");

    // Buffer cells must never contain raw OSC 8 escape sequences.
    let rendered = buffer_to_string(terminal.backend().inner().buffer());
    assert!(!rendered.contains("\x1b]8;"));

    let mut wire = Vec::new();
    let buf_clone = terminal.backend().inner().buffer().clone();
    terminal
        .backend()
        .flush_links_to(&buf_clone, &mut wire)
        .expect("flush links");
    let wire_str = String::from_utf8(wire).expect("utf8");
    assert!(wire_str.contains("\x1b]8;;https://capy.ai/thread/jam_1\x1b\\"));
    assert!(wire_str.contains("\x1b]8;;\x1b\\"));

    // Disabled policy emits zero bytes.
    let disabled = Osc8Backend::new(TestBackend::new(40, 4), OscPolicy::disabled());
    let mut empty_wire = Vec::new();
    disabled
        .flush_links_to(&buf_clone, &mut empty_wire)
        .expect("disabled flush");
    assert_eq!(empty_wire.len(), 0);
}

#[test]
#[allow(clippy::too_many_lines)]
fn renders_cleanly_at_120x36_and_64x24_with_credits_streaming_rail_tools_subagents_and_asks() {
    let mut state = AttachState::new("jam_01M9TESTTHREAD0000000001", true, true);
    let mut user_msg = sample_message(
        "01M9F900000000000000000001",
        MessageSource::User,
        "Run the test suite and inspect https://capy.ai/docs",
        None,
    );
    user_msg.attachments.push(MessageAttachment {
        file: MessageAttachmentFile {
            file_id: "file_1".to_owned(),
            name: "trace.log".to_owned(),
            media_type: "text/plain".to_owned(),
            size_bytes: 2048.0,
            preview: None,
            preview_bytes: None,
            width: None,
            height: None,
            page_count: None,
            source_path: None,
            content_sha: None,
            transcript: None,
        },
        title: None,
    });
    let tool_msg = sample_message(
        "call_01",
        MessageSource::Tool,
        "14 passed in 0.4s",
        Some("bash"),
    );
    let asst_msg = sample_message(
        "01M9F900000000000000000002",
        MessageSource::Assistant,
        "## Summary\nAll **14** checks are green.",
        None,
    );

    let feedback_thread = sample_thread(Some(ThreadAsk {
        key: "ask_fb".to_owned(),
        kind: ThreadAskKind::Feedback,
        request_kind: None,
        text: Some("Review feedback submission".to_owned()),
        cause_key: None,
    }));

    reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(feedback_thread),
            messages: vec![user_msg, tool_msg, asst_msg],
            subagents: vec![
                sample_subagent("jam_sa_1", "1", "Verify parser", SubagentStatus::Working),
                sample_subagent("jam_sa_2", "2", "Check docs", SubagentStatus::Done),
            ],
            before_cursor: None,
        },
    );

    // Feed live streaming assistant preview + active tool-call preview.
    reduce(
        &mut state,
        AttachAction::StreamFrames(vec![
            StreamFrame {
                raw: RawSseFrame {
                    event: "tool_call".to_owned(),
                    id: None,
                    data: String::new(),
                },
                event: StreamEvent::ToolCall(ToolCallFrame {
                    call_id: "tc_live".to_owned(),
                    name: "cargo test".to_owned(),
                    text: "running workspace tests".to_owned(),
                }),
            },
            StreamFrame {
                raw: RawSseFrame {
                    event: "assistant".to_owned(),
                    id: None,
                    data: String::new(),
                },
                event: StreamEvent::Assistant(AssistantFrame {
                    call_id: "asst_live".to_owned(),
                    text: "Streaming live response…".to_owned(),
                }),
            },
        ]),
    );

    let theme = Theme::new(true, ColorSupport::TrueColor);
    let motion = MotionController::new(false);

    // 1. Desktop Mac split (120x36).
    let mut wide_term = Terminal::new(TestBackend::new(120, 36)).expect("wide term");
    let mut wide_regions = widgets::FrameRegions::default();
    wide_term
        .draw(|frame| {
            wide_regions = widgets::render(frame, &mut state, theme, &motion);
        })
        .expect("draw wide");
    let wide_text = buffer_to_string(wide_term.backend().buffer());
    assert!(
        wide_text.contains("3.75 credits"),
        "header must label credits, not dollars"
    );
    assert!(
        !wide_text.contains("$3.75"),
        "must never mislabel credits as dollars"
    );
    assert!(
        wide_text.contains("▍"),
        "must render streaming blockquote rail"
    );
    assert!(
        wide_text.contains("▸ bash"),
        "must render collapsed committed tool pill"
    );
    assert!(
        wide_text.contains("cargo test"),
        "must render live tool preview pill"
    );
    assert!(
        wide_text.contains("trace.log"),
        "must render attachment card"
    );
    assert!(
        wide_text.contains("Subagents (2)"),
        "must render subagents drawer"
    );
    assert!(
        wide_text.contains("Feedback Gate"),
        "must render feedback ask banner"
    );
    assert!(
        wide_text.contains("[steer]"),
        "must render composer delivery pill"
    );
    assert!(wide_regions.motion.streaming_rail.is_some());
    assert!(!wide_regions.links.is_empty(), "must register OSC 8 links");

    // 2. Narrow Rex iOS viewport (64x24) with Environment ask + nullable text.
    let env_thread = sample_thread(Some(ThreadAsk {
        key: "ask_env".to_owned(),
        kind: ThreadAskKind::Environment,
        request_kind: None,
        text: None,
        cause_key: None,
    }));
    reduce(
        &mut state,
        AttachAction::ThreadRefreshed(Box::new(env_thread)),
    );

    let mut narrow_term = Terminal::new(TestBackend::new(64, 24)).expect("narrow term");
    narrow_term
        .draw(|frame| {
            let _ = widgets::render(frame, &mut state, theme, &motion);
        })
        .expect("draw narrow");
    let narrow_text = buffer_to_string(narrow_term.backend().buffer());
    assert!(narrow_text.contains("3.75 credits"));
    assert!(narrow_text.contains("Env Gate"));
    assert!(narrow_text.contains("Subagents (2)"));
    assert!(narrow_text.contains("▍"));

    // 3. Modals render cleanly without panics at narrow size too.
    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('?'), KeyModifiers::NONE)),
    );
    narrow_term
        .draw(|frame| {
            let _ = widgets::render(frame, &mut state, theme, &motion);
        })
        .expect("draw help modal");
}

#[test]
fn subagent_focus_enforces_single_subagent_stream_budget_and_heartbeats_skip_dirty() {
    let mut state = AttachState::new("jam_budget", true, true);
    reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(sample_thread(None)),
            messages: Vec::new(),
            subagents: vec![
                sample_subagent("jam_sa_1", "1", "Worker 1", SubagentStatus::Working),
                sample_subagent("jam_sa_2", "2", "Worker 2", SubagentStatus::Working),
            ],
            before_cursor: None,
        },
    );

    // Move to subagent 1 and select -> opens only jam_sa_1 stream.
    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('j'), KeyModifiers::NONE)),
    );
    let fx1 = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert_eq!(
        fx1,
        vec![AttachEffect::FocusSubagentStream(Some(
            "jam_sa_1".to_owned()
        ))]
    );
    assert_eq!(state.focused_subagent_id.as_deref(), Some("jam_sa_1"));

    // Pressing Esc from Transcript returns to root thread and cancels subagent stream.
    let fx_back = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Esc, KeyModifiers::NONE)),
    );
    assert_eq!(fx_back, vec![AttachEffect::FocusSubagentStream(None)]);
    assert_eq!(state.focused_subagent_id, None);

    // Pure Heartbeat frames must never mark state dirty.
    state.dirty = false;
    reduce(
        &mut state,
        AttachAction::StreamFrames(vec![StreamFrame {
            raw: RawSseFrame {
                event: "heartbeat".to_owned(),
                id: None,
                data: String::new(),
            },
            event: StreamEvent::Heartbeat,
        }]),
    );
    assert!(!state.dirty, "heartbeat frames must not trigger redraws");
}

#[test]
fn non_tty_attach_exits_with_usage_code_2_without_hanging() {
    let bin = env!("CARGO_BIN_EXE_capy");
    let output = Command::new(bin)
        .args(["attach", "jam_test"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("spawn capy attach");

    assert_eq!(
        output.status.code(),
        Some(2),
        "non-TTY capy attach must exit 2; stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("TTY") || stderr.contains("interactive terminal"));
}

fn tiny_png_bytes(width: u32, height: u32) -> Vec<u8> {
    let mut img = image::RgbaImage::new(width, height);
    for y in 0..height {
        for x in 0..width {
            let px = if y < height / 2 {
                image::Rgba([250, 240, 240, 255])
            } else {
                image::Rgba([20, 40, 140, 255])
            };
            img.put_pixel(x, y, px);
        }
    }
    let dyn_img = image::DynamicImage::ImageRgba8(img);
    let mut out = std::io::Cursor::new(Vec::new());
    dyn_img
        .write_to(&mut out, image::ImageFormat::Png)
        .expect("encode png");
    out.into_inner()
}

fn sample_image_attachment(file_id: &str, name: &str, mime: &str, size: f64) -> MessageAttachment {
    MessageAttachment {
        file: MessageAttachmentFile {
            file_id: file_id.to_owned(),
            name: name.to_owned(),
            media_type: mime.to_owned(),
            size_bytes: size,
            preview: None,
            preview_bytes: None,
            width: None,
            height: None,
            page_count: None,
            source_path: None,
            content_sha: None,
            transcript: None,
        },
        title: None,
    }
}

#[test]
fn image_protocol_selection_respects_caps_no_osc_narrow_and_tmux() {
    use capy_ai::term::TerminalCaps;
    use std::collections::HashMap;

    let kitty_env = HashMap::from([("TERM", "xterm-kitty"), ("COLORTERM", "truecolor")]);
    let kitty_caps = TerminalCaps::detect_from_env(true, OscPolicy::enabled(), |k| {
        kitty_env.get(k).map(|v| (*v).to_owned())
    });
    assert!(kitty_caps.kitty_graphics);
    assert_eq!(
        select_image_protocol(ImageMode::Auto, kitty_caps, OscPolicy::enabled(), 120),
        ImageProtocol::Kitty
    );

    // Non-Kitty generic xterm-256color defaults Auto -> Halfblocks.
    let plain_env = HashMap::from([("TERM", "xterm-256color")]);
    let plain_caps = TerminalCaps::detect_from_env(true, OscPolicy::enabled(), |k| {
        plain_env.get(k).map(|v| (*v).to_owned())
    });
    assert!(!plain_caps.kitty_graphics);
    assert_eq!(
        select_image_protocol(ImageMode::Auto, plain_caps, OscPolicy::enabled(), 120),
        ImageProtocol::Halfblocks
    );

    // --no-osc forces Halfblocks even with Kitty cap or explicit Kitty mode (and keeps Off).
    assert_eq!(
        select_image_protocol(ImageMode::Auto, kitty_caps, OscPolicy::disabled(), 120),
        ImageProtocol::Halfblocks
    );
    assert_eq!(
        select_image_protocol(ImageMode::Kitty, kitty_caps, OscPolicy::disabled(), 120),
        ImageProtocol::Halfblocks
    );
    assert_eq!(
        select_image_protocol(ImageMode::Off, kitty_caps, OscPolicy::disabled(), 120),
        ImageProtocol::Off
    );

    // Explicit Halfblocks & Off.
    assert_eq!(
        select_image_protocol(ImageMode::Halfblocks, kitty_caps, OscPolicy::enabled(), 120),
        ImageProtocol::Halfblocks
    );
    assert_eq!(
        select_image_protocol(ImageMode::Off, kitty_caps, OscPolicy::enabled(), 120),
        ImageProtocol::Off
    );

    // Narrow viewport (< 60 cols) forces Halfblocks even with Kitty cap.
    assert_eq!(
        select_image_protocol(ImageMode::Auto, kitty_caps, OscPolicy::enabled(), 59),
        ImageProtocol::Halfblocks
    );
    assert_eq!(
        select_image_protocol(ImageMode::Kitty, kitty_caps, OscPolicy::enabled(), 59),
        ImageProtocol::Halfblocks
    );

    // Inside tmux: never mutates tmux, Auto stays conservative Halfblocks.
    let tmux_env = HashMap::from([("TERM", "tmux-256color"), ("KITTY_WINDOW_ID", "1")]);
    let tmux_caps = TerminalCaps::detect_from_env(true, OscPolicy::enabled(), |k| {
        tmux_env.get(k).map(|v| (*v).to_owned())
    });
    assert!(tmux_caps.is_tmux);
    assert!(!tmux_caps.kitty_graphics);
    assert_eq!(
        select_image_protocol(ImageMode::Auto, tmux_caps, OscPolicy::enabled(), 120),
        ImageProtocol::Halfblocks
    );

    // Non-TTY never emits Kitty escapes.
    assert_eq!(
        select_image_protocol(
            ImageMode::Auto,
            TerminalCaps::non_tty(),
            OscPolicy::enabled(),
            120
        ),
        ImageProtocol::Halfblocks
    );

    // CAPY_IMAGES resolution + CLI precedence.
    assert_eq!(
        ImageMode::resolve_with_env(None, |_| Some("halfblocks".to_owned())),
        ImageMode::Halfblocks
    );
    assert_eq!(
        ImageMode::resolve_with_env(Some(ImageMode::Off), |_| Some("kitty".to_owned())),
        ImageMode::Off
    );

    // Attachment recognition by MIME or filename extension.
    assert!(is_supported_image_attachment(
        &sample_image_attachment("f1", "shot.bin", "image/png", 100.0).file
    ));
    assert!(is_supported_image_attachment(
        &sample_image_attachment("f2", "photo.WEBP", "application/octet-stream", 100.0).file
    ));
    assert!(!is_supported_image_attachment(
        &sample_image_attachment("f3", "notes.png", "text/plain", 100.0).file
    ));
}

#[test]
fn image_cache_enforces_lru_eviction_10mib_cap_and_corrupt_bytes_fallback() {
    let png = tiny_png_bytes(20, 20);
    let mut cache = ImageCache::with_capacity(2);

    cache.insert_bytes("img_1", &png);
    cache.insert_bytes("img_2", &png);
    assert_eq!(cache.ready_count(), 2);

    // Touch img_1 via encode so img_2 becomes LRU, then insert img_3 -> img_2 is evicted.
    let encoded = cache.get_or_encode_sliced(
        "img_1",
        ImageProtocol::Halfblocks,
        ratatui::layout::Size::new(2, 1),
        ratatui_image::FontSize::new(10, 20),
        false,
    );
    assert!(encoded.is_some());
    cache.insert_bytes("img_3", &png);
    assert_eq!(cache.ready_count(), 2);
    assert!(matches!(cache.status("img_1"), ImageStatus::Ready { .. }));
    assert!(matches!(cache.status("img_2"), ImageStatus::Idle));
    assert!(matches!(cache.status("img_3"), ImageStatus::Ready { .. }));

    // > 10 MiB byte-cap rejection.
    let oversized = vec![0_u8; MAX_IMAGE_BYTES + 1];
    cache.insert_bytes("img_big", &oversized);
    assert_eq!(cache.status("img_big"), ImageStatus::TooLarge);

    // Corrupt bytes gracefully mark Failed instead of panicking.
    cache.insert_bytes("img_bad", b"not-a-valid-png");
    assert!(matches!(cache.status("img_bad"), ImageStatus::Failed(_)));
}

#[test]
#[allow(clippy::too_many_lines)]
fn test_backend_renders_halfblock_png_reports_excluded_rects_and_shields_from_motion_and_modals() {
    let mut state = AttachState::new("jam_img", false, true)
        .with_image_settings(ImageMode::Halfblocks, ImageConfig::for_tests());

    let mut msg = sample_message(
        "01M9IMG0001",
        MessageSource::Assistant,
        "Here is the screenshot preview:",
        None,
    );
    msg.attachments.push(sample_image_attachment(
        "file_png",
        "shot.png",
        "image/png",
        512.0,
    ));
    msg.attachments.push(sample_image_attachment(
        "file_big",
        "huge.png",
        "image/png",
        20_000_000.0,
    ));
    msg.attachments.push(sample_image_attachment(
        "file_bad",
        "broken.webp",
        "image/webp",
        64.0,
    ));

    reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(sample_thread(None)),
            messages: vec![msg],
            subagents: Vec::new(),
            before_cursor: None,
        },
    );

    let png = tiny_png_bytes(40, 20);
    state.image_cache.insert_bytes("file_png", &png);
    state.image_cache.mark_too_large("file_big");
    state
        .image_cache
        .mark_failed("file_bad", "corrupt[31m header");

    let theme = Theme::new(true, ColorSupport::TrueColor);
    let mut motion = MotionController::new(false);
    motion.set_streaming(true);
    motion.trigger_drawer_open();

    let mut term = Terminal::new(TestBackend::new(100, 32)).expect("term");
    let mut regions = widgets::FrameRegions::default();

    term.draw(|frame| {
        regions = widgets::render(frame, &mut state, theme, &motion);
        assert!(
            !regions.excluded_rects.is_empty(),
            "rendered inline image must register its Rect in excluded_rects"
        );
        let img_rect = regions.excluded_rects[0];
        let full_area = frame.area();
        let buf = frame.buffer_mut();
        let snapshot_before_motion: Vec<_> = (img_rect.y..img_rect.bottom())
            .flat_map(|y| (img_rect.x..img_rect.right()).map(move |x| (x, y)))
            .map(|(x, y)| buf.cell((x, y)).unwrap().clone())
            .collect();

        motion.apply(
            Duration::from_millis(80),
            buf,
            &MotionRegions {
                backdrop: Some(full_area),
                modal: None,
                drawer: Some(full_area),
                streaming_rail: Some(full_area),
            },
            &regions.excluded_rects,
        );

        let after_motion: Vec<_> = (img_rect.y..img_rect.bottom())
            .flat_map(|y| (img_rect.x..img_rect.right()).map(move |x| (x, y)))
            .map(|(x, y)| buf.cell((x, y)).unwrap().clone())
            .collect();
        assert_eq!(
            snapshot_before_motion, after_motion,
            "tachyonfx MotionController must never touch cells inside excluded_rects"
        );
    })
    .expect("draw");

    let rendered = buffer_to_string(term.backend().buffer());
    assert!(
        rendered.contains('▀'),
        "Halfblocks mode must render Unicode half-block cells"
    );
    assert!(rendered.contains("preview skipped (>10 MiB)"));
    assert!(rendered.contains("preview unavailable: corrupt[31m header"));

    // Opening Help modal at 120x32 without overlapping the left-aligned 22x7 thumbnail card
    // keeps the preview in excluded_rects.
    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('?'), KeyModifiers::NONE)),
    );
    let mut wide_modal_term = Terminal::new(TestBackend::new(120, 32)).expect("wide modal term");
    wide_modal_term
        .draw(|frame| {
            regions = widgets::render(frame, &mut state, theme, &motion);
        })
        .expect("draw non-overlapping modal");
    assert_eq!(regions.excluded_rects.len(), 1);

    // At 64x18, the centered Help modal overlaps the image rect and hides it cleanly.
    let mut narrow_modal_term = Terminal::new(TestBackend::new(64, 18)).expect("narrow term");
    narrow_modal_term
        .draw(|frame| {
            regions = widgets::render(frame, &mut state, theme, &motion);
        })
        .expect("draw overlapping modal");
    assert!(
        regions.excluded_rects.is_empty(),
        "overlapping modal must hide the occluded image rather than letting Clear corrupt cells"
    );
}

#[test]
fn runtime_g_toggles_image_mode_in_navigation_and_is_inert_in_composer() {
    let mut state = AttachState::new("jam_toggle", false, true);
    assert_eq!(state.image_mode, ImageMode::Auto);
    assert_eq!(state.focus, Focus::Transcript);

    // Navigation focus cycles auto -> halfblocks -> off -> auto.
    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('g'), KeyModifiers::NONE)),
    );
    assert_eq!(state.image_mode, ImageMode::Halfblocks);
    assert_eq!(state.status_toast.as_deref(), Some("Images: halfblocks"));

    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('g'), KeyModifiers::NONE)),
    );
    assert_eq!(state.image_mode, ImageMode::Off);
    assert_eq!(state.status_toast.as_deref(), Some("Images: off"));

    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('g'), KeyModifiers::NONE)),
    );
    assert_eq!(state.image_mode, ImageMode::Auto);

    // Home still maps to ScrollTop.
    assert_eq!(
        map_key(
            Focus::Transcript,
            key(KeyCode::Home, KeyModifiers::NONE),
            false
        ),
        KeyAction::ScrollTop
    );

    // Focus Composer: 'g' must insert literal 'g' and NOT cycle image_mode.
    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('i'), KeyModifiers::NONE)),
    );
    assert_eq!(state.focus, Focus::Composer);
    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('g'), KeyModifiers::NONE)),
    );
    assert_eq!(state.image_mode, ImageMode::Auto);
    assert_eq!(state.composer.lines(), &["g"]);
}

#[test]
#[allow(clippy::too_many_lines)]
fn user_bubble_vs_unboxed_assistant_prose_and_streaming_rail_settlement() {
    let mut state = AttachState::new("jam_bubbles", false, true);
    let user_msg = sample_message(
        "01M9U1",
        MessageSource::User,
        "Ship the visual overhaul",
        None,
    );
    let tool_msg = sample_message(
        "call_bash_1",
        MessageSource::Tool,
        "all 42 tests passed",
        Some("bash"),
    );
    let asst_msg = sample_message(
        "01M9A1",
        MessageSource::Assistant,
        "Done! Here is the summary:\n\n- Borderless panes\n- Clean bubbles\n\n> Calm craft wins.\n\n---",
        None,
    );

    reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(sample_thread(None)),
            messages: vec![user_msg, tool_msg, asst_msg],
            subagents: Vec::new(),
            before_cursor: None,
        },
    );

    let theme = Theme::new(true, ColorSupport::TrueColor);
    let motion = MotionController::new(true);
    let mut term = Terminal::new(TestBackend::new(110, 34)).expect("term");
    let mut regions = widgets::FrameRegions::default();
    term.draw(|frame| {
        regions = widgets::render(frame, &mut state, theme, &motion);
    })
    .expect("draw settled");

    let buf = term.backend().buffer();
    let screen = buffer_to_string(buf);

    // User bubble: rounded card with right-aligned "You" label and TrueColor tinted interior background.
    assert!(
        screen.contains("You ─╮"),
        "user bubble right-aligned top border missing:\n{screen}"
    );
    assert!(
        screen.contains("Ship the visual overhaul"),
        "user bubble text missing:\n{screen}"
    );
    let has_bubble_tint = (0..buf.area.height).any(|y| {
        (0..buf.area.width).any(|x| buf.cell((x, y)).unwrap().bg == Color::Rgb(34, 41, 56))
    });
    assert!(
        has_bubble_tint,
        "user bubble must fill subtle TrueColor tint"
    );

    // Settled assistant prose: unboxed flush-left (no streaming bar), clean bullets,
    // accent blockquote rail, and collapsed tool pill.
    assert!(
        !screen.contains("▍"),
        "settled prose must not show streaming bar:\n{screen}"
    );
    assert!(regions.motion.streaming_rail.is_none());
    assert!(
        screen.contains("• Borderless panes"),
        "unordered bullet missing:\n{screen}"
    );
    assert!(
        screen.contains("▎ Calm craft wins."),
        "blockquote accent rail missing:\n{screen}"
    );
    assert!(
        screen.contains("▸ bash"),
        "collapsed tool pill missing:\n{screen}"
    );

    // Press 't' to expand tool pill -> '▾ bash' with detail rail.
    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('t'), KeyModifiers::NONE)),
    );
    term.draw(|frame| {
        let _ = widgets::render(frame, &mut state, theme, &motion);
    })
    .expect("draw expanded tools");
    let expanded = buffer_to_string(term.backend().buffer());
    assert!(
        expanded.contains("▾ bash"),
        "expanded tool pill missing:\n{expanded}"
    );

    // Active streaming preview shows calm accent ▍ rail and registers streaming_rail rect.
    reduce(
        &mut state,
        AttachAction::StreamFrames(vec![StreamFrame {
            raw: RawSseFrame {
                event: "assistant".to_owned(),
                id: None,
                data: String::new(),
            },
            event: StreamEvent::Assistant(AssistantFrame {
                call_id: "asst_stream".to_owned(),
                text: "Streaming live tokens…".to_owned(),
            }),
        }]),
    );
    term.draw(|frame| {
        regions = widgets::render(frame, &mut state, theme, &motion);
    })
    .expect("draw streaming");
    let streaming_screen = buffer_to_string(term.backend().buffer());
    assert!(
        streaming_screen.contains("▍"),
        "active streaming rail missing:\n{streaming_screen}"
    );
    assert!(regions.motion.streaming_rail.is_some());
}

#[test]
fn fenced_code_cards_highlight_rust_json_shell_and_unclosed_streaming_fence() {
    use capy_ai::tui::widgets::code_block::{Language, TokenKind, tokenize_line};

    let mut bc = false;
    let rust_tokens = tokenize_line(Language::Rust, "pub fn main() { let x = 42; }", &mut bc);
    assert!(
        rust_tokens
            .iter()
            .any(|(t, k)| t == "pub" && *k == TokenKind::Keyword)
    );
    assert!(
        rust_tokens
            .iter()
            .any(|(t, k)| t == "42" && *k == TokenKind::Number)
    );

    let json_tokens = tokenize_line(Language::Json, r#"{"density": "comfortable"}"#, &mut bc);
    assert!(
        json_tokens
            .iter()
            .any(|(t, k)| t == "\"density\"" && *k == TokenKind::Macro)
    );
    assert!(
        json_tokens
            .iter()
            .any(|(t, k)| t == "\"comfortable\"" && *k == TokenKind::String)
    );

    let sh_tokens = tokenize_line(Language::Shell, "export MODE=$HOME # comment", &mut bc);
    assert!(
        sh_tokens
            .iter()
            .any(|(t, k)| t == "export" && *k == TokenKind::Keyword)
    );
    assert!(
        sh_tokens
            .iter()
            .any(|(t, k)| t == "$HOME" && *k == TokenKind::Macro)
    );
    assert!(
        sh_tokens
            .iter()
            .any(|(t, k)| t == "# comment" && *k == TokenKind::Comment)
    );

    let mut state = AttachState::new("jam_code", false, true);
    let md = "Check this:\n\n```rust\nfn greet(name: &str) {\n    println!(\"hello\", name);\n}\n```\n\nAnd `inline_code`.";
    let asst_msg = sample_message("01M9CODE", MessageSource::Assistant, md, None);
    reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(sample_thread(None)),
            messages: vec![asst_msg],
            subagents: Vec::new(),
            before_cursor: None,
        },
    );
    reduce(
        &mut state,
        AttachAction::StreamFrames(vec![StreamFrame {
            raw: RawSseFrame {
                event: "assistant".to_owned(),
                id: None,
                data: String::new(),
            },
            event: StreamEvent::Assistant(AssistantFrame {
                call_id: "asst_code_stream".to_owned(),
                text: "```json\n{\"live\": true".to_owned(),
            }),
        }]),
    );

    let theme = Theme::new(true, ColorSupport::TrueColor);
    let motion = MotionController::new(true);
    let mut term = Terminal::new(TestBackend::new(100, 32)).expect("term");
    term.draw(|frame| {
        let _ = widgets::render(frame, &mut state, theme, &motion);
    })
    .expect("draw code cards");

    let buf = term.backend().buffer();
    let screen = buffer_to_string(buf);
    assert!(
        screen.contains("│  rust") && screen.contains("⧉ Copy") && screen.contains("├───"),
        "two-zone rust code card header missing:\n{screen}"
    );
    assert!(
        screen.contains("│  json"),
        "unclosed streaming json card missing:\n{screen}"
    );
    assert!(
        screen.contains("inline_code"),
        "inline code chip missing:\n{screen}"
    );

    let has_code_bg = (0..buf.area.height).any(|y| {
        (0..buf.area.width).any(|x| buf.cell((x, y)).unwrap().bg == Color::Rgb(28, 32, 40))
    });
    let has_kw_fg = (0..buf.area.height).any(|y| {
        (0..buf.area.width).any(|x| buf.cell((x, y)).unwrap().fg == Color::Rgb(196, 154, 246))
    });
    assert!(
        has_code_bg,
        "code card must use TrueColor dark card surface"
    );
    assert!(has_kw_fg, "code card must apply syntax keyword color");
}

#[test]
fn comfortable_vs_compact_density_measure_cap_and_command_palette_toggle() {
    use capy_ai::config::UiDensity;

    let long_prose = "word ".repeat(35);
    let mut state = AttachState::new("jam_density", false, true);
    assert_eq!(state.density, UiDensity::Comfortable);
    reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(sample_thread(None)),
            messages: vec![sample_message(
                "01M9D1",
                MessageSource::Assistant,
                &long_prose,
                None,
            )],
            subagents: Vec::new(),
            before_cursor: None,
        },
    );

    let theme = Theme::new(true, ColorSupport::TrueColor);
    let motion = MotionController::new(true);
    let mut term = Terminal::new(TestBackend::new(160, 24)).expect("wide term");

    term.draw(|frame| {
        let _ = widgets::render(frame, &mut state, theme, &motion);
    })
    .expect("draw comfortable");
    let comf_screen = buffer_to_string(term.backend().buffer());
    let comf_prose_line = comf_screen
        .lines()
        .find(|l| l.contains("word word"))
        .expect("comfortable prose line");
    let comf_left_margin = comf_prose_line.chars().take_while(|c| *c == ' ').count();
    let comf_prose_width = comf_prose_line.trim().chars().count();
    assert!(
        comf_left_margin == 2 && comf_prose_width > 130,
        "comfortable prose on 160-col terminal must use full width with subtle 2-col left padding (margin={comf_left_margin}, width={comf_prose_width}):\n{comf_screen}"
    );

    // Toggle density live via Command Palette.
    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char(':'), KeyModifiers::NONE)),
    );
    for ch in "density".chars() {
        reduce(
            &mut state,
            AttachAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert_eq!(state.density, UiDensity::Compact);
    assert_eq!(state.status_toast.as_deref(), Some("Density: compact"));

    term.draw(|frame| {
        let _ = widgets::render(frame, &mut state, theme, &motion);
    })
    .expect("draw compact");
    let compact_screen = buffer_to_string(term.backend().buffer());
    let compact_prose_width = compact_screen
        .lines()
        .filter(|l| l.contains("word word"))
        .map(|l| l.trim_end().chars().count())
        .max()
        .unwrap_or(0);
    assert!(
        compact_prose_width > 120,
        "compact prose must utilize full width, got {compact_prose_width}:\n{compact_screen}"
    );
}

#[test]
fn backslash_enter_inserts_newline_and_composer_footer_avoids_alt_lead() {
    let mut state = AttachState::new("jam_nl", false, true);
    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('i'), KeyModifiers::NONE)),
    );
    assert_eq!(state.focus, Focus::Composer);

    let theme = Theme::new(true, ColorSupport::TrueColor);
    let motion = MotionController::new(true);
    let mut term = Terminal::new(TestBackend::new(100, 24)).expect("term");
    term.draw(|frame| {
        let _ = widgets::render(frame, &mut state, theme, &motion);
    })
    .expect("draw composer");
    let screen = buffer_to_string(term.backend().buffer());
    assert!(
        screen.contains(r"^J newline · \+Enter · ^C quit · ? help"),
        "composer footer hint missing:\n{screen}"
    );

    for ch in r"first\".chars() {
        reduce(
            &mut state,
            AttachAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    let fx_nl = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert!(fx_nl.is_empty(), "backslash+Enter must not submit");
    assert_eq!(state.composer.lines(), &["first", ""]);

    for ch in "second".chars() {
        reduce(
            &mut state,
            AttachAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    let fx_send = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert!(fx_send.iter().any(|e| matches!(
        e,
        AttachEffect::SendMessage { text, .. } if text == "first\nsecond"
    )));
}

fn mouse_click(column: u16, row: u16) -> crossterm::event::MouseEvent {
    crossterm::event::MouseEvent {
        kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

fn mouse_scroll(column: u16, row: u16, up: bool) -> crossterm::event::MouseEvent {
    crossterm::event::MouseEvent {
        kind: if up {
            crossterm::event::MouseEventKind::ScrollUp
        } else {
            crossterm::event::MouseEventKind::ScrollDown
        },
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

fn sample_69_models() -> capy_api::models::ModelListResponse {
    let mut items = vec![
        capy_api::models::ModelEntry {
            id: "anthropic/claude-sonnet-4-6".to_owned(),
            name: "Claude Sonnet 4.6".to_owned(),
            billing: "Claude Sub".to_owned(),
            route: capy_api::models::ModelRoute::MemberSeat,
            reasoning_modes: vec![
                capy_api::models::ReasoningMode::Low,
                capy_api::models::ReasoningMode::High,
            ],
            fast: false,
            pro: true,
            ultrafast: false,
        },
        capy_api::models::ModelEntry {
            id: "openai/gpt-5.4".to_owned(),
            name: "GPT-5.4 Codex".to_owned(),
            billing: "Codex plan".to_owned(),
            route: capy_api::models::ModelRoute::MemberSeat,
            reasoning_modes: vec![capy_api::models::ReasoningMode::Medium],
            fast: false,
            pro: false,
            ultrafast: false,
        },
        capy_api::models::ModelEntry {
            id: "google/gemini-4-hydrogen".to_owned(),
            name: "Gemini 4 Hydrogen".to_owned(),
            billing: "Capy API".to_owned(),
            route: capy_api::models::ModelRoute::Capy,
            reasoning_modes: vec![
                capy_api::models::ReasoningMode::Low,
                capy_api::models::ReasoningMode::High,
            ],
            fast: true,
            pro: false,
            ultrafast: false,
        },
    ];
    for idx in 3..69 {
        items.push(capy_api::models::ModelEntry {
            id: format!("vendor/model-{idx:02}"),
            name: format!("Catalog Model {idx:02}"),
            billing: "Capy API".to_owned(),
            route: capy_api::models::ModelRoute::Capy,
            reasoning_modes: Vec::new(),
            fast: false,
            pro: false,
            ultrafast: false,
        });
    }
    capy_api::models::ModelListResponse {
        items,
        default: Some(capy_api::models::DefaultedModel {
            model_id: "anthropic/claude-sonnet-4-6".to_owned(),
            source: capy_api::models::ModelDefaultSource::Personal,
            skipped: Vec::new(),
        }),
        default_model: None,
    }
}

#[test]
fn live_model_picker_loads_69_models_fuzzy_filters_id_and_name_and_scrolls() {
    let mut state = AttachState::new("jam_01M9TESTTHREAD0000000001", false, true);
    let _ = reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(sample_thread(None)),
            messages: Vec::new(),
            subagents: Vec::new(),
            before_cursor: None,
        },
    );
    let _ = reduce(&mut state, AttachAction::ModelsLoaded(sample_69_models()));
    assert_eq!(state.model_catalog.len(), 69);

    // Open Model Picker with Alt+M.
    let _ = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('m'), KeyModifiers::ALT)),
    );
    assert!(matches!(state.modal, Some(ModalKind::ModelPicker { .. })));

    let theme = Theme::new(false, ColorSupport::None);
    let motion = MotionController::new(true);
    let mut term = Terminal::new(TestBackend::new(90, 26)).expect("test term");
    term.draw(|f| {
        let _ = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("draw model picker");
    let screen = buffer_to_string(term.backend().buffer());
    assert!(
        screen.contains("69 models"),
        "screen:
{screen}"
    );
    assert!(
        screen.contains("[Claude Sub]"),
        "screen:
{screen}"
    );
    assert!(
        screen.contains("● Claude Sonnet 4.6"),
        "screen:
{screen}"
    );

    // Scroll past row 14 (more than 12 visible rows) and verify viewport scrolls cleanly.
    for _ in 0..16 {
        let _ = reduce(
            &mut state,
            AttachAction::Key(key(KeyCode::Down, KeyModifiers::NONE)),
        );
    }
    term.draw(|f| {
        let _ = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("draw scrolled picker");
    let scrolled_screen = buffer_to_string(term.backend().buffer());
    assert!(
        scrolled_screen.contains("Catalog Model 16"),
        "expected scrolled row 16 in viewport:
{scrolled_screen}"
    );

    // Fuzzy filter by display name ("Hydro") and select google/gemini-4-hydrogen.
    for ch in "Hydro".chars() {
        let _ = reduce(
            &mut state,
            AttachAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    let filtered_by_name = state.filtered_model_items("Hydro");
    assert_eq!(filtered_by_name[0].id, "google/gemini-4-hydrogen");

    // Fuzzy filter by ID abbreviation ("gpt54" -> openai/gpt-5.4).
    let filtered_by_id = state.filtered_model_items("gpt54");
    assert_eq!(filtered_by_id[0].id, "openai/gpt-5.4");

    // Confirm "Hydro" -> selects google/gemini-4-hydrogen.
    let _ = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert_eq!(
        state.selected_model.as_deref(),
        Some("google/gemini-4-hydrogen")
    );
    assert!(state.modal.is_none());
}

#[test]
#[allow(clippy::too_many_lines)]
fn slash_typeahead_popup_completes_executes_escapes_and_occludes_kitty_images() {
    let mut img_cfg = ImageConfig::for_tests();
    img_cfg.caps.kitty_graphics = true;
    let mut state = AttachState::new("jam_01M9TESTTHREAD0000000001", false, true)
        .with_image_settings(ImageMode::Kitty, img_cfg);
    let mut img_msg = sample_message("msg_img", MessageSource::Assistant, "Look below:", None);
    img_msg.attachments.push(sample_image_attachment(
        "file_img_slash",
        "preview.png",
        "image/png",
        512.0,
    ));
    let _ = reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(sample_thread(None)),
            messages: vec![img_msg],
            subagents: Vec::new(),
            before_cursor: None,
        },
    );
    let tiny = image::DynamicImage::new_rgba8(8, 8);
    let _ = reduce(
        &mut state,
        AttachAction::ImageLoaded {
            file_id: "file_img_slash".to_owned(),
            image: std::sync::Arc::new(tiny),
        },
    );

    // Focus composer and type '/'.
    let _ = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('i'), KeyModifiers::NONE)),
    );
    let _ = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('/'), KeyModifiers::NONE)),
    );
    assert!(state.is_slash_popup_open());

    let theme = Theme::new(true, ColorSupport::TrueColor);
    let motion = MotionController::new(true);
    let mut term = Terminal::new(TestBackend::new(90, 18)).expect("test term");
    let mut regions = widgets::FrameRegions::default();
    term.draw(|f| {
        regions = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("draw slash popup");
    let popup_screen = buffer_to_string(term.backend().buffer());
    assert!(
        popup_screen.contains("/model"),
        "screen:
{popup_screen}"
    );
    assert!(
        popup_screen.contains("/compact"),
        "screen:
{popup_screen}"
    );
    assert!(
        state.layout.slash_popup_area.bottom() <= state.layout.composer_area.y,
        "slash popup must float directly above composer"
    );
    // Image behind the floating slash popup must be clipped/excluded!
    assert!(
        regions
            .excluded_rects
            .iter()
            .all(|r| !r.intersects(state.layout.slash_popup_area)),
        "Kitty image rects must not overlap slash popup"
    );

    // Type 'mo' -> navigate Down/Ctrl+N and Up/Ctrl+P -> Tab completes '/model '.
    for ch in "mo".chars() {
        let _ = reduce(
            &mut state,
            AttachAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    let matches = state.slash_matches();
    assert_eq!(matches[0], capy_ai::tui::slash::SlashCommand::Model);
    let _ = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('n'), KeyModifiers::CONTROL)),
    );
    assert_eq!(state.slash_selected, 1);
    let _ = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('p'), KeyModifiers::CONTROL)),
    );
    assert_eq!(state.slash_selected, 0);

    let _ = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Tab, KeyModifiers::NONE)),
    );
    assert_eq!(state.composer.lines(), &["/model "]);

    // Type query 'hydro' + Enter -> opens Model Picker pre-filtered and sends zero chat messages!
    for ch in "hydro".chars() {
        let _ = reduce(
            &mut state,
            AttachAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    let fx = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert!(
        !fx.iter()
            .any(|e| matches!(e, AttachEffect::SendMessage { .. }))
    );
    assert_eq!(state.composer.lines(), &[""]);
    assert_eq!(
        state.modal,
        Some(ModalKind::ModelPicker {
            query: "hydro".to_owned(),
            selected: 0
        })
    );

    // Close modal, return to composer, test unknown '/foo' + Esc escape hatch.
    let _ = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Esc, KeyModifiers::NONE)),
    );
    for ch in "/foo".chars() {
        let _ = reduce(
            &mut state,
            AttachAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    let fx_unknown = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert!(
        !fx_unknown
            .iter()
            .any(|e| matches!(e, AttachEffect::SendMessage { .. })),
        "unknown /foo must not send before Esc"
    );
    assert!(
        state
            .status_toast
            .as_deref()
            .is_some_and(|t| t.contains("Unknown command")),
        "toast: {:?}",
        state.status_toast
    );

    // First Esc dismisses popup while staying in Composer; Enter now sends '/foo' literally.
    let _ = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Esc, KeyModifiers::NONE)),
    );
    assert_eq!(state.focus, Focus::Composer);
    assert!(!state.is_slash_popup_open());
    let fx_escaped = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert!(fx_escaped.iter().any(|e| matches!(
        e,
        AttachEffect::SendMessage { text, .. } if text == "/foo"
    )));
    let _ = reduce(
        &mut state,
        AttachAction::MessageSent {
            receipt_id: "msg_1".to_owned(),
            deduped: false,
            was_conversation_ask: false,
        },
    );

    // '/quit' executes immediately without sending a chat message.
    for ch in "/quit".chars() {
        let _ = reduce(
            &mut state,
            AttachAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    let fx_quit = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert!(
        !fx_quit
            .iter()
            .any(|e| matches!(e, AttachEffect::SendMessage { .. }))
    );
    assert!(state.should_quit);
}

#[test]
#[allow(clippy::too_many_lines)]
fn attach_mouse_click_hit_testing_and_wheel_routing() {
    let mut state = AttachState::new("jam_01M9TESTTHREAD0000000001", true, true);
    let _ = reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(sample_thread(None)),
            messages: vec![sample_message(
                "m1",
                MessageSource::Assistant,
                "Hello",
                None,
            )],
            subagents: vec![sample_subagent(
                "jam_sa_1",
                "1",
                "Worker",
                SubagentStatus::Working,
            )],
            before_cursor: None,
        },
    );
    let _ = reduce(&mut state, AttachAction::ModelsLoaded(sample_69_models()));
    assert_eq!(state.focus, Focus::Subagents);

    let theme = Theme::new(false, ColorSupport::None);
    let motion = MotionController::new(true);
    let mut term = Terminal::new(TestBackend::new(100, 26)).expect("test term");
    term.draw(|f| {
        let _ = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("draw attach");

    // Click composer -> focuses Composer.
    let comp = state.layout.composer_area;
    let _ = reduce(
        &mut state,
        AttachAction::Mouse(mouse_click(comp.x + 2, comp.y + 1)),
    );
    assert_eq!(state.focus, Focus::Composer);

    // Type '/comp' and redraw so slash popup rows populate, then click '/compact' row.
    for ch in "/comp".chars() {
        let _ = reduce(
            &mut state,
            AttachAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    term.draw(|f| {
        let _ = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("draw slash popup");
    let (slash_row_rect, _) = state.layout.slash_rows[0];
    let _ = reduce(
        &mut state,
        AttachAction::Mouse(mouse_click(slash_row_rect.x + 1, slash_row_rect.y)),
    );
    assert_eq!(state.density, capy_ai::config::UiDensity::Compact);
    assert_eq!(state.composer.lines(), &[""]);

    // Click Transcript -> focuses Transcript.
    let tx = state.layout.transcript_area;
    let _ = reduce(
        &mut state,
        AttachAction::Mouse(mouse_click(tx.x + 1, tx.y + 1)),
    );
    assert_eq!(state.focus, Focus::Transcript);

    // Click Subagent row 1 ('1 Worker') -> focuses that subagent stream.
    let (sa_rect, sa_idx) = state.layout.subagent_rows[1];
    assert_eq!(sa_idx, 1);
    let fx_sa = reduce(
        &mut state,
        AttachAction::Mouse(mouse_click(sa_rect.x + 1, sa_rect.y)),
    );
    assert_eq!(state.focused_subagent_id.as_deref(), Some("jam_sa_1"));
    assert!(fx_sa.iter().any(|e| matches!(
        e,
        AttachEffect::FocusSubagentStream(Some(id)) if id == "jam_sa_1"
    )));

    // Open Model Picker, draw, scroll down with wheel inside modal, then click second visible row.
    let _ = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('m'), KeyModifiers::ALT)),
    );
    term.draw(|f| {
        let _ = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("draw modal");
    let modal_rect = state.layout.modal_area;
    let _ = reduce(
        &mut state,
        AttachAction::Mouse(mouse_scroll(modal_rect.x + 2, modal_rect.y + 2, false)),
    );
    let (row1_rect, row1_idx) = state.layout.modal_rows[1];
    assert_eq!(row1_idx, 1);
    let _ = reduce(
        &mut state,
        AttachAction::Mouse(mouse_click(row1_rect.x + 1, row1_rect.y)),
    );
    assert_eq!(state.selected_model.as_deref(), Some("openai/gpt-5.4"));
    assert!(state.modal.is_none());
}

#[test]
fn slash_theme_and_splash_update_attach_state_live() {
    use capy_ai::config::ThemePreset;

    let mut state = AttachState::new("jam_01M9TESTTHREAD0000000001", false, true);
    let _ = reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(sample_thread(None)),
            messages: vec![],
            subagents: vec![],
            before_cursor: None,
        },
    );
    assert_eq!(state.theme_preset, ThemePreset::Auto);

    // Focus composer and run '/theme capy-warm'.
    let _ = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('i'), KeyModifiers::NONE)),
    );
    for ch in "/theme capy-warm".chars() {
        let _ = reduce(
            &mut state,
            AttachAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    let _ = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert_eq!(state.theme_preset, ThemePreset::CapyWarm);

    // Run '/theme' without args to cycle to Catppuccin.
    for ch in "/theme".chars() {
        let _ = reduce(
            &mut state,
            AttachAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    let _ = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert_eq!(state.theme_preset, ThemePreset::Catppuccin);

    // Run '/splash', verify rendered splash, then dismiss with a key.
    for ch in "/splash".chars() {
        let _ = reduce(
            &mut state,
            AttachAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    let _ = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert!(state.splash.active);
    let theme = Theme::with_preset(true, ColorSupport::TrueColor, state.theme_preset);
    let motion = MotionController::new(true);
    let mut term = Terminal::new(TestBackend::new(80, 22)).expect("test term");
    term.draw(|f| {
        let _ = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("draw attach splash");
    let screen = buffer_to_string(term.backend().buffer());
    assert!(screen.contains("capy screensaver") && screen.contains("catppuccin"));
    assert_eq!(
        state.splash.mode,
        capy_ai::tui::dither::SplashMode::Screensaver
    );
    assert!(!state.splash.advance(3_600_000, false));
    for _ in 0..20 {
        let _ = reduce(&mut state, AttachAction::Tick);
    }
    assert!(
        state.splash.active,
        "attach screensaver must not auto-dismiss"
    );

    let _ = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char(' '), KeyModifiers::NONE)),
    );
    assert!(!state.splash.active);
}

#[test]
#[allow(clippy::too_many_lines)]
fn modal_backdrop_stays_dimmed_across_navigation_fills_surface_and_suppresses_occluded_links() {
    use ratatui::style::Modifier;

    let mut state = AttachState::new("jam_modal_test", false, true);
    let link_msg = sample_message(
        "01M9LINK000000000000000001",
        MessageSource::Assistant,
        "Check [272def9](https://github.com/labcoder/capy-ai/commit/272def9a) and https://example.com/a and https://example.com/b

More prose at the center with [commit-link](https://github.com/labcoder/capy-ai/commit/deadbeef) and labcoder/capy-ai#18.",
        None,
    );
    let _ = reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(sample_thread(None)),
            messages: vec![link_msg],
            subagents: Vec::new(),
            before_cursor: None,
        },
    );

    let theme = Theme::new(true, ColorSupport::TrueColor);
    let mut motion = MotionController::new(false);
    let mut term = Terminal::new(TestBackend::new(100, 28)).expect("test term");

    // Open Command Palette via Ctrl+P.
    let effects = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('p'), KeyModifiers::CONTROL)),
    );
    assert!(effects.contains(&AttachEffect::TriggerModalMotion));
    motion.trigger_modal_open();

    // Advance well past the 120ms entrance transition, then press Down/Up.
    let mut regions = widgets::FrameRegions::default();
    term.draw(|f| {
        regions = widgets::render(f, &mut state, theme, &motion);
        motion.apply(
            Duration::from_millis(200),
            f.buffer_mut(),
            &regions.motion,
            &regions.excluded_rects,
        );
    })
    .expect("draw modal frame 1");

    let _ = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Down, KeyModifiers::NONE)),
    );
    let _ = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Down, KeyModifiers::NONE)),
    );
    let _ = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Up, KeyModifiers::NONE)),
    );

    term.draw(|f| {
        regions = widgets::render(f, &mut state, theme, &motion);
        motion.apply(
            Duration::from_millis(50),
            f.buffer_mut(),
            &regions.motion,
            &regions.excluded_rects,
        );
    })
    .expect("draw modal after Up/Down");

    let buf = term.backend().buffer();
    let modal_rect = state.layout.modal_area;
    assert!(modal_rect.width > 20 && modal_rect.height > 8);

    // 1. Cells outside modal_rect stay persistently dimmed AFTER 200ms and Up/Down.
    let outside_cell = buf.cell((1, 0)).expect("header cell");
    assert!(
        outside_cell.modifier.contains(Modifier::DIM),
        "backdrop cell outside modal_rect must stay dimmed after navigation"
    );

    // 2. Every cell inside modal_rect has solid modal_surface (or selected_row) styling.
    let surface_bg = theme.modal_surface_bg().expect("TrueColor modal surface");
    assert_eq!(
        buf.cell((modal_rect.x, modal_rect.y)).unwrap().bg,
        surface_bg,
        "modal border cell must sit on solid elevated modal_surface"
    );

    // 3. Every visible palette row renders non-empty text (zero blank gaps).
    assert!(
        !state.layout.modal_rows.is_empty(),
        "command palette must populate hit rows"
    );
    for (row_rect, _) in &state.layout.modal_rows {
        let row_text: String = (row_rect.x..row_rect.right())
            .map(|x| buf.cell((x, row_rect.y)).unwrap().symbol())
            .collect();
        assert!(
            !row_text.trim().is_empty(),
            "palette row at y={} rendered blank!",
            row_rect.y
        );
    }
    let modal_screen = buffer_to_string(buf);
    assert!(modal_screen.contains("Switch model"), "{modal_screen}");
    assert!(
        modal_screen.contains("Cycle color theme preset"),
        "{modal_screen}"
    );

    // 4. Zero OSC 8 LinkSpans intersect modal_rect.
    for span in &regions.links {
        let span_rect = Rect::new(span.x, span.y, span.width, 1);
        assert!(
            !span_rect.intersects(modal_rect),
            "OSC 8 link {span:?} must not overlap modal_rect {modal_rect:?}"
        );
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn markdown_links_and_github_refs_render_clean_labels_emit_osc8_and_skip_code() {
    use capy_ai::tui::osc_backend::flush_links;

    let mut state = AttachState::new("jam_links_test", false, true);
    let md = concat!(
        "See [272def9](https://github.com/labcoder/capy-ai/commit/272def9a) and ",
        "labcoder/capy-ai#18 and https://example.com/docs.

",
        "Inline code `labcoder/capy-ai#99` and `[raw](https://ignored.example.com)` stay literal.

",
        "```rust
",
        "// labcoder/capy-ai#77 https://codeblock.example.com
",
        "```"
    );
    let _ = reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(sample_thread(None)),
            messages: vec![sample_message(
                "01M9LINK000000000000000002",
                MessageSource::Assistant,
                md,
                None,
            )],
            subagents: Vec::new(),
            before_cursor: None,
        },
    );

    let theme = Theme::new(true, ColorSupport::TrueColor);
    let motion = MotionController::new(true);
    let mut term = Terminal::new(TestBackend::new(100, 26)).expect("test term");
    let mut regions = widgets::FrameRegions::default();
    let mut osc_wire = Vec::new();
    {
        let completed = term
            .draw(|f| {
                regions = widgets::render(f, &mut state, theme, &motion);
            })
            .expect("draw links frame");
        flush_links(
            OscPolicy::enabled(),
            &regions.links,
            completed.buffer,
            &mut osc_wire,
        )
        .expect("flush OSC 8 links");
    }

    let screen = buffer_to_string(term.backend().buffer());
    // Label renders cleanly with ZERO "(https://...)" or blank parens.
    assert!(screen.contains("272def9"), "{screen}");
    assert!(
        !screen.contains("(https://github.com/labcoder/capy-ai/commit/272def9a)"),
        "raw markdown destination must never appear in visible prose:
{screen}"
    );
    assert!(
        !screen.contains("272def9 ("),
        "blank parenthesized suffix must never appear:
{screen}"
    );
    assert!(screen.contains("labcoder/capy-ai#18"), "{screen}");

    // Exact OSC 8 LinkSpans and clickable HitMap rects for all 3 links, and ZERO for code spans/blocks.
    let urls: Vec<&str> = regions.links.iter().map(|l| l.url.as_str()).collect();
    assert!(
        urls.contains(&"https://github.com/labcoder/capy-ai/commit/272def9a"),
        "missing commit LinkSpan: {urls:?}"
    );
    assert!(
        urls.contains(&"https://github.com/labcoder/capy-ai/pull/18"),
        "missing owner/repo#18 LinkSpan: {urls:?}"
    );
    assert!(
        urls.contains(&"https://example.com/docs"),
        "missing bare URL LinkSpan: {urls:?}"
    );
    assert!(
        !urls.iter().any(|u| u.contains("99")
            || u.contains("77")
            || u.contains("ignored")
            || u.contains("codeblock")),
        "inline code and fenced code blocks must never be linkified: {urls:?}"
    );

    // OSC 8 wire output preserves actual label characters (never blanks them out!).
    let wire_str = String::from_utf8(osc_wire).expect("utf8 osc8");
    assert!(
        wire_str.contains("https://github.com/labcoder/capy-ai/commit/272def9a"),
        "missing commit URL in OSC 8 wire output"
    );
    assert!(
        wire_str.contains('2') && wire_str.contains('7') && wire_str.contains('9'),
        "OSC 8 wire output must re-print exact label characters, got: {wire_str:?}"
    );

    // Plain left-click on the GitHub ref hit rect opens the PR URL.
    let (pr_rect, pr_url) = state
        .layout
        .links
        .iter()
        .find(|(_, u)| u == "https://github.com/labcoder/capy-ai/pull/18")
        .cloned()
        .expect("clickable hit rect for labcoder/capy-ai#18");
    let click_effects = reduce(
        &mut state,
        AttachAction::Mouse(mouse_click(pr_rect.x, pr_rect.y)),
    );
    assert!(
        click_effects.contains(&AttachEffect::OpenUrl(pr_url)),
        "left-clicking link must emit OpenUrl: {click_effects:?}"
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn mouse_drag_selects_highlights_copies_exact_text_and_supports_y_and_esc() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

    let mut state = AttachState::new("jam_copy_test", false, true);
    let _ = reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(sample_thread(None)),
            messages: vec![sample_message(
                "01M9COPY000000000000000001",
                MessageSource::Assistant,
                "Alpha bravo charlie

Delta echo foxtrot",
                None,
            )],
            subagents: Vec::new(),
            before_cursor: None,
        },
    );

    let theme = Theme::new(true, ColorSupport::TrueColor);
    let motion = MotionController::new(true);
    let mut term = Terminal::new(TestBackend::new(90, 24)).expect("test term");
    term.draw(|f| {
        let _ = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("initial draw");

    // Locate "Alpha bravo charlie" in the rendered viewport.
    let vp = &state.layout.transcript_viewport;
    let (alpha_col, alpha_row) = (0..vp.rows.len())
        .find_map(|dy| {
            let row_str: String = vp.rows[dy].iter().map(String::as_str).collect();
            row_str.find("Alpha bravo").map(|dx| {
                (
                    vp.area.x + u16::try_from(dx).unwrap(),
                    vp.area.y + u16::try_from(dy).unwrap(),
                )
            })
        })
        .expect("find Alpha bravo in viewport");

    // 0-distance click does NOT emit CopyToClipboard.
    let _ = reduce(
        &mut state,
        AttachAction::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: alpha_col,
            row: alpha_row,
            modifiers: KeyModifiers::NONE,
        }),
    );
    let zero_effects = reduce(
        &mut state,
        AttachAction::Mouse(MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: alpha_col,
            row: alpha_row,
            modifiers: KeyModifiers::NONE,
        }),
    );
    assert!(
        !zero_effects
            .iter()
            .any(|e| matches!(e, AttachEffect::CopyToClipboard(_))),
        "0-distance click must not copy"
    );

    // Drag across "Alpha bravo" (11 chars: col..=col+10).
    let _ = reduce(
        &mut state,
        AttachAction::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: alpha_col,
            row: alpha_row,
            modifiers: KeyModifiers::NONE,
        }),
    );
    let _ = reduce(
        &mut state,
        AttachAction::Mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: alpha_col + 10,
            row: alpha_row,
            modifiers: KeyModifiers::NONE,
        }),
    );

    // Visual selection highlight applies theme.selection() during drag.
    term.draw(|f| {
        let _ = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("draw with active selection");
    let sel_style = theme.selection();
    assert_eq!(
        term.backend()
            .buffer()
            .cell((alpha_col, alpha_row))
            .unwrap()
            .bg,
        sel_style.bg.unwrap(),
        "selected cell must render with theme.selection() background"
    );

    // Release copies exact plain text and sets calm toast.
    let up_effects = reduce(
        &mut state,
        AttachAction::Mouse(MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: alpha_col + 10,
            row: alpha_row,
            modifiers: KeyModifiers::NONE,
        }),
    );
    assert!(
        up_effects.contains(&AttachEffect::CopyToClipboard("Alpha bravo".to_owned())),
        "expected CopyToClipboard('Alpha bravo'), got {up_effects:?}"
    );
    assert_eq!(state.status_toast.as_deref(), Some("Copied 11 chars"));

    // Pressing 'y' re-copies active selection, and 'Esc' clears it.
    let y_effects = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Char('y'), KeyModifiers::NONE)),
    );
    assert!(y_effects.contains(&AttachEffect::CopyToClipboard("Alpha bravo".to_owned())));
    let _ = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Esc, KeyModifiers::NONE)),
    );
    assert!(state.selection.is_none());
}

#[test]
fn clicking_individual_tool_pill_toggles_only_that_tool_call() {
    let mut state = AttachState::new("jam_tools_test", false, true);
    let t1 = sample_message(
        "01M9TOOL000000000000000001",
        MessageSource::Tool,
        "first tool output
line two of tool one",
        Some("bash"),
    );
    let t2 = sample_message(
        "01M9TOOL000000000000000002",
        MessageSource::Tool,
        "second tool output
line two of tool two",
        Some("read"),
    );
    let _ = reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(sample_thread(None)),
            messages: vec![t1, t2],
            subagents: Vec::new(),
            before_cursor: None,
        },
    );

    let theme = Theme::new(true, ColorSupport::TrueColor);
    let motion = MotionController::new(true);
    let mut term = Terminal::new(TestBackend::new(90, 24)).expect("test term");
    term.draw(|f| {
        let _ = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("draw collapsed tools");
    assert_eq!(state.layout.tool_pills.len(), 2);
    let (pill1_rect, pill1_id) = state.layout.tool_pills[0].clone();
    assert_eq!(pill1_id, "01M9TOOL000000000000000001");

    // Click ONLY the first tool pill -> expands t1, leaves t2 collapsed.
    let _ = reduce(
        &mut state,
        AttachAction::Mouse(mouse_click(pill1_rect.x + 1, pill1_rect.y)),
    );
    assert!(state.is_tool_expanded("01M9TOOL000000000000000001"));
    assert!(!state.is_tool_expanded("01M9TOOL000000000000000002"));

    term.draw(|f| {
        let _ = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("draw with tool 1 expanded");
    let screen = buffer_to_string(term.backend().buffer());
    assert!(screen.contains("▾ bash"), "{screen}");
    assert!(screen.contains("line two of tool one"), "{screen}");
    assert!(screen.contains("▸ read"), "{screen}");
    assert!(!screen.contains("line two of tool two"), "{screen}");

    // Clicking pill 1 again collapses it back.
    let (pill1_rect_again, _) = state.layout.tool_pills[0].clone();
    let _ = reduce(
        &mut state,
        AttachAction::Mouse(mouse_click(pill1_rect_again.x + 1, pill1_rect_again.y)),
    );
    assert!(!state.is_tool_expanded("01M9TOOL000000000000000001"));
}

#[test]
#[allow(clippy::too_many_lines)]
fn scroll_up_triggers_older_history_pagination_preserves_anchor_and_stops_at_beginning() {
    let mut state = AttachState::new("jam_hist_test", false, true);
    let initial_msgs: Vec<Message> = (10..30)
        .map(|i| {
            sample_message(
                &format!("01M9HIST0000000000000000{i:02}"),
                MessageSource::Assistant,
                &format!("Recent message number {i}"),
                None,
            )
        })
        .collect();
    let oldest_cursor = "01M9HIST000000000000000010".to_owned();
    let _ = reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(sample_thread(None)),
            messages: initial_msgs,
            subagents: Vec::new(),
            before_cursor: Some(oldest_cursor.clone()),
        },
    );
    assert!(state.has_more_older);
    assert!(!state.loading_older);
    assert_eq!(state.oldest_cursor.as_deref(), Some(oldest_cursor.as_str()));

    let theme = Theme::new(true, ColorSupport::TrueColor);
    let motion = MotionController::new(true);
    let mut term = Terminal::new(TestBackend::new(80, 18)).expect("test term");
    let mut regions = widgets::FrameRegions::default();
    term.draw(|f| {
        regions = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("initial draw");
    state.last_viewport_height = regions.viewport_height;
    state.last_max_scroll = regions.max_scroll;
    assert!(state.last_max_scroll > 5);

    // Jump to top (Home) -> triggers LoadOlderMessages with oldest ULID cursor.
    let top_effects = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Home, KeyModifiers::NONE)),
    );
    assert!(state.loading_older);
    assert!(
        top_effects.contains(&AttachEffect::LoadOlderMessages {
            thread_id: "jam_hist_test".to_owned(),
            before: oldest_cursor.clone(),
        }),
        "scrolling to top must emit LoadOlderMessages: {top_effects:?}"
    );

    // While loading_older is true, scrolling up again does NOT double-fire.
    let dup_effects = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Up, KeyModifiers::NONE)),
    );
    assert!(
        !dup_effects
            .iter()
            .any(|e| matches!(e, AttachEffect::LoadOlderMessages { .. })),
        "must not emit duplicate LoadOlderMessages while already loading"
    );

    // Top indicator renders "↑ Loading earlier messages…".
    term.draw(|f| {
        regions = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("draw loading indicator");
    let loading_screen = buffer_to_string(term.backend().buffer());
    assert!(
        loading_screen.contains("↑ Loading earlier messages…"),
        "{loading_screen}"
    );
    let anchor_scroll_offset = state.scroll_offset;

    // Older page arrives (including 1 overlapping duplicate message to verify dedup) with before_cursor: None.
    let mut older_msgs: Vec<Message> = (1..10)
        .map(|i| {
            sample_message(
                &format!("01M9HIST0000000000000000{i:02}"),
                MessageSource::Assistant,
                &format!("Earlier message number {i}"),
                None,
            )
        })
        .collect();
    // Duplicate of message 10 must be deduplicated cleanly.
    older_msgs.push(sample_message(
        "01M9HIST000000000000000010",
        MessageSource::Assistant,
        "Recent message number 10",
        None,
    ));

    let _ = reduce(
        &mut state,
        AttachAction::OlderMessagesLoaded {
            messages: older_msgs,
            before_cursor: None,
        },
    );
    assert!(!state.loading_older);
    assert!(!state.has_more_older);
    assert_eq!(state.reducer.messages().len(), 29);
    assert_eq!(state.reducer.messages()[0].id, "01M9HIST000000000000000001");
    assert_eq!(
        state.scroll_offset, anchor_scroll_offset,
        "bottom-anchored scroll_offset must stay unchanged to preserve visible anchor"
    );

    // Viewport still shows "Recent message number 10" right after prepend (zero jump!).
    term.draw(|f| {
        regions = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("draw after prepend");
    state.last_max_scroll = regions.max_scroll;
    let anchored_screen = buffer_to_string(term.backend().buffer());
    assert!(
        anchored_screen.contains("Recent message number 10"),
        "viewport must stay anchored on previously visible message:
{anchored_screen}"
    );

    // Scrolling up to the very top now shows "· Beginning of conversation ·" and emits NO more fetches.
    let end_effects = reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Home, KeyModifiers::NONE)),
    );
    assert!(
        !end_effects
            .iter()
            .any(|e| matches!(e, AttachEffect::LoadOlderMessages { .. })),
        "must stop paginating once has_more_older == false"
    );
    term.draw(|f| {
        let _ = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("draw beginning marker");
    let top_screen = buffer_to_string(term.backend().buffer());
    assert!(
        top_screen.contains("· Beginning of conversation ·"),
        "{top_screen}"
    );
    assert!(
        top_screen.contains("Earlier message number 1"),
        "{top_screen}"
    );
}

#[test]
fn captain_speaker_name_uses_captain_hex_tint_and_standalone_falls_back_to_capy() {
    use capy_api::models::{CaptainAvatar, CaptainAvatarKind, ThreadCaptain};

    let mut cap_thread = sample_thread(None);
    cap_thread.captain = Some(ThreadCaptain {
        jam_id: "jam_cap_falcon".to_owned(),
        name: "Falcon".to_owned(),
        avatar: Some(CaptainAvatar {
            kind: CaptainAvatarKind::Preset,
            value: Some("falcon".to_owned()),
            background: Some("#AAA344".to_owned()),
            image: None,
            library: None,
        }),
    });

    let mut msg = sample_message(
        "01M9V42CAP1",
        MessageSource::Assistant,
        "All checks are green.",
        None,
    );
    msg.model = Some("anthropic/claude-sonnet-4-6".to_owned());
    msg.created_at = "2026-12-11T09:42:00Z".to_owned();

    let mut cap_state = AttachState::new("jam_cap_falcon", false, true);
    reduce(
        &mut cap_state,
        AttachAction::InitialLoaded {
            thread: Box::new(cap_thread),
            messages: vec![msg.clone()],
            subagents: Vec::new(),
            before_cursor: None,
        },
    );

    let theme = Theme::new(true, ColorSupport::TrueColor);
    let motion = MotionController::new(true);
    let mut term = Terminal::new(TestBackend::new(100, 20)).expect("term");
    term.draw(|f| {
        let _ = widgets::render(f, &mut cap_state, theme, &motion);
    })
    .expect("draw captain thread");

    let buf = term.backend().buffer();
    let screen = buffer_to_string(buf);
    assert!(
        screen.contains("● Falcon"),
        "expected Captain speaker label '● Falcon':\n{screen}"
    );
    assert!(
        !screen.contains("● Capy"),
        "Captain thread must not show generic '● Capy':\n{screen}"
    );
    assert!(
        screen.contains("claude-sonnet-4-6 · 09:42"),
        "expected quiet right-aligned model + HH:MM metadata:\n{screen}"
    );

    // Verify Falcon speaker cells are tinted in #AAA344 (170, 163, 68).
    let has_falcon_tint = (0..buf.area.height).any(|y| {
        let row: String = (0..buf.area.width)
            .map(|x| buf.cell((x, y)).unwrap().symbol())
            .collect();
        row.contains("● Falcon")
            && (0..buf.area.width).any(|x| buf.cell((x, y)).unwrap().fg == Color::Rgb(170, 163, 68))
    });
    assert!(
        has_falcon_tint,
        "expected Falcon speaker header tinted in #AAA344"
    );

    // Standalone non-Captain thread falls back cleanly to "● Capy".
    let mut solo_state = AttachState::new("jam_solo_v42", false, true);
    reduce(
        &mut solo_state,
        AttachAction::InitialLoaded {
            thread: Box::new(sample_thread(None)),
            messages: vec![msg],
            subagents: Vec::new(),
            before_cursor: None,
        },
    );
    term.draw(|f| {
        let _ = widgets::render(f, &mut solo_state, theme, &motion);
    })
    .expect("draw standalone thread");
    let solo_screen = buffer_to_string(term.backend().buffer());
    assert!(
        solo_screen.contains("● Capy"),
        "standalone thread must fall back to '● Capy':\n{solo_screen}"
    );
}

#[test]
fn wide_window_centers_comfortable_chat_and_right_aligns_you_bubble() {
    let long_prose = "design engineering details compound into clarity ".repeat(8);
    let user_msg = sample_message(
        "01M9V42WIDE1",
        MessageSource::User,
        "Center wide windows cleanly.",
        None,
    );
    let asst_msg = sample_message("01M9V42WIDE2", MessageSource::Assistant, &long_prose, None);

    let mut state = AttachState::new("jam_wide_v42", false, true);
    reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(sample_thread(None)),
            messages: vec![user_msg, asst_msg],
            subagents: Vec::new(),
            before_cursor: None,
        },
    );

    let theme = Theme::new(true, ColorSupport::TrueColor);
    let motion = MotionController::new(true);
    let mut term = Terminal::new(TestBackend::new(200, 40)).expect("200x40 term");
    term.draw(|f| {
        let _ = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("draw 200x40");
    let screen = buffer_to_string(term.backend().buffer());

    // User bubble header is right-aligned: ╭───... You ─╮
    let top_bubble_line = screen
        .lines()
        .find(|l| l.contains("You ─╮"))
        .unwrap_or_else(|| panic!("expected right-aligned 'You ─╮' bubble header:\n{screen}"));
    assert!(
        top_bubble_line.trim_start().starts_with("╭─"),
        "bubble must open with rounded top-left corner: {top_bubble_line}"
    );

    // At 200 cols, Comfortable layout uses full chat width with only subtle 2-col left / 3-col right padding.
    let prose_line = screen
        .lines()
        .find(|l| l.contains("design engineering details"))
        .expect("prose line");
    let left_pad = prose_line.chars().take_while(|c| *c == ' ').count();
    let trimmed_len = prose_line.trim().chars().count();
    assert_eq!(
        left_pad, 2,
        "expected subtle 2-col left padding (no giant centered margins) on 200-col terminal, got {left_pad}:\n{prose_line}"
    );
    assert!(
        (160..=195).contains(&trimmed_len),
        "expected full-width measure (~195 cols minus 2-3 col padding), got {trimmed_len}:\n{prose_line}"
    );
}

#[test]
fn code_card_copy_button_click_copies_exact_raw_code_and_markdown_card_renders() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

    let raw_sh = "git pull\ncargo install --path crates/capy-cli --locked";
    let body = format!(
        "Install:\n```sh\n{raw_sh}\n```\n\nNotes:\n```markdown\n## Heading\n- **Bold** `inline` [Capy](https://capy.ai)\n> Quote\n```"
    );
    let msg = sample_message("01M9V42CODE1", MessageSource::Assistant, &body, None);

    let mut state = AttachState::new("jam_code_v42", false, true);
    reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(sample_thread(None)),
            messages: vec![msg],
            subagents: Vec::new(),
            before_cursor: None,
        },
    );

    let theme = Theme::new(true, ColorSupport::TrueColor);
    let motion = MotionController::new(true);
    let mut term = Terminal::new(TestBackend::new(100, 32)).expect("term");
    term.draw(|f| {
        let _ = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("draw code cards");
    let screen = buffer_to_string(term.backend().buffer());
    assert!(
        screen.contains("│  sh") && screen.contains("⧉ Copy") && screen.contains("├───"),
        "expected two-zone sh code card with Copy button and divider:\n{screen}"
    );
    assert!(
        screen.contains("│  markdown") && screen.contains("## Heading"),
        "expected markdown code card:\n{screen}"
    );

    let (copy_rect, _) = state
        .layout
        .code_copy_buttons
        .iter()
        .find(|(_, code)| code == raw_sh)
        .cloned()
        .expect("sh code card copy button hit rect");

    let click_effects = reduce(
        &mut state,
        AttachAction::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: copy_rect.x + 1,
            row: copy_rect.y,
            modifiers: KeyModifiers::NONE,
        }),
    );
    assert!(
        click_effects.contains(&AttachEffect::CopyToClipboard(raw_sh.to_owned())),
        "clicking ⧉ Copy must copy exact raw unhighlighted code, got {click_effects:?}"
    );
    assert_eq!(
        state.status_toast.as_deref(),
        Some("Copied code block (2 lines)")
    );
}

#[test]
fn separate_image_caches_assign_strictly_distinct_global_kitty_ids() {
    use std::collections::HashSet;

    let png = tiny_png_bytes(32, 32);
    let mut chat_cache = ImageCache::new();
    let mut avatar_cache = ImageCache::new();

    chat_cache.insert_bytes("chat_img_1", &png);
    avatar_cache.insert_bytes("avatar:falcon:https://cdn.capy.ai/falcon.png", &png);

    let font = ratatui_image::FontSize::new(10, 20);
    let size_sidebar = ratatui::layout::Size::new(2, 1);
    let size_digest = ratatui::layout::Size::new(8, 4);
    let size_thumb = ratatui::layout::Size::new(8, 4);
    let size_lightbox = ratatui::layout::Size::new(24, 12);

    assert!(
        avatar_cache
            .get_or_encode_sliced(
                "avatar:falcon:https://cdn.capy.ai/falcon.png",
                ImageProtocol::Kitty,
                size_sidebar,
                font,
                false,
            )
            .is_some()
    );
    assert!(
        avatar_cache
            .get_or_encode_sliced(
                "avatar:falcon:https://cdn.capy.ai/falcon.png",
                ImageProtocol::Kitty,
                size_digest,
                font,
                false,
            )
            .is_some()
    );
    assert!(
        chat_cache
            .get_or_encode_sliced("chat_img_1", ImageProtocol::Kitty, size_thumb, font, false)
            .is_some()
    );
    assert!(
        chat_cache
            .get_or_encode_sliced(
                "chat_img_1",
                ImageProtocol::Kitty,
                size_lightbox,
                font,
                false,
            )
            .is_some()
    );

    let id_sidebar = avatar_cache
        .cached_kitty_id(
            "avatar:falcon:https://cdn.capy.ai/falcon.png",
            size_sidebar,
            false,
        )
        .expect("sidebar avatar Kitty ID");
    let id_digest = avatar_cache
        .cached_kitty_id(
            "avatar:falcon:https://cdn.capy.ai/falcon.png",
            size_digest,
            false,
        )
        .expect("digest avatar Kitty ID");
    let id_thumb = chat_cache
        .cached_kitty_id("chat_img_1", size_thumb, false)
        .expect("chat thumbnail Kitty ID");
    let id_lightbox = chat_cache
        .cached_kitty_id("chat_img_1", size_lightbox, false)
        .expect("chat lightbox Kitty ID");

    let all_ids = [id_sidebar, id_digest, id_thumb, id_lightbox];
    assert!(
        all_ids.iter().all(|&id| id > 0),
        "IDs must be non-zero: {all_ids:?}"
    );
    let unique: HashSet<u32> = all_ids.into_iter().collect();
    assert_eq!(
        unique.len(),
        4,
        "separate ImageCaches and distinct sizes must never share a Kitty image ID: {all_ids:?}"
    );
}

#[test]
fn consecutive_assistant_messages_across_tool_calls_deduplicate_captain_header() {
    let mut state = AttachState::new("jam_dedup", false, true);
    let mut cap_thread = sample_thread(None);
    cap_thread.captain = Some(capy_api::models::ThreadCaptain {
        jam_id: "jam_cap_falcon".to_owned(),
        name: "Falcon".to_owned(),
        avatar: None,
    });

    let messages = vec![
        sample_message(
            "01M9D_U1",
            MessageSource::User,
            "Audit the avatar bug",
            None,
        ),
        sample_message(
            "01M9D_A1",
            MessageSource::Assistant,
            "Inspecting ImageCache and Kitty ID allocation.",
            None,
        ),
        sample_message(
            "01M9D_T1",
            MessageSource::Tool,
            "rg next_kitty_id crates/",
            Some("bash"),
        ),
        sample_message(
            "01M9D_A2",
            MessageSource::Assistant,
            "Found the root cause: per-instance counters collide on i=1.",
            None,
        ),
        sample_message(
            "01M9D_T2",
            MessageSource::Tool,
            "cargo test --workspace",
            Some("bash"),
        ),
        sample_message(
            "01M9D_A3",
            MessageSource::Assistant,
            "Fixed with a process-wide AtomicU32 allocator.",
            None,
        ),
        sample_message("01M9D_U2", MessageSource::User, "Ship it!", None),
        sample_message(
            "01M9D_A4",
            MessageSource::Assistant,
            "Opening PR targeting main now.",
            None,
        ),
    ];

    reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(cap_thread),
            messages,
            subagents: Vec::new(),
            before_cursor: None,
        },
    );

    let theme = Theme::new(true, ColorSupport::TrueColor);
    let motion = MotionController::new(true);
    let mut term = Terminal::new(TestBackend::new(120, 42)).expect("term");
    term.draw(|f| {
        let _ = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("draw dedup transcript");
    let screen = buffer_to_string(term.backend().buffer());

    let header_count = screen.matches("● Falcon").count();
    assert_eq!(
        header_count, 2,
        "expected exactly 1 '● Falcon' header for the multi-tool run + 1 after the second User turn (got {header_count}):\n{screen}"
    );
    assert!(
        screen.contains("Found the root cause")
            && screen.contains("Fixed with a process-wide AtomicU32")
            && screen.contains("Opening PR targeting main now."),
        "all assistant chunks must still render:\n{screen}"
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn user_attachments_render_right_aligned_thumbnail_gallery_and_open_clickable_lightbox() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

    let mut state = AttachState::new("jam_gallery", false, true)
        .with_image_settings(ImageMode::Halfblocks, ImageConfig::for_tests());

    let mut user_msg = sample_message(
        "01M9GAL_U1",
        MessageSource::User,
        "Check these two screenshots:",
        None,
    );
    user_msg.attachments.push(sample_image_attachment(
        "file_shot_1",
        "before.png",
        "image/png",
        337_920.0,
    ));
    user_msg.attachments.push(sample_image_attachment(
        "file_shot_2",
        "after.png",
        "image/png",
        412_672.0,
    ));

    reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(sample_thread(None)),
            messages: vec![user_msg],
            subagents: Vec::new(),
            before_cursor: None,
        },
    );

    let png = tiny_png_bytes(60, 40);
    state.image_cache.insert_bytes("file_shot_1", &png);
    state.image_cache.insert_bytes("file_shot_2", &png);

    let theme = Theme::new(true, ColorSupport::TrueColor);
    let motion = MotionController::new(true);
    let mut term = Terminal::new(TestBackend::new(120, 34)).expect("term");
    let mut regions = widgets::FrameRegions::default();
    term.draw(|f| {
        regions = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("draw gallery");

    assert_eq!(
        state.layout.image_thumbnails.len(),
        2,
        "expected 2 clickable image thumbnail hit rects"
    );
    let t0 = state.layout.image_thumbnails[0].clone();
    let t1 = state.layout.image_thumbnails[1].clone();

    // Uniform 22x7 cards packed side-by-side on the same row with 2-col horizontal gap.
    assert_eq!(t0.rect.width, 22);
    assert_eq!(t0.rect.height, 7);
    assert_eq!(t1.rect.width, 22);
    assert_eq!(t1.rect.height, 7);
    assert_eq!(
        t0.rect.y, t1.rect.y,
        "cards must pack side-by-side on one row"
    );
    assert_eq!(
        t1.rect.x,
        t0.rect.right() + 2,
        "cards must have a 2-col gap between them"
    );

    // User message attachments align flush-right (NOT flush-left!).
    assert!(
        t0.rect.x > 60,
        "User attachments must be right-aligned on 120-col terminal, got x={}",
        t0.rect.x
    );
    assert_eq!(t0.file_id, "file_shot_1");
    assert_eq!(t1.file_id, "file_shot_2");
    assert_eq!(regions.excluded_rects.len(), 2);

    // Click thumbnail #0 -> opens ImageLightbox at index 0.
    reduce(
        &mut state,
        AttachAction::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: t0.rect.x + 2,
            row: t0.rect.y + 2,
            modifiers: KeyModifiers::NONE,
        }),
    );
    assert!(
        matches!(
            &state.modal,
            Some(ModalKind::ImageLightbox { attachments, index: 0 }) if attachments.len() == 2
        ),
        "clicking thumbnail must open ImageLightbox, got {:?}",
        state.modal
    );

    // Render with Lightbox open -> shows header, hides background thumbnails (only Lightbox image in excluded_rects).
    term.draw(|f| {
        regions = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("draw lightbox 1/2");
    let lb_screen = buffer_to_string(term.backend().buffer());
    assert!(
        lb_screen.contains("before.png") && lb_screen.contains("1/2"),
        "lightbox header must show active filename and 1/2:\n{lb_screen}"
    );
    assert!(
        lb_screen.contains("< Prev") && lb_screen.contains("Next >"),
        "lightbox footer must render navigation buttons:\n{lb_screen}"
    );
    assert_eq!(
        regions.excluded_rects.len(),
        1,
        "lightbox must occlude background thumbnails and register only the active lightbox image"
    );
    assert!(
        state.layout.modal_area.width >= 95 && state.layout.modal_area.height >= 26,
        "lightbox should size up to ~86% of 120x34 viewport, got {:?}",
        state.layout.modal_area
    );

    // Right arrow steps to index 1 (after.png · 2/2).
    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Right, KeyModifiers::NONE)),
    );
    assert!(matches!(
        &state.modal,
        Some(ModalKind::ImageLightbox { index: 1, .. })
    ));
    term.draw(|f| {
        let _ = widgets::render(f, &mut state, theme, &motion);
    })
    .expect("draw lightbox 2/2");
    let lb_screen2 = buffer_to_string(term.backend().buffer());
    assert!(
        lb_screen2.contains("after.png") && lb_screen2.contains("2/2"),
        "lightbox must advance to after.png (2/2):\n{lb_screen2}"
    );

    // Clicking the Prev button steps back to index 0.
    let prev_rect = state.layout.lightbox_prev;
    reduce(
        &mut state,
        AttachAction::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: prev_rect.x + 1,
            row: prev_rect.y,
            modifiers: KeyModifiers::NONE,
        }),
    );
    assert!(matches!(
        &state.modal,
        Some(ModalKind::ImageLightbox { index: 0, .. })
    ));

    // Esc closes the Lightbox cleanly.
    reduce(
        &mut state,
        AttachAction::Key(key(KeyCode::Esc, KeyModifiers::NONE)),
    );
    assert!(state.modal.is_none(), "Esc must close the Image Lightbox");
}
