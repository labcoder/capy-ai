//! Offline, deterministic contract tests for `capy tui` Mission Control.

use std::process::{Command, Stdio};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use capy_ai::term::osc7501::{OwnershipMode, StatusId, StatusRecord, StatusState, StatusTracker};
use capy_ai::term::osc7577::{encode_clear, encode_resume};
use capy_ai::term::{ColorSupport, OscPolicy};
use capy_ai::tui::images::{ImageConfig, ImageMode};
use capy_ai::tui::mission::keymap::{MissionFocus, MissionKeyAction, map_mission_key};
use capy_ai::tui::mission::state::{
    MissionAction, MissionEffect, MissionState, NarrowPane, reduce,
};
use capy_ai::tui::mission::tree::{TreeRow, captain_badges};
use capy_ai::tui::mission::{MissionView, view};
use capy_ai::tui::motion::MotionController;
use capy_ai::tui::osc_sync::build_tui_resume_command;
use capy_ai::tui::theme::Theme;
use capy_api::models::{
    Captain, CaptainAvatar, CaptainAvatarKind, CaptainDigest, CaptainDigestPath, DeliveryMode,
    Message, MessageSource, Thread, ThreadAsk, ThreadAskKind, ThreadCaptain, ThreadStatus,
    ThreadUsage,
};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;

fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent {
        code,
        modifiers,
        kind: KeyEventKind::Press,
        state: KeyEventState::empty(),
    }
}

fn sample_avatar() -> CaptainAvatar {
    CaptainAvatar {
        kind: CaptainAvatarKind::Preset,
        value: Some("falcon".to_owned()),
        background: Some("#112233".to_owned()),
        image: None,
        library: None,
    }
}

fn conv_ask(key: &str, text: &str) -> ThreadAsk {
    ThreadAsk {
        key: key.to_owned(),
        kind: ThreadAskKind::Conversation,
        request_kind: None,
        text: Some(text.to_owned()),
        cause_key: None,
    }
}

fn sample_usage(credits: f64) -> ThreadUsage {
    ThreadUsage {
        llm_credits: credits,
        vm_credits: 0.0,
        image_credits: 0.0,
        total_credits: credits,
    }
}

fn sample_captain(
    id: &str,
    name: &str,
    status: ThreadStatus,
    needs_you: bool,
    crew_needs_you: i64,
    crew_count: i64,
) -> Captain {
    Captain {
        id: id.to_owned(),
        name: name.to_owned(),
        avatar: Some(sample_avatar()),
        description: Some("Leads the crew".to_owned()),
        project_id: Some("proj_rexc".to_owned()),
        author_id: None,
        previous_author_id: None,
        title: Some(name.to_owned()),
        title_custom: false,
        status,
        archived: false,
        last_model_id: Some("google/gemini-4-neon".to_owned()),
        model_default: None,
        queued_at: None,
        linear_issue: None,
        pull_request_author: None,
        usage: sample_usage(1.25),
        created_at: "2026-12-10T00:00:00Z".to_owned(),
        updated_at: "2026-12-10T00:05:00Z".to_owned(),
        last_activity_at: None,
        has_unreads: false,
        mention_count: 0,
        owed: false,
        needs_you,
        ask: needs_you.then(|| ThreadAsk {
            key: "ask_cap".to_owned(),
            kind: ThreadAskKind::Conversation,
            request_kind: None,
            text: Some("Approve stack?".to_owned()),
            cause_key: None,
        }),
        crew_needs_you,
        participated: true,
        crew_mention_count: 0,
        captain: None,
        crew_count: Some(crew_count),
        member: true,
        subscribed: true,
        personal: false,
        visibility: None,
    }
}

fn sample_thread(
    id: &str,
    title: &str,
    status: ThreadStatus,
    captain: Option<(&str, &str)>,
    ask: Option<ThreadAsk>,
) -> Thread {
    let needs_you = ask.is_some();
    Thread {
        id: id.to_owned(),
        project_id: Some("proj_rexc".to_owned()),
        author_id: None,
        previous_author_id: None,
        title: Some(title.to_owned()),
        title_custom: false,
        status,
        archived: false,
        last_model_id: Some("anthropic/claude-sonnet-4-6".to_owned()),
        model_default: None,
        queued_at: None,
        linear_issue: None,
        pull_request_author: None,
        usage: sample_usage(2.5),
        created_at: "2026-12-10T00:00:00Z".to_owned(),
        updated_at: "2026-12-10T00:06:00Z".to_owned(),
        last_activity_at: None,
        has_unreads: false,
        mention_count: 0,
        owed: false,
        needs_you,
        ask,
        crew_needs_you: 0,
        participated: true,
        crew_mention_count: 0,
        captain: captain.map(|(cid, cname)| ThreadCaptain {
            jam_id: cid.to_owned(),
            name: cname.to_owned(),
            avatar: Some(sample_avatar()),
        }),
        crew_count: None,
        member: true,
        subscribed: true,
        personal: false,
        visibility: None,
    }
}

fn sample_message(id: &str, source: MessageSource, text: &str) -> Message {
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
        call_id: None,
        attachments: Vec::new(),
        references: Vec::new(),
        created_at: "2026-12-10T00:01:00Z".to_owned(),
    }
}

fn render_text(
    state: &mut MissionState,
    width: u16,
    height: u16,
) -> (String, view::MissionFrameRegions) {
    state.viewport_width = width;
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    let theme = Theme::new(true, ColorSupport::TrueColor);
    let motion = MotionController::new(true);
    let mut regions = view::MissionFrameRegions::default();
    terminal
        .draw(|frame| {
            regions = view::render(frame, state, theme, &motion);
        })
        .expect("render");
    (buffer_to_string(terminal.backend().buffer()), regions)
}

fn buffer_to_string(buf: &Buffer) -> String {
    let area = buf.area;
    let mut out = String::new();
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            if let Some(cell) = buf.cell((x, y)) {
                out.push_str(cell.symbol());
            }
        }
        out.push('\n');
    }
    out
}

#[test]
fn crew_tree_badge_math_never_double_counts_crew_needs_you() {
    let falcon = sample_captain(
        "jam_cap_falcon",
        "Falcon",
        ThreadStatus::Working,
        false,
        1,
        2,
    );
    let crew_ask = ThreadAsk {
        key: "ask_1".to_owned(),
        kind: ThreadAskKind::Conversation,
        request_kind: None,
        text: Some("Ready to ship?".to_owned()),
        cause_key: None,
    };
    let crew_1 = sample_thread(
        "jam_crew_1",
        "Implement Mission Control",
        ThreadStatus::Waiting,
        Some(("jam_cap_falcon", "Falcon")),
        Some(crew_ask),
    );
    let crew_2 = sample_thread(
        "jam_crew_2",
        "Audit release pipeline",
        ThreadStatus::Idle,
        Some(("jam_cap_falcon", "Falcon")),
        None,
    );

    // Unloaded crew: server crew_needs_you=1 + discovered crew_1(needs_you=true) => 1 (NEVER 2).
    let unloaded = captain_badges(&falcon, &[crew_1.clone(), crew_2.clone()], false);
    assert_eq!(unloaded.crew_needs_you, 1);
    assert_eq!(unloaded.total_attention, 1);
    assert_eq!(unloaded.crew_count, 2);

    // Loaded crew with Captain self needs_you=true: self(1) + crew(1) == 2 (never 3).
    let falcon_self_blocked = sample_captain(
        "jam_cap_falcon",
        "Falcon",
        ThreadStatus::Waiting,
        true,
        1,
        2,
    );
    let loaded = captain_badges(&falcon_self_blocked, &[crew_1, crew_2], true);
    assert_eq!(loaded.crew_needs_you, 1);
    assert_eq!(loaded.total_attention, 2);
}

#[test]
#[allow(clippy::too_many_lines)]
fn crew_tree_expand_collapse_renders_branches_and_deduplicates_captains() {
    let falcon = sample_captain(
        "jam_cap_falcon",
        "Falcon",
        ThreadStatus::Working,
        false,
        1,
        2,
    );
    let crew_1 = sample_thread(
        "jam_crew_1",
        "Implement Mission Control",
        ThreadStatus::Waiting,
        Some(("jam_cap_falcon", "Falcon")),
        Some(conv_ask("ask_1", "Ready to ship?")),
    );
    let crew_2 = sample_thread(
        "jam_crew_2",
        "Audit release",
        ThreadStatus::Idle,
        Some(("jam_cap_falcon", "Falcon")),
        None,
    );
    let standalone = sample_thread(
        "jam_solo_1",
        "Standalone task",
        ThreadStatus::Working,
        None,
        None,
    );
    let falcon_dup = sample_thread(
        "jam_cap_falcon",
        "Falcon",
        ThreadStatus::Working,
        None,
        None,
    );

    let mut state = MissionState::new(
        MissionView::Captains,
        Some("REXC · Rex Capy".to_owned()),
        true,
    );
    let init_fx = reduce(
        &mut state,
        MissionAction::SnapshotLoaded {
            captains: vec![falcon],
            threads: vec![falcon_dup, crew_1.clone(), crew_2.clone(), standalone],
        },
    );

    // Deduplication: Falcon is not duplicated into Standalone Threads.
    assert_eq!(state.tree.standalone.len(), 1);
    assert_eq!(state.summary().needs_you, 1);
    assert_eq!(state.summary().working, 2);
    assert_eq!(state.summary().idle, 1);

    // Initial load auto-expands the single most-recently-active Captain (Falcon) and
    // lazily requests its crew once, while leaving Standalone Threads collapsed.
    assert!(matches!(
        state.tree.selected_row(),
        Some(TreeRow::Captain { expanded: true, .. })
    ));
    assert!(!state.tree.standalone_expanded);
    assert!(init_fx.contains(&MissionEffect::LoadCaptainCrew("jam_cap_falcon".to_owned())));

    let _ = reduce(
        &mut state,
        MissionAction::CrewLoaded {
            captain_id: "jam_cap_falcon".to_owned(),
            crew: vec![crew_1, crew_2],
        },
    );

    let (screen, _) = render_text(&mut state, 100, 24);
    assert!(
        screen.contains("▾"),
        "expanded captain twisty missing:\n{screen}"
    );
    assert!(screen.contains("├─"), "crew tree branch missing:\n{screen}");
    assert!(screen.contains("└─"), "crew tree leaf missing:\n{screen}");
    assert!(
        screen.contains("!1"),
        "single attention badge expected (no double count):\n{screen}"
    );
    assert!(
        screen.contains("Standalone Threads (1)"),
        "standalone group missing:\n{screen}"
    );

    // Collapse Falcon back with Left -> hides crew rows; re-expand does not refetch loaded crew.
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Left, KeyModifiers::NONE)),
    );
    assert!(matches!(
        state.tree.selected_row(),
        Some(TreeRow::Captain {
            expanded: false,
            ..
        })
    ));
    let re_expand = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Right, KeyModifiers::NONE)),
    );
    assert!(!re_expand.contains(&MissionEffect::LoadCaptainCrew("jam_cap_falcon".to_owned())));
}

#[test]
fn focus_modal_composer_blocks_all_navigation_keys_and_ignores_release_events() {
    let guarded_chars = [
        '1', '2', '3', 'd', 's', 'r', 'j', 'k', 'q', 'b', 'o', '?', ':',
    ];
    for ch in guarded_chars {
        let ev = key(KeyCode::Char(ch), KeyModifiers::NONE);
        for view_kind in [
            MissionView::Captains,
            MissionView::Inbox,
            MissionView::Overview,
        ] {
            let act = map_mission_key(MissionFocus::Composer, view_kind, ev, false);
            assert_eq!(
                act,
                MissionKeyAction::ComposerInput(ev),
                "char `{ch}` leaked out of Composer in {view_kind:?}"
            );
        }
    }

    // Tab must stay inside Composer (never switch pane).
    let tab = key(KeyCode::Tab, KeyModifiers::NONE);
    assert_eq!(
        map_mission_key(MissionFocus::Composer, MissionView::Captains, tab, false),
        MissionKeyAction::ComposerInput(tab)
    );

    // Emacs Ctrl+D / Ctrl+K stay in Composer; Alt+D / F2 / Alt+M / F3 / Alt+X work safely.
    let ctrl_d = key(KeyCode::Char('d'), KeyModifiers::CONTROL);
    let ctrl_k = key(KeyCode::Char('k'), KeyModifiers::CONTROL);
    assert_eq!(
        map_mission_key(MissionFocus::Composer, MissionView::Captains, ctrl_d, false),
        MissionKeyAction::ComposerInput(ctrl_d)
    );
    assert_eq!(
        map_mission_key(MissionFocus::Composer, MissionView::Captains, ctrl_k, false),
        MissionKeyAction::ComposerInput(ctrl_k)
    );
    assert_eq!(
        map_mission_key(
            MissionFocus::Composer,
            MissionView::Captains,
            key(KeyCode::Char('d'), KeyModifiers::ALT),
            false,
        ),
        MissionKeyAction::CycleDelivery
    );
    assert_eq!(
        map_mission_key(
            MissionFocus::Composer,
            MissionView::Captains,
            key(KeyCode::F(3), KeyModifiers::NONE),
            false,
        ),
        MissionKeyAction::OpenModelPicker
    );

    // Kitty key-release events are always Noop.
    let release = KeyEvent {
        code: KeyCode::Char('q'),
        modifiers: KeyModifiers::NONE,
        kind: KeyEventKind::Release,
        state: KeyEventState::empty(),
    };
    assert_eq!(
        map_mission_key(MissionFocus::Sidebar, MissionView::Captains, release, false),
        MissionKeyAction::Noop
    );

    // End-to-end state check: typing "12dsrjkq" in Composer keeps view/quit/digest untouched.
    let mut state = MissionState::new(MissionView::Captains, None, true);
    let mut fx = Vec::new();
    state.activate_thread("jam_t1", &mut fx);
    state.focus = MissionFocus::Composer;
    for ch in "12dsrjkq".chars() {
        let _ = reduce(
            &mut state,
            MissionAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    assert!(!state.should_quit);
    assert_eq!(state.view, MissionView::Captains);
    assert!(!state.digest.open);
    assert_eq!(state.chat.as_ref().unwrap().composer.lines()[0], "12dsrjkq");
}

#[test]
fn narrow_viewport_collapses_single_column_at_50x18_and_40x14() {
    let falcon = sample_captain(
        "jam_cap_falcon",
        "Falcon",
        ThreadStatus::Working,
        false,
        0,
        0,
    );
    let mut state = MissionState::new(MissionView::Captains, Some("REXC".to_owned()), true);
    state.viewport_width = 50;
    let _ = reduce(
        &mut state,
        MissionAction::SnapshotLoaded {
            captains: vec![falcon],
            threads: vec![],
        },
    );

    // Starts in single-column List pane at 50x18.
    assert!(state.is_narrow());
    assert_eq!(state.narrow_pane, NarrowPane::List);
    let (list_screen, _) = render_text(&mut state, 50, 18);
    assert!(
        list_screen.contains("Captains & Crew"),
        "list screen:\n{list_screen}"
    );
    assert!(
        !list_screen.contains("Transcript"),
        "chat must stay hidden in List pane:\n{list_screen}"
    );

    // Enter opens live Chat and switches to NarrowPane::Chat.
    let open_fx = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert!(open_fx.contains(&MissionEffect::FocusThread("jam_cap_falcon".to_owned())));
    assert_eq!(state.narrow_pane, NarrowPane::Chat);
    assert_eq!(state.focus, MissionFocus::Transcript);

    let _ = reduce(
        &mut state,
        MissionAction::ThreadLoaded {
            thread_id: "jam_cap_falcon".to_owned(),
            thread: Box::new(sample_thread(
                "jam_cap_falcon",
                "Falcon",
                ThreadStatus::Idle,
                None,
                None,
            )),
            messages: vec![sample_message(
                "01JMSG0001",
                MessageSource::Assistant,
                "All green.",
            )],
            subagents: vec![],
            before_cursor: None,
        },
    );

    let (chat_screen, _) = render_text(&mut state, 50, 18);
    assert!(
        chat_screen.contains("All green."),
        "chat screen:\n{chat_screen}"
    );
    assert!(
        !chat_screen.contains("Captains & Crew"),
        "tree must stay hidden in Chat pane:\n{chat_screen}"
    );

    // Esc returns cleanly to List pane.
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Esc, KeyModifiers::NONE)),
    );
    assert_eq!(state.narrow_pane, NarrowPane::List);
    assert_eq!(state.focus, MissionFocus::Sidebar);

    // Enter -> Chat, then `b` also returns cleanly to List pane; verify 40x14 zero-panic floor.
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    let (tiny_chat, _) = render_text(&mut state, 40, 14);
    assert!(tiny_chat.contains("All green."));
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('b'), KeyModifiers::NONE)),
    );
    assert_eq!(state.narrow_pane, NarrowPane::List);
    let (tiny_list, _) = render_text(&mut state, 40, 14);
    assert!(tiny_list.contains("Falcon"));
}

#[test]
fn needs_you_inbox_inline_reply_honest_refresh_state() {
    let falcon = sample_captain("jam_cap_falcon", "Falcon", ThreadStatus::Idle, false, 0, 0);
    let conv_thread = sample_thread(
        "jam_ask_conv",
        "Review architecture",
        ThreadStatus::Waiting,
        Some(("jam_cap_falcon", "Falcon")),
        Some(conv_ask("k1", "Approve Option A?\x1b[31m")),
    );
    let idle_thread = sample_thread("jam_idle_ok", "Idle thread", ThreadStatus::Idle, None, None);

    let mut state = MissionState::new(MissionView::Inbox, None, true);
    let _ = reduce(
        &mut state,
        MissionAction::SnapshotLoaded {
            captains: vec![falcon],
            threads: vec![conv_thread, idle_thread],
        },
    );

    // Only needsYou==true threads appear (idle thread excluded).
    assert_eq!(state.inbox_items().len(), 1);

    // Item 0 (Conversation): inline reply sends POST /threads/{id}/message and shows honest refreshing state.
    let (inbox_screen, _) = render_text(&mut state, 100, 24);
    assert!(
        inbox_screen.contains("Approve Option A?"),
        "sanitized ask missing:\n{inbox_screen}"
    );
    assert!(
        !inbox_screen.contains("\x1b["),
        "raw ANSI escaped into buffer"
    );
    assert!(
        inbox_screen.contains("Falcon"),
        "captain name missing:\n{inbox_screen}"
    );

    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('i'), KeyModifiers::NONE)),
    );
    assert_eq!(state.focus, MissionFocus::Composer);
    for ch in "Yes, ship A".chars() {
        let _ = reduce(
            &mut state,
            MissionAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    let send_fx = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert!(send_fx.iter().any(|e| matches!(
        e,
        MissionEffect::SendInboxReply {
            thread_id,
            text,
            delivery: DeliveryMode::Steer,
            ..
        } if thread_id == "jam_ask_conv" && text == "Yes, ship A"
    )));

    // After InboxReplySent, item stays visible showing "Reply sent — refreshing…".
    let refresh_fx = reduce(
        &mut state,
        MissionAction::InboxReplySent {
            thread_id: "jam_ask_conv".to_owned(),
            receipt_id: "msg_12345678".to_owned(),
        },
    );
    assert!(refresh_fx.contains(&MissionEffect::RefreshThread("jam_ask_conv".to_owned())));
    let (refreshing_screen, _) = render_text(&mut state, 100, 24);
    assert!(
        refreshing_screen.contains("Reply sent — refreshing…"),
        "honest refreshing banner missing:\n{refreshing_screen}"
    );

    // Once ThreadRefreshed confirms needsYou == false, item drops out of Inbox cleanly.
    let cleared = sample_thread(
        "jam_ask_conv",
        "Review architecture",
        ThreadStatus::Working,
        Some(("jam_cap_falcon", "Falcon")),
        None,
    );
    let _ = reduce(
        &mut state,
        MissionAction::ThreadRefreshed {
            thread_id: "jam_ask_conv".to_owned(),
            thread: Box::new(cleared),
        },
    );
    assert_eq!(state.inbox_items().len(), 0);
}

#[test]
fn needs_you_inbox_renders_all_non_conversation_gates_and_jumps_to_chat() {
    let gate_kinds = [
        ("jam_ask_env", ThreadAskKind::Environment, "Env Gate"),
        ("jam_ask_mcp", ThreadAskKind::Mcp, "MCP Gate"),
        ("jam_ask_credits", ThreadAskKind::Credits, "Credits Gate"),
        ("jam_ask_desktop", ThreadAskKind::Desktop, "Desktop Gate"),
        ("jam_ask_feedback", ThreadAskKind::Feedback, "Feedback Gate"),
        ("jam_ask_term", ThreadAskKind::Terminal, "Terminal Gate"),
        (
            "jam_ask_custom",
            ThreadAskKind::Unknown("custom_gate".to_owned()),
            "Gate (custom_gate)",
        ),
    ];

    let threads: Vec<Thread> = gate_kinds
        .iter()
        .map(|(id, kind, _)| {
            sample_thread(
                id,
                id,
                ThreadStatus::Waiting,
                None,
                Some(ThreadAsk {
                    key: format!("key_{id}"),
                    kind: kind.clone(),
                    request_kind: None,
                    text: None,
                    cause_key: None,
                }),
            )
        })
        .collect();

    let mut state = MissionState::new(MissionView::Inbox, None, true);
    let _ = reduce(
        &mut state,
        MissionAction::SnapshotLoaded {
            captains: vec![],
            threads,
        },
    );

    // Verify every non-conversation gate renders its exact badge + OSC 8 link + `o` open fallback.
    for (idx, (id, _, expected_badge)) in gate_kinds.iter().enumerate() {
        state.inbox_cursor = idx;
        let (screen, regions) = render_text(&mut state, 100, 24);
        assert!(
            screen.contains(expected_badge),
            "missing `{expected_badge}` for {id}:\n{screen}"
        );
        assert!(
            regions
                .links
                .iter()
                .any(|l| l.url == format!("https://capy.ai/thread/{id}")),
            "missing OSC 8 link for {id}"
        );
        let open_fx = reduce(
            &mut state,
            MissionAction::Key(key(KeyCode::Char('o'), KeyModifiers::NONE)),
        );
        assert!(open_fx.contains(&MissionEffect::OpenUrl(format!(
            "https://capy.ai/thread/{id}"
        ))));
    }

    // Pressing Enter on an Inbox item jumps straight into View 1 live Chat for that thread.
    state.inbox_cursor = 0;
    let jump_fx = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert_eq!(state.view, MissionView::Captains);
    assert_eq!(state.active_thread_id.as_deref(), Some("jam_ask_env"));
    assert!(jump_fx.contains(&MissionEffect::FocusThread("jam_ask_env".to_owned())));
}

#[test]
fn digest_inspector_renders_markdown_handles_empty_and_respects_reduced_motion() {
    let falcon = sample_captain("jam_cap_falcon", "Falcon", ThreadStatus::Idle, false, 0, 0);
    let mut state = MissionState::new(MissionView::Captains, None, true);
    let _ = reduce(
        &mut state,
        MissionAction::SnapshotLoaded {
            captains: vec![falcon],
            threads: vec![],
        },
    );

    // Press `d` -> opens Digest inspector, requests lazy fetch and drawer motion.
    let open_fx = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('d'), KeyModifiers::NONE)),
    );
    assert!(state.digest.open);
    assert_eq!(state.focus, MissionFocus::Digest);
    assert!(open_fx.contains(&MissionEffect::LoadCaptainDigest(
        "jam_cap_falcon".to_owned()
    )));
    assert!(open_fx.contains(&MissionEffect::TriggerDrawerMotion));

    // Empty digest renders gracefully.
    let _ = reduce(
        &mut state,
        MissionAction::DigestLoaded {
            captain_id: "jam_cap_falcon".to_owned(),
            digest: CaptainDigest {
                path: Some(CaptainDigestPath::Notes),
                markdown: None,
                updated_at: None,
            },
        },
    );
    let (empty_screen, _) = render_text(&mut state, 110, 24);
    assert!(
        empty_screen.contains("No digest available for") && empty_screen.contains("Falcon yet."),
        "{empty_screen}"
    );

    // Markdown digest renders heading + OSC 8 link.
    let _ = reduce(
        &mut state,
        MissionAction::DigestLoaded {
            captain_id: "jam_cap_falcon".to_owned(),
            digest: CaptainDigest {
                path: Some(CaptainDigestPath::Digest),
                markdown: Some(
                    "# Overnight Plan\nSee https://capy.ai/docs for details.".to_owned(),
                ),
                updated_at: Some("2026-12-10T07:00:00Z".to_owned()),
            },
        },
    );
    let (md_screen, regions) = render_text(&mut state, 110, 24);
    assert!(md_screen.contains("DIGEST.md"), "{md_screen}");
    assert!(md_screen.contains("Overnight Plan"), "{md_screen}");
    assert!(
        regions
            .links
            .iter()
            .any(|l| l.url == "https://capy.ai/docs")
    );

    // Motion controller: 150ms drawer motion runs when enabled, pauses on FocusLost & reduced motion.
    let mut motion = MotionController::new(false);
    motion.trigger_drawer_open();
    assert!(motion.next_tick().is_some());
    motion.set_focused(false);
    assert!(motion.next_tick().is_none(), "FocusLost must pause timers");

    let mut reduced = MotionController::new(true);
    reduced.trigger_drawer_open();
    assert!(
        reduced.next_tick().is_none(),
        "--reduced-motion must stay 0 FPS"
    );
    let _ = Duration::from_millis(150);
}

#[test]
fn mission_osc7501_is_root_only_and_osc7577_resumes_and_clears() {
    let falcon = sample_captain(
        "jam_cap_falcon",
        "Falcon",
        ThreadStatus::Working,
        false,
        1,
        2,
    );
    let blocked_crew = sample_thread(
        "jam_crew_1",
        "Needs approval",
        ThreadStatus::Waiting,
        Some(("jam_cap_falcon", "Falcon")),
        Some(ThreadAsk {
            key: "a1".to_owned(),
            kind: ThreadAskKind::Conversation,
            request_kind: None,
            text: Some("Sensitive secret prompt".to_owned()),
            cause_key: None,
        }),
    );
    let idle_crew = sample_thread(
        "jam_crew_2",
        "Done task",
        ThreadStatus::Idle,
        Some(("jam_cap_falcon", "Falcon")),
        None,
    );

    let mut state = MissionState::new(MissionView::Captains, Some("REXC".to_owned()), true);
    let _ = reduce(
        &mut state,
        MissionAction::SnapshotLoaded {
            captains: vec![falcon],
            threads: vec![blocked_crew, idle_crew],
        },
    );

    // Dashboard mode enforces root-only OSC 7501 even if children were passed.
    let root = state.summary().to_osc7501_record();
    assert!(root.id.is_none());
    assert_eq!(root.state, StatusState::Blocked);
    let mut tracker = StatusTracker::new(OwnershipMode::Dashboard, OscPolicy::enabled());
    let fake_child = StatusRecord::child(
        StatusId::parse("thread/jam_crew_1").unwrap(),
        StatusState::Working,
    );
    let emitted = tracker.sync(&root, &[fake_child]).expect("sync");
    assert_eq!(emitted.len(), 1, "only root record may be emitted");
    assert_eq!(tracker.active_count(), 1);
    assert!(
        !emitted[0].contains(":id="),
        "root-only OSC 7501 must not emit child id: {}",
        emitted[0]
    );
    assert!(
        !emitted[0].contains("Sensitive"),
        "never leak ask body into OSC 7501"
    );

    let expected_title = STANDARD.encode("capy tui: 1 needs you · 1 working · 1 idle");
    assert!(
        emitted[0].contains(&format!("title={expected_title}")),
        "{}",
        emitted[0]
    );
    assert_eq!(
        tracker.clear_all().as_deref(),
        Some("\x1b]7501;state=clear\x1b\\")
    );

    // OSC 7577 resume for `capy tui --project REXC` and clear on exit (honors --no-osc).
    let resume = build_tui_resume_command(Some("REXC"), true, false, OscPolicy::enabled());
    let argv = resume.to_argv().expect("argv");
    assert_eq!(
        argv,
        vec!["capy", "tui", "--project", "REXC", "--reduced-motion"]
    );
    let sample_cwd = if cfg!(windows) { r"C:\tmp" } else { "/tmp" };

    let seq = encode_resume(
        4242,
        1_765_350_000,
        &resume,
        Some(sample_cwd),
        "tok123",
        OscPolicy::enabled(),
    )
    .expect("encode")
    .expect("some");
    assert!(seq.starts_with("\x1b]7577;pid=4242:time=1765350000:argv="));
    assert!(seq.contains(":mac="));

    let disabled = encode_resume(
        4242,
        1_765_350_000,
        &resume,
        Some(sample_cwd),
        "tok123",
        OscPolicy::disabled(),
    )
    .expect("disabled");
    assert!(disabled.is_none());

    let cleared = encode_clear(4242, 1_765_350_001, "tok123", OscPolicy::enabled())
        .expect("clear")
        .expect("some");
    assert!(cleared.contains(":clear=1:mac="));
}

#[test]
fn instant_thread_switch_swaps_preview_and_drops_stale_stream_frames() {
    use capy_api::stream::{RawSseFrame, StreamEvent, StreamFrame};

    let t1 = sample_thread("jam_t1", "First thread", ThreadStatus::Working, None, None);
    let t2 = sample_thread("jam_t2", "Second thread", ThreadStatus::Idle, None, None);

    let mut state = MissionState::new(MissionView::Captains, None, true);
    let _ = reduce(
        &mut state,
        MissionAction::SnapshotLoaded {
            captains: vec![],
            threads: vec![t1, t2],
        },
    );

    let mut fx = Vec::new();
    state.activate_thread("jam_t1", &mut fx);
    assert_eq!(state.active_thread_id.as_deref(), Some("jam_t1"));
    assert_eq!(fx, vec![MissionEffect::FocusThread("jam_t1".to_owned())]);

    // Instant 0ms switch to t2 pre-seeds title immediately and emits FocusThread(t2).
    fx.clear();
    state.activate_thread("jam_t2", &mut fx);
    assert_eq!(state.active_thread_id.as_deref(), Some("jam_t2"));
    assert_eq!(fx, vec![MissionEffect::FocusThread("jam_t2".to_owned())]);
    assert_eq!(
        state
            .chat
            .as_ref()
            .and_then(|c| c.thread.as_ref())
            .and_then(|t| t.title.as_deref()),
        Some("Second thread")
    );

    // Late SSE frame belonging to previous thread t1 is strictly ignored.
    let stale_msg = sample_message("01JSTALE0001", MessageSource::Assistant, "STALE_FROM_T1");
    let stale_frame = StreamFrame {
        raw: RawSseFrame {
            event: "transcript".to_owned(),
            id: Some(stale_msg.id.clone()),
            data: String::new(),
        },
        event: StreamEvent::Transcript(Box::new(stale_msg)),
    };
    let _ = reduce(
        &mut state,
        MissionAction::ThreadStreamFrames {
            thread_id: "jam_t1".to_owned(),
            frames: vec![stale_frame],
        },
    );
    assert!(
        state.chat.as_ref().unwrap().reducer.messages().is_empty(),
        "stale frame from previous thread must not leak into new thread transcript"
    );
}

#[test]
fn cli_tui_guardrails_reject_non_tty_json_and_zero_timeout() {
    let bin = env!("CARGO_BIN_EXE_capy");

    let non_tty = Command::new(bin)
        .args(["tui"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("spawn capy tui");
    assert_eq!(non_tty.status.code(), Some(2));

    let json_flag = Command::new(bin)
        .args(["tui", "--json"])
        .stdin(Stdio::null())
        .output()
        .expect("spawn capy tui --json");
    assert_eq!(json_flag.status.code(), Some(2));

    let bad_timeout = Command::new(bin)
        .args(["--timeout", "0", "tui"])
        .stdin(Stdio::null())
        .output()
        .expect("spawn capy --timeout 0 tui");
    assert_eq!(bad_timeout.status.code(), Some(2));
}

#[test]
#[allow(clippy::too_many_lines)]
fn mission_control_renders_inline_png_protects_excluded_rects_and_cycles_g_in_nav_only() {
    use capy_ai::tui::motion::MotionRegions;
    use capy_api::models::{MessageAttachment, MessageAttachmentFile};

    let mut img = image::RgbaImage::new(40, 20);
    for y in 0..20 {
        for x in 0..40 {
            let px = if y < 10 {
                image::Rgba([250, 240, 240, 255])
            } else {
                image::Rgba([20, 40, 140, 255])
            };
            img.put_pixel(x, y, px);
        }
    }
    let mut png_buf = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut png_buf, image::ImageFormat::Png)
        .expect("encode png");
    let png = png_buf.into_inner();

    let t1 = sample_thread("jam_img_t1", "Image Thread", ThreadStatus::Idle, None, None);
    let mut state = MissionState::new(MissionView::Captains, None, true)
        .with_image_settings(ImageMode::Halfblocks, ImageConfig::for_tests());

    let _ = reduce(
        &mut state,
        MissionAction::SnapshotLoaded {
            captains: vec![],
            threads: vec![t1],
        },
    );
    let mut fx = Vec::new();
    state.activate_thread("jam_img_t1", &mut fx);

    let mut msg = sample_message(
        "01JIMG0001",
        MessageSource::Assistant,
        "Screenshot attached:",
    );
    msg.attachments.push(MessageAttachment {
        file: MessageAttachmentFile {
            file_id: "file_mission_png".to_owned(),
            name: "mission.png".to_owned(),
            media_type: "image/png".to_owned(),
            size_bytes: 512.0,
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

    let _ = reduce(
        &mut state,
        MissionAction::ThreadLoaded {
            thread_id: "jam_img_t1".to_owned(),
            thread: Box::new(sample_thread(
                "jam_img_t1",
                "Image Thread",
                ThreadStatus::Idle,
                None,
                None,
            )),
            messages: vec![msg],
            subagents: Vec::new(),
            before_cursor: None,
        },
    );

    state
        .chat
        .as_mut()
        .unwrap()
        .image_cache
        .insert_bytes("file_mission_png", &png);

    let mut term = Terminal::new(TestBackend::new(120, 36)).expect("term");
    let theme = Theme::new(true, ColorSupport::TrueColor);
    let mut motion = MotionController::new(false);
    motion.set_streaming(true);
    motion.trigger_drawer_open();

    let mut regions = view::MissionFrameRegions::default();
    term.draw(|frame| {
        regions = view::render(frame, &mut state, theme, &motion);
        assert!(
            !regions.excluded_rects.is_empty(),
            "capy tui chat must report rendered image Rects into excluded_rects"
        );
        let img_rect = regions.excluded_rects[0];
        let full_area = frame.area();
        let buf = frame.buffer_mut();
        let before: Vec<_> = (img_rect.y..img_rect.bottom())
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

        let after: Vec<_> = (img_rect.y..img_rect.bottom())
            .flat_map(|y| (img_rect.x..img_rect.right()).map(move |x| (x, y)))
            .map(|(x, y)| buf.cell((x, y)).unwrap().clone())
            .collect();
        assert_eq!(before, after);
    })
    .expect("draw mission");

    let rendered = buffer_to_string(term.backend().buffer());
    assert!(rendered.contains('▀'));

    // Runtime 'g' cycles in Navigation focus and propagates to chat, while inert in Composer.
    assert_eq!(state.image_mode, ImageMode::Halfblocks);
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('g'), KeyModifiers::NONE)),
    );
    assert_eq!(state.image_mode, ImageMode::Off);
    assert_eq!(state.chat.as_ref().unwrap().image_mode, ImageMode::Off);

    // Focus Composer and press 'g': must type literal 'g'.
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('i'), KeyModifiers::NONE)),
    );
    assert_eq!(state.focus, MissionFocus::Composer);
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('g'), KeyModifiers::NONE)),
    );
    assert_eq!(state.image_mode, ImageMode::Off);
    assert_eq!(state.chat.as_ref().unwrap().composer.lines(), &["g"]);
}

#[test]
#[allow(clippy::too_many_lines)]
fn overview_view_lazy_loads_handles_403_balance_and_renders_wide_and_narrow() {
    use capy_ai::tui::mission::overview::UsageBalanceStatus;
    use capy_api::models::{
        Issue, IssuePriority, IssueState, IssueStateRef, IssueStateType, Project, ProjectRepo,
        ProjectRepoMode, Visibility,
    };

    let falcon = sample_captain(
        "jam_cap_falcon",
        "Falcon",
        ThreadStatus::Working,
        false,
        1,
        1,
    );
    let crew_thread = sample_thread(
        "jam_crew_1",
        "Build overview",
        ThreadStatus::Waiting,
        Some(("jam_cap_falcon", "Falcon")),
        Some(conv_ask("ask_1", "Ready?")),
    );

    let mut state = MissionState::new(
        MissionView::Captains,
        Some("REXC · Rex Capy".to_owned()),
        true,
    );
    let _ = reduce(
        &mut state,
        MissionAction::SnapshotLoaded {
            captains: vec![falcon],
            threads: vec![crew_thread],
        },
    );

    // Pressing '3' enters View 3 and triggers lazy LoadOverview exactly once.
    let enter_fx = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('3'), KeyModifiers::NONE)),
    );
    assert_eq!(state.view, MissionView::Overview);
    assert!(enter_fx.contains(&MissionEffect::LoadOverview));

    // Switching back to '1' and returning to '3' does NOT re-fetch (zero polling storms).
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('1'), KeyModifiers::NONE)),
    );
    let reenter_fx = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('3'), KeyModifiers::NONE)),
    );
    assert!(!reenter_fx.contains(&MissionEffect::LoadOverview));

    // Explicit 'r' in View 3 DOES refresh Overview + snapshot.
    let refresh_fx = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('r'), KeyModifiers::NONE)),
    );
    assert!(refresh_fx.contains(&MissionEffect::LoadOverview));
    assert!(refresh_fx.contains(&MissionEffect::RefreshSnapshot));

    let projects = vec![Project {
        id: "proj_rexc".to_owned(),
        name: "Rex Capy".to_owned(),
        description: None,
        code: "REXC".to_owned(),
        visibility: Visibility::Org,
        repos: vec![ProjectRepo {
            repo_full_name: "labcoder/capy-ai".to_owned(),
            base_branch: "main".to_owned(),
            mode: ProjectRepoMode::Primary,
        }],
        created_at: "2026-12-01T00:00:00Z".to_owned(),
        updated_at: "2026-12-10T00:00:00Z".to_owned(),
    }];
    let issue_states = vec![
        IssueState {
            id: "st_prog".to_owned(),
            name: "In progress".to_owned(),
            kind: IssueStateType::Open,
            icon: "half".to_owned(),
            color: "blue".to_owned(),
            is_default: false,
        },
        IssueState {
            id: "st_todo".to_owned(),
            name: "Todo".to_owned(),
            kind: IssueStateType::Open,
            icon: "empty".to_owned(),
            color: "gray".to_owned(),
            is_default: true,
        },
    ];
    let open_issues = vec![Issue {
        id: "iss_1".to_owned(),
        code: "OSC-1608".to_owned(),
        number: 1608,
        project_id: "proj_rexc".to_owned(),
        title: "Snapshot Project Overview".to_owned(),
        state: IssueStateRef {
            id: "st_prog".to_owned(),
            name: "In progress".to_owned(),
            kind: IssueStateType::Open,
        },
        priority: IssuePriority::High,
        due_at: None,
        parent_id: None,
        visibility: Some(Visibility::Org),
        assignees: vec![],
        labels: vec![],
        sub_issue_count: 0,
        closed_sub_issue_count: 0,
        open_blocker_count: 0,
        created_at: "2026-12-10T00:00:00Z".to_owned(),
        updated_at: "2026-12-10T07:00:00Z".to_owned(),
        closed_at: None,
    }];

    // Load Overview with Forbidden (403) balance: view must render cleanly with "unavailable (403)".
    let _ = reduce(
        &mut state,
        MissionAction::OverviewLoaded {
            projects,
            issue_states,
            open_issues,
            balance: UsageBalanceStatus::Forbidden,
        },
    );

    let (wide, _) = render_text(&mut state, 110, 24);
    assert!(wide.contains("[3] Overview"), "wide:\n{wide}");
    assert!(wide.contains("unavailable (403)"), "wide:\n{wide}");
    assert!(wide.contains("REXC"), "wide:\n{wide}");
    assert!(wide.contains("In progress (1)"), "wide:\n{wide}");
    assert!(wide.contains("Todo (0)"), "wide:\n{wide}");
    assert!(wide.contains("OSC-1608"), "wide:\n{wide}");

    let (narrow, _) = render_text(&mut state, 50, 18);
    assert!(narrow.contains("[3] Over"), "narrow:\n{narrow}");
    assert!(narrow.contains("unavailable (403)"), "narrow:\n{narrow}");
    assert!(narrow.contains("REXC"), "narrow:\n{narrow}");
    assert!(narrow.contains("OSC-1608"), "narrow:\n{narrow}");
}

#[test]
fn mission_density_toggle_borderless_split_and_inbox_backslash_newline() {
    use capy_ai::config::UiDensity;

    let falcon = sample_captain(
        "jam_cap_falcon",
        "Falcon",
        ThreadStatus::Working,
        false,
        0,
        0,
    );
    let eagle = sample_captain("jam_cap_eagle", "Eagle", ThreadStatus::Idle, false, 0, 0);
    let ask_thread = sample_thread(
        "jam_ask_nl",
        "Reply test",
        ThreadStatus::Waiting,
        None,
        Some(conv_ask("ask_nl", "Write two lines")),
    );

    let mut state = MissionState::new(MissionView::Captains, None, true);
    assert_eq!(state.density, UiDensity::Comfortable);
    let _ = reduce(
        &mut state,
        MissionAction::SnapshotLoaded {
            captains: vec![falcon, eagle],
            threads: vec![ask_thread],
        },
    );
    let mut fx = Vec::new();
    state.activate_thread("jam_cap_falcon", &mut fx);

    // Wide split renders borderless panes separated by a single hairline (no touching boxes).
    let (wide_comf, _) = render_text(&mut state, 120, 28);
    assert!(
        !wide_comf.contains("╮╭"),
        "must not render double touching boxes:\n{wide_comf}"
    );
    assert!(
        wide_comf.contains('│'),
        "must render vertical hairline divider:\n{wide_comf}"
    );

    // Toggle density via Mission Command Palette -> updates MissionState & active chat.
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char(':'), KeyModifiers::NONE)),
    );
    for ch in "density".chars() {
        let _ = reduce(
            &mut state,
            MissionAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert_eq!(state.density, UiDensity::Compact);
    assert_eq!(state.chat.as_ref().unwrap().density, UiDensity::Compact);

    // Switch to Inbox (2), focus inline reply (i), test backslash + Enter multiline continuation.
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('2'), KeyModifiers::NONE)),
    );
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('i'), KeyModifiers::NONE)),
    );
    assert_eq!(state.focus, MissionFocus::Composer);
    for ch in r"line1\".chars() {
        let _ = reduce(
            &mut state,
            MissionAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    let nl_fx = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert!(
        nl_fx.is_empty(),
        "backslash+Enter in Inbox reply must not submit"
    );
    assert_eq!(state.inbox_composer.lines(), &["line1", ""]);

    for ch in "line2".chars() {
        let _ = reduce(
            &mut state,
            MissionAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    let send_fx = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert!(send_fx.iter().any(|e| matches!(
        e,
        MissionEffect::SendInboxReply { text, .. } if text == "line1\nline2"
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

#[test]
#[allow(clippy::too_many_lines)]
fn mission_mouse_hit_testing_tabs_sidebar_glyph_composer_inbox_slash_and_models() {
    let mut state = MissionState::new(MissionView::Captains, Some("REXC".to_owned()), true);
    let falcon = sample_captain(
        "jam_cap_falcon",
        "Falcon",
        ThreadStatus::Working,
        false,
        1,
        1,
    );
    let eagle = sample_captain("jam_cap_eagle", "Eagle", ThreadStatus::Idle, false, 0, 1);
    let crew_thread = sample_thread(
        "jam_crew_1",
        "Ship V3.2",
        ThreadStatus::Working,
        Some(("jam_cap_falcon", "Falcon")),
        Some(conv_ask("ask_1", "Confirm launch?")),
    );
    let _ = reduce(
        &mut state,
        MissionAction::SnapshotLoaded {
            captains: vec![falcon, eagle],
            threads: vec![crew_thread],
        },
    );
    let _ = reduce(
        &mut state,
        MissionAction::ModelsLoaded(capy_api::models::ModelListResponse {
            items: vec![capy_api::models::ModelEntry {
                id: "google/gemini-4-hydrogen".to_owned(),
                name: "Gemini 4 Hydrogen".to_owned(),
                billing: "Capy API".to_owned(),
                route: capy_api::models::ModelRoute::Capy,
                reasoning_modes: vec![capy_api::models::ReasoningMode::High],
                fast: true,
                pro: false,
                ultrafast: false,
            }],
            default: None,
            default_model: Some("google/gemini-4-hydrogen".to_owned()),
        }),
    );

    let mut fx = Vec::new();
    let _ = state.tree.expand_captain("jam_cap_falcon");
    state.activate_thread("jam_cap_falcon", &mut fx);

    let theme = Theme::new(false, ColorSupport::None);
    let motion = MotionController::new(true);
    let mut term = Terminal::new(TestBackend::new(120, 30)).expect("test term");
    term.draw(|f| {
        let _ = view::render(f, &mut state, theme, &motion);
    })
    .expect("draw mission");

    // 1. Click Eagle row body (not selected yet) -> selects Eagle & opens Eagle chat.
    let eagle_hit = state
        .layout
        .tree_rows
        .iter()
        .find(|h| {
            matches!(
                state.tree.rows().get(h.row_idx),
                Some(TreeRow::Captain { captain_id, .. }) if captain_id == "jam_cap_eagle"
            )
        })
        .copied()
        .expect("eagle row hit");
    let _ = reduce(
        &mut state,
        MissionAction::Mouse(mouse_click(
            eagle_hit.glyph_rect.right() + 2,
            eagle_hit.rect.y,
        )),
    );
    assert_eq!(state.active_thread_id.as_deref(), Some("jam_cap_eagle"));
    assert_eq!(
        state.chat.as_ref().map(|c| c.model_catalog.len()),
        Some(1),
        "live model catalog must propagate to newly activated threads"
    );

    // Redraw so cursor/layout updates, then click Eagle's glyph to expand.
    term.draw(|f| {
        let _ = view::render(f, &mut state, theme, &motion);
    })
    .expect("draw eagle selected");
    let fx_expand = reduce(
        &mut state,
        MissionAction::Mouse(mouse_click(eagle_hit.glyph_rect.x, eagle_hit.glyph_rect.y)),
    );
    assert!(state.tree.expanded_captains.contains("jam_cap_eagle"));
    assert!(
        fx_expand
            .iter()
            .any(|e| matches!(e, MissionEffect::LoadCaptainCrew(id) if id == "jam_cap_eagle"))
    );

    // Click Falcon's crew thread row -> activates jam_crew_1 immediately.
    let crew_hit = state
        .layout
        .tree_rows
        .iter()
        .find(|h| {
            matches!(
                state.tree.rows().get(h.row_idx),
                Some(TreeRow::CrewThread { thread_id, .. }) if thread_id == "jam_crew_1"
            )
        })
        .copied()
        .expect("crew row hit");
    let _ = reduce(
        &mut state,
        MissionAction::Mouse(mouse_click(crew_hit.rect.x + 2, crew_hit.rect.y)),
    );
    assert_eq!(state.active_thread_id.as_deref(), Some("jam_crew_1"));
    assert_eq!(state.focus, MissionFocus::Transcript);

    // 2. Click Composer -> focuses Composer; type '/digest' + Enter -> opens Digest inspector.
    term.draw(|f| {
        let _ = view::render(f, &mut state, theme, &motion);
    })
    .expect("draw crew chat");
    let comp = state.chat.as_ref().expect("chat").layout.composer_area;
    let _ = reduce(
        &mut state,
        MissionAction::Mouse(mouse_click(comp.x + 2, comp.y + 1)),
    );
    assert_eq!(state.focus, MissionFocus::Composer);

    for ch in "/digest".chars() {
        let _ = reduce(
            &mut state,
            MissionAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    let fx_digest = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert!(state.digest.open);
    assert!(
        fx_digest
            .iter()
            .any(|e| matches!(e, MissionEffect::LoadCaptainDigest(_)))
    );

    // Wheel over Sidebar moves tree cursor (not transcript scroll).
    term.draw(|f| {
        let _ = view::render(f, &mut state, theme, &motion);
    })
    .expect("draw with digest");
    let before_cursor = state.tree.cursor;
    let sb = state.layout.sidebar_area;
    let _ = reduce(
        &mut state,
        MissionAction::Mouse(mouse_scroll(sb.x + 2, sb.y + 2, true)),
    );
    assert_ne!(state.tree.cursor, before_cursor);

    // 3. Click top view tabs '[2] Inbox', '[3] Overview', and '[1] Captains & Chat'.
    let tab_inbox = state.layout.tab_inbox;
    let _ = reduce(
        &mut state,
        MissionAction::Mouse(mouse_click(tab_inbox.x + 1, tab_inbox.y)),
    );
    assert_eq!(state.view, MissionView::Inbox);

    term.draw(|f| {
        let _ = view::render(f, &mut state, theme, &motion);
    })
    .expect("draw inbox");
    let (inbox_r0, idx0) = state.layout.inbox_rows[0];
    assert_eq!(idx0, 0);
    let _ = reduce(
        &mut state,
        MissionAction::Mouse(mouse_click(inbox_r0.x + 1, inbox_r0.y)),
    );
    assert_eq!(state.inbox_cursor, 0);

    let tab_over = state.layout.tab_overview;
    let fx_over = reduce(
        &mut state,
        MissionAction::Mouse(mouse_click(tab_over.x + 1, tab_over.y)),
    );
    assert_eq!(state.view, MissionView::Overview);
    assert!(
        fx_over
            .iter()
            .any(|e| matches!(e, MissionEffect::LoadOverview))
    );

    let tab_cap = state.layout.tab_captains;
    let _ = reduce(
        &mut state,
        MissionAction::Mouse(mouse_click(tab_cap.x + 1, tab_cap.y)),
    );
    assert_eq!(state.view, MissionView::Captains);

    // 4. Open Model Picker in Mission Control and click a model row.
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('m'), KeyModifiers::ALT)),
    );
    term.draw(|f| {
        let _ = view::render(f, &mut state, theme, &motion);
    })
    .expect("draw mission model picker");
    let (m_rect, m_idx) = state.layout.modal_rows[0];
    assert_eq!(m_idx, 0);
    let _ = reduce(
        &mut state,
        MissionAction::Mouse(mouse_click(m_rect.x + 2, m_rect.y)),
    );
    assert!(state.modal.is_none());
    assert_eq!(
        state
            .chat
            .as_ref()
            .and_then(|c| c.selected_model.as_deref()),
        Some("google/gemini-4-hydrogen")
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn splash_dismisses_on_any_key_or_click_and_slash_theme_splash_work() {
    use capy_ai::config::{ENV_NO_SPLASH, ThemePreset, resolve_splash_with_env};
    use capy_ai::tui::dither::SPLASH_DURATION_MS;

    assert!(resolve_splash_with_env(false, true, true, |_| None));
    assert!(!resolve_splash_with_env(true, true, true, |_| None));
    assert!(!resolve_splash_with_env(false, true, true, |k| {
        (k == ENV_NO_SPLASH).then(|| "1".to_owned())
    }));

    let mut falcon = sample_captain(
        "jam_cap_falcon",
        "Falcon",
        ThreadStatus::Working,
        false,
        0,
        0,
    );
    falcon.avatar = Some(CaptainAvatar {
        kind: CaptainAvatarKind::Preset,
        value: Some("falcon".to_owned()),
        background: Some("#AAA344".to_owned()),
        image: Some("https://cdn.capy.ai/avatars/falcon.png".to_owned()),
        library: None,
    });
    let mut kumo = sample_captain("jam_cap_kumo", "Kumo", ThreadStatus::Idle, false, 0, 0);
    kumo.avatar = Some(CaptainAvatar {
        kind: CaptainAvatarKind::Emoji,
        value: Some("☁️".to_owned()),
        background: Some("#AE69B1".to_owned()),
        image: None,
        library: None,
    });

    let mut state =
        MissionState::new(MissionView::Captains, Some("REXC".to_owned()), true).with_splash(true);
    let _ = reduce(
        &mut state,
        MissionAction::SnapshotLoaded {
            captains: vec![falcon, kumo],
            threads: vec![],
        },
    );
    state.activate_thread("jam_cap_falcon", &mut Vec::new());

    // Splash renders Capy wordmark, version, and Braille dither art while active.
    let (splash_screen, _) = render_text(&mut state, 80, 24);
    assert!(
        splash_screen.contains("capy") && splash_screen.contains(env!("CARGO_PKG_VERSION")),
        "splash screen missing wordmark/version:\n{splash_screen}"
    );
    assert!(
        splash_screen
            .chars()
            .any(|c| ('\u{2801}'..='\u{28FF}').contains(&c)),
        "splash screen missing Braille dither fabric/emblem"
    );

    // Pressing any key (even 'q') dismisses the splash immediately without quitting.
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('q'), KeyModifiers::NONE)),
    );
    assert!(!state.splash.active);
    assert!(!state.should_quit);

    // Main screen renders Captain avatar badges ([F] and ☁️).
    let (main_screen, _) = render_text(&mut state, 100, 24);
    assert!(main_screen.contains("[F]"), "{main_screen}");
    assert!(main_screen.contains("☁️"), "{main_screen}");

    // Trigger /splash from composer, then verify mouse click dismisses it.
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('i'), KeyModifiers::NONE)),
    );
    for ch in "/splash".chars() {
        let _ = reduce(
            &mut state,
            MissionAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert!(state.splash.active);
    let _ = reduce(&mut state, MissionAction::Mouse(mouse_click(10, 10)));
    assert!(!state.splash.active);

    // Startup splash expires automatically at >= SPLASH_DURATION_MS via Tick.
    state.splash = capy_ai::tui::dither::SplashState::new(true);
    assert_eq!(state.splash.mode, capy_ai::tui::dither::SplashMode::Startup);
    let ticks = (SPLASH_DURATION_MS / 125) + 1;
    for _ in 0..ticks {
        let _ = reduce(&mut state, MissionAction::Tick);
    }
    assert!(!state.splash.active);

    // /splash and Command Palette ("Bring up Capy splash") open indefinite Screensaver mode
    // that never expires even after 1 hour and only dismisses on keypress or click.
    state.trigger_splash();
    assert!(state.splash.active);
    assert_eq!(
        state.splash.mode,
        capy_ai::tui::dither::SplashMode::Screensaver
    );
    let (saver_screen, _) = render_text(&mut state, 100, 24);
    assert!(saver_screen.contains("capy screensaver"), "{saver_screen}");
    assert!(!state.splash.advance(3_600_000, false));
    for _ in 0..20 {
        let _ = reduce(&mut state, MissionAction::Tick);
    }
    assert!(
        state.splash.active,
        "screensaver must stay active indefinitely until user input"
    );
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Esc, KeyModifiers::NONE)),
    );
    assert!(!state.splash.active);

    // Exit composer, then open Command Palette ("Bring up Capy splash") -> Screensaver mode.
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Esc, KeyModifiers::NONE)),
    );
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char(':'), KeyModifiers::NONE)),
    );
    for ch in "Bring up Capy splash".chars() {
        let _ = reduce(
            &mut state,
            MissionAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert!(state.splash.active);
    assert_eq!(
        state.splash.mode,
        capy_ai::tui::dither::SplashMode::Screensaver
    );
    let _ = reduce(&mut state, MissionAction::Mouse(mouse_click(5, 5)));
    assert!(!state.splash.active);

    // /theme tokyo-night switches theme preset live.
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('i'), KeyModifiers::NONE)),
    );
    for ch in "/theme tokyo-night".chars() {
        let _ = reduce(
            &mut state,
            MissionAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert_eq!(state.theme_preset, ThemePreset::TokyoNight);
    assert_eq!(
        state.chat.as_ref().map(|c| c.theme_preset),
        Some(ThemePreset::TokyoNight)
    );

    // Open Digest on Falcon -> requests avatar image download and renders Bayer-dithered avatar
    // cleanly while respecting excluded_rects when modal occludes.
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Esc, KeyModifiers::NONE)),
    );
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('d'), KeyModifiers::NONE)),
    );
    assert!(state.digest.open);
    let theme = Theme::with_preset(true, ColorSupport::TrueColor, state.theme_preset);
    let motion = MotionController::new(true);
    let mut term = Terminal::new(TestBackend::new(110, 26)).expect("test term");
    let mut regions = view::MissionFrameRegions::default();
    term.draw(|f| {
        regions = view::render(f, &mut state, theme, &motion);
    })
    .expect("draw digest requesting avatar");
    let (avatar_key, avatar_url) = regions
        .avatar_image_requests
        .first()
        .cloned()
        .expect("sidebar/digest must lazily request Falcon avatar.image");
    assert_eq!(avatar_url, "https://cdn.capy.ai/avatars/falcon.png");

    let mut avatar_img = image::RgbaImage::new(16, 16);
    for px in avatar_img.pixels_mut() {
        *px = image::Rgba([170, 163, 68, 255]);
    }
    let _ = reduce(
        &mut state,
        MissionAction::AvatarImageLoaded {
            key: avatar_key,
            image: std::sync::Arc::new(image::DynamicImage::ImageRgba8(avatar_img)),
        },
    );
    state.image_mode = ImageMode::Dither;
    term.draw(|f| {
        regions = view::render(f, &mut state, theme, &motion);
    })
    .expect("draw digest with dithered avatar");
    // Both the 2x1 sidebar Captain thumbnail and the Digest avatar register excluded_rects.
    assert_eq!(regions.excluded_rects.len(), 2);

    // Open Command Palette -> occludes avatar rect and excludes it.
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('p'), KeyModifiers::CONTROL)),
    );
    term.draw(|f| {
        regions = view::render(f, &mut state, theme, &motion);
    })
    .expect("draw digest occluded by palette");
    let modal_rect = state.layout.modal_area;
    assert!(
        regions
            .excluded_rects
            .iter()
            .all(|r| !r.intersects(modal_rect)),
        "avatar rect must not intersect occluding modal"
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn mission_v41_modal_backdrop_links_drag_copy_tool_toggle_and_wheel_pagination() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    use ratatui::layout::Rect;
    use ratatui::style::Modifier;

    let cap = sample_captain("jam_cap_v41", "Falcon", ThreadStatus::Idle, false, 0, 0);
    let mut state = MissionState::new(MissionView::Captains, Some("REXC".to_owned()), true);
    let _ = reduce(
        &mut state,
        MissionAction::SnapshotLoaded {
            captains: vec![cap],
            threads: vec![],
        },
    );
    state.activate_thread("jam_cap_v41", &mut Vec::new());

    let mut tool1 = sample_message(
        "01M9M410000000000000000001",
        MessageSource::Tool,
        "tool detail line one
tool detail line two",
    );
    tool1.tool = Some("bash".to_owned());
    let asst = sample_message(
        "01M9M410000000000000000002",
        MessageSource::Assistant,
        "Shipped [272def9](https://github.com/labcoder/capy-ai/commit/272def9a) in labcoder/capy-ai#18.",
    );
    let _ = reduce(
        &mut state,
        MissionAction::ThreadLoaded {
            thread_id: "jam_cap_v41".to_owned(),
            thread: Box::new(sample_thread(
                "jam_cap_v41",
                "Falcon",
                ThreadStatus::Idle,
                None,
                None,
            )),
            messages: vec![tool1, asst],
            subagents: vec![],
            before_cursor: Some("01M9M410000000000000000000".to_owned()),
        },
    );

    let theme = Theme::new(true, ColorSupport::TrueColor);
    let motion = MotionController::new(true);
    let mut term = Terminal::new(TestBackend::new(110, 26)).expect("test term");
    let mut regions = view::MissionFrameRegions::default();
    term.draw(|f| {
        regions = view::render(f, &mut state, theme, &motion);
    })
    .expect("draw mission chat");
    if let Some(chat) = &mut state.chat {
        chat.last_viewport_height = regions.chat_viewport_height;
        chat.last_max_scroll = regions.chat_max_scroll;
    }

    // 1. Markdown link & GitHub PR ref rendered cleanly and left-click opens URL.
    let screen = buffer_to_string(term.backend().buffer());
    assert!(screen.contains("272def9"), "{screen}");
    assert!(!screen.contains("272def9 ("), "{screen}");
    assert!(screen.contains("labcoder/capy-ai#18"), "{screen}");
    let (pr_rect, pr_url) = state
        .chat
        .as_ref()
        .unwrap()
        .layout
        .links
        .iter()
        .find(|(_, u)| u == "https://github.com/labcoder/capy-ai/pull/18")
        .cloned()
        .expect("clickable PR ref in mission chat");
    let open_effects = reduce(
        &mut state,
        MissionAction::Mouse(mouse_click(pr_rect.x, pr_rect.y)),
    );
    assert!(open_effects.contains(&MissionEffect::OpenUrl(pr_url)));

    // 2. Clicking tool pill expands ONLY that tool call.
    let (pill_rect, _) = state.chat.as_ref().unwrap().layout.tool_pills[0].clone();
    let _ = reduce(
        &mut state,
        MissionAction::Mouse(mouse_click(pill_rect.x + 1, pill_rect.y)),
    );
    assert!(
        state
            .chat
            .as_ref()
            .unwrap()
            .is_tool_expanded("01M9M410000000000000000001")
    );

    // 3. Mouse drag inside mission transcript emits CopyToClipboard.
    term.draw(|f| {
        regions = view::render(f, &mut state, theme, &motion);
    })
    .expect("redraw after tool toggle");
    let vp = state
        .chat
        .as_ref()
        .unwrap()
        .layout
        .transcript_viewport
        .clone();
    let (sx, sy) = (0..vp.rows.len())
        .find_map(|dy| {
            let line: String = vp.rows[dy].iter().map(String::as_str).collect();
            line.find("Shipped").map(|dx| {
                (
                    vp.area.x + u16::try_from(dx).unwrap(),
                    vp.area.y + u16::try_from(dy).unwrap(),
                )
            })
        })
        .expect("find Shipped in mission viewport");
    let _ = reduce(
        &mut state,
        MissionAction::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: sx,
            row: sy,
            modifiers: KeyModifiers::NONE,
        }),
    );
    let _ = reduce(
        &mut state,
        MissionAction::Mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: sx + 6,
            row: sy,
            modifiers: KeyModifiers::NONE,
        }),
    );
    let copy_effects = reduce(
        &mut state,
        MissionAction::Mouse(MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: sx + 6,
            row: sy,
            modifiers: KeyModifiers::NONE,
        }),
    );
    assert!(
        copy_effects.contains(&MissionEffect::CopyToClipboard("Shipped".to_owned())),
        "expected CopyToClipboard('Shipped'), got {copy_effects:?}"
    );

    // Esc clears selection while keeping focus in Transcript (does not jump to Sidebar).
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Esc, KeyModifiers::NONE)),
    );
    assert!(state.chat.as_ref().unwrap().selection.is_none());
    assert_eq!(state.focus, MissionFocus::Transcript);

    // 4. Mouse wheel scroll-up at top emits LoadOlderMessages.
    let tx_area = state.chat.as_ref().unwrap().layout.transcript_area;
    let scroll_effects = reduce(
        &mut state,
        MissionAction::Mouse(mouse_scroll(tx_area.x + 2, tx_area.y + 2, true)),
    );
    assert!(
        scroll_effects.contains(&MissionEffect::LoadOlderMessages {
            thread_id: "jam_cap_v41".to_owned(),
            before: "01M9M410000000000000000000".to_owned(),
        }),
        "wheel scroll-up in mission chat must emit LoadOlderMessages: {scroll_effects:?}"
    );

    // 5. Open Command Palette: backdrop dimmed, all visible rows non-empty, occluded links suppressed.
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('p'), KeyModifiers::CONTROL)),
    );
    let _ = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Down, KeyModifiers::NONE)),
    );
    term.draw(|f| {
        regions = view::render(f, &mut state, theme, &motion);
    })
    .expect("draw mission palette");
    let buf = term.backend().buffer();
    let modal_rect = state.layout.modal_area;
    assert!(buf.cell((1, 0)).unwrap().modifier.contains(Modifier::DIM));
    for (row_rect, _) in &state.layout.modal_rows {
        let row_text: String = (row_rect.x..row_rect.right())
            .map(|x| buf.cell((x, row_rect.y)).unwrap().symbol())
            .collect();
        assert!(!row_text.trim().is_empty(), "mission palette row blank");
    }
    for span in &regions.links {
        assert!(!Rect::new(span.x, span.y, span.width, 1).intersects(modal_rect));
    }
}

#[test]
fn initial_launch_expands_only_latest_activity_captain_and_refreshes_preserve_manual_toggles() {
    let mut kumo = sample_captain("jam_cap_kumo", "Kumo", ThreadStatus::Idle, false, 0, 2);
    kumo.last_activity_at = Some("2026-12-10T10:00:00Z".to_owned());

    let mut falcon = sample_captain(
        "jam_cap_falcon",
        "Falcon",
        ThreadStatus::Working,
        false,
        0,
        3,
    );
    falcon.last_activity_at = Some("2026-12-11T02:20:00Z".to_owned());

    let mut mega = sample_captain("jam_cap_mega", "Mega", ThreadStatus::Idle, false, 0, 1);
    mega.last_activity_at = Some("2026-12-10T22:00:00Z".to_owned());

    let solo = sample_thread(
        "jam_solo_v42",
        "Standalone note",
        ThreadStatus::Idle,
        None,
        None,
    );

    let mut state = MissionState::new(MissionView::Captains, None, true);
    let init_fx = reduce(
        &mut state,
        MissionAction::SnapshotLoaded {
            captains: vec![kumo.clone(), falcon.clone(), mega.clone()],
            threads: vec![solo.clone()],
        },
    );

    // Only Falcon (latest last_activity_at) is auto-expanded; Kumo, Mega, and Standalone stay collapsed.
    assert!(state.tree.initial_expansion_applied);
    assert_eq!(state.tree.expanded_captains.len(), 1);
    assert!(state.tree.expanded_captains.contains("jam_cap_falcon"));
    assert!(!state.tree.expanded_captains.contains("jam_cap_kumo"));
    assert!(!state.tree.expanded_captains.contains("jam_cap_mega"));
    assert!(!state.tree.standalone_expanded);
    assert!(init_fx.contains(&MissionEffect::LoadCaptainCrew("jam_cap_falcon".to_owned())));

    // User manually collapses Falcon, expands Kumo, and expands Standalone Threads.
    state.tree.collapse_captain("jam_cap_falcon");
    let _ = state.tree.expand_captain("jam_cap_kumo");
    state.tree.standalone_expanded = true;

    // A later snapshot refresh (even with Mega now having the newest timestamp) MUST NOT
    // override the user's manual expand/collapse choices.
    let mut mega_newer = mega;
    mega_newer.last_activity_at = Some("2026-12-11T05:00:00Z".to_owned());
    let _ = reduce(
        &mut state,
        MissionAction::SnapshotLoaded {
            captains: vec![kumo, falcon, mega_newer],
            threads: vec![solo],
        },
    );
    assert!(state.tree.expanded_captains.contains("jam_cap_kumo"));
    assert!(!state.tree.expanded_captains.contains("jam_cap_falcon"));
    assert!(!state.tree.expanded_captains.contains("jam_cap_mega"));
    assert!(state.tree.standalone_expanded);

    // Responsive sidebar widths across 100 / 140 / 180 col viewports.
    let _ = render_text(&mut state, 100, 26);
    assert_eq!(state.layout.sidebar_area.width, 28);
    let _ = render_text(&mut state, 140, 26);
    assert_eq!(state.layout.sidebar_area.width, 32);
    let _ = render_text(&mut state, 180, 26);
    assert_eq!(state.layout.sidebar_area.width, 36);
}

#[test]
fn sidebar_lower_left_capy_mascot_shows_with_spare_rows_hides_when_short_and_opens_threads_url() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

    let falcon = sample_captain(
        "jam_cap_falcon",
        "Falcon",
        ThreadStatus::Working,
        false,
        0,
        1,
    );
    let mut state = MissionState::new(MissionView::Captains, None, true);
    let _ = reduce(
        &mut state,
        MissionAction::SnapshotLoaded {
            captains: vec![falcon],
            threads: Vec::new(),
        },
    );

    // Tall sidebar (26 rows) has well over 7 spare vertical rows -> mascot + capy.ai caption render.
    let (tall_screen, tall_regions) = render_text(&mut state, 120, 26);
    assert!(
        tall_screen.contains("capy.ai"),
        "expected lower-left Capy mascot caption when >= 7 spare rows:\n{tall_screen}"
    );
    let (mascot_rect, mascot_url) = state
        .layout
        .links
        .iter()
        .find(|(_, u)| u == "https://capy.ai/threads")
        .cloned()
        .expect("mascot hit link for https://capy.ai/threads");
    assert_eq!(mascot_url, "https://capy.ai/threads");
    assert!(
        tall_regions
            .links
            .iter()
            .any(|s| s.url == "https://capy.ai/threads"),
        "expected OSC 8 LinkSpan for https://capy.ai/threads"
    );

    // Clicking the mascot emits MissionEffect::OpenUrl("https://capy.ai/threads").
    let click_fx = reduce(
        &mut state,
        MissionAction::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: mascot_rect.x + 2,
            row: mascot_rect.y + 1,
            modifiers: KeyModifiers::NONE,
        }),
    );
    assert!(
        click_fx.contains(&MissionEffect::OpenUrl(
            "https://capy.ai/threads".to_owned()
        )),
        "clicking mascot must open https://capy.ai/threads, got {click_fx:?}"
    );

    // Short terminal (11 rows total -> < 7 spare rows below tree) hides mascot cleanly.
    state.status_toast = None;
    let (short_screen, short_regions) = render_text(&mut state, 120, 11);
    assert!(
        !short_screen.contains("capy.ai"),
        "mascot must hide cleanly when fewer than 7 spare rows remain:\n{short_screen}"
    );
    assert!(
        !state
            .layout
            .links
            .iter()
            .any(|(_, u)| u == "https://capy.ai/threads")
            && !short_regions
                .links
                .iter()
                .any(|s| s.url == "https://capy.ai/threads"),
        "hidden mascot must not register clickable links"
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn mission_click_chat_thumbnail_opens_fullscreen_lightbox_and_occludes_background_images() {
    use capy_ai::tui::mission::state::MissionModal;
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

    let mut state = MissionState::new(MissionView::Captains, None, true)
        .with_image_settings(ImageMode::Halfblocks, ImageConfig::for_tests());

    let falcon = sample_captain("jam_cap_lb", "Falcon", ThreadStatus::Idle, false, 0, 0);
    reduce(
        &mut state,
        MissionAction::SnapshotLoaded {
            captains: vec![falcon],
            threads: Vec::new(),
        },
    );
    reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    let make_att =
        |file_id: &str, name: &str, size_bytes: f64| capy_api::models::MessageAttachment {
            title: None,
            file: capy_api::models::MessageAttachmentFile {
                file_id: file_id.to_owned(),
                name: name.to_owned(),
                media_type: "image/png".to_owned(),
                size_bytes,
                preview: None,
                preview_bytes: None,
                width: Some(32.0),
                height: Some(32.0),
                page_count: None,
                source_path: None,
                content_sha: None,
                transcript: None,
            },
        };
    let mut user_msg = sample_message("01M9MLB1", MessageSource::User, "Inspect attachment");
    user_msg
        .attachments
        .push(make_att("file_m_1", "ui.png", 128_000.0));
    user_msg
        .attachments
        .push(make_att("file_m_2", "ui2.png", 256_000.0));

    reduce(
        &mut state,
        MissionAction::ThreadLoaded {
            thread_id: "jam_cap_lb".to_owned(),
            thread: Box::new(sample_thread(
                "jam_cap_lb",
                "Falcon",
                ThreadStatus::Idle,
                None,
                None,
            )),
            messages: vec![user_msg],
            subagents: Vec::new(),
            before_cursor: None,
        },
    );

    let mut rgba = image::RgbaImage::new(32, 32);
    for px in rgba.pixels_mut() {
        *px = image::Rgba([80, 160, 220, 255]);
    }
    let dyn_img = std::sync::Arc::new(image::DynamicImage::ImageRgba8(rgba));
    reduce(
        &mut state,
        MissionAction::ImageLoaded {
            thread_id: "jam_cap_lb".to_owned(),
            file_id: "file_m_1".to_owned(),
            image: std::sync::Arc::clone(&dyn_img),
        },
    );
    reduce(
        &mut state,
        MissionAction::ImageLoaded {
            thread_id: "jam_cap_lb".to_owned(),
            file_id: "file_m_2".to_owned(),
            image: dyn_img,
        },
    );

    let (_screen, regions) = render_text(&mut state, 140, 36);
    assert_eq!(regions.excluded_rects.len(), 2);
    let thumb = state
        .chat
        .as_ref()
        .expect("active chat")
        .layout
        .image_thumbnails[0]
        .clone();

    // Click thumbnail in Mission Control chat -> opens full-screen MissionModal::ImageLightbox.
    reduce(
        &mut state,
        MissionAction::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: thumb.rect.x + 2,
            row: thumb.rect.y + 2,
            modifiers: KeyModifiers::NONE,
        }),
    );
    assert!(matches!(
        &state.modal,
        Some(MissionModal::ImageLightbox { attachments, index: 0 }) if attachments.len() == 2
    ));

    let (lb_screen, lb_regions) = render_text(&mut state, 140, 36);
    assert!(
        lb_screen.contains("ui.png") && lb_screen.contains("1/2"),
        "Mission Control lightbox must render active image title:\n{lb_screen}"
    );
    assert_eq!(
        lb_regions.excluded_rects.len(),
        1,
        "only the lightbox image must remain visible while open"
    );

    // Navigate with 'l' -> index 1, close with 'q'.
    reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('l'), KeyModifiers::NONE)),
    );
    assert!(matches!(
        &state.modal,
        Some(MissionModal::ImageLightbox { index: 1, .. })
    ));
    reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('q'), KeyModifiers::NONE)),
    );
    assert!(state.modal.is_none());
}

#[allow(clippy::too_many_lines)]
fn sample_map_fixture() -> MissionState {
    use capy_ai::tui::mission::overview::UsageBalanceStatus;
    use capy_api::models::{Project, ProjectRepo, ProjectRepoMode, Visibility};

    let mut state = MissionState::new(
        MissionView::Captains,
        Some("REXC · Rex Capy".to_owned()),
        true,
    );

    let mut falcon = sample_captain(
        "jam_cap_falcon",
        "Falcon",
        ThreadStatus::Working,
        false,
        1,
        2,
    );
    falcon.project_id = Some("proj_rexc".to_owned());
    falcon.avatar = Some(CaptainAvatar {
        kind: CaptainAvatarKind::Preset,
        value: Some("falcon".to_owned()),
        background: Some("#4aa8ff".to_owned()),
        image: None,
        library: None,
    });

    let mut scout = sample_captain("jam_cap_scout", "Scout", ThreadStatus::Idle, false, 0, 1);
    scout.project_id = Some("proj_rexc".to_owned());
    scout.avatar = Some(CaptainAvatar {
        kind: CaptainAvatarKind::Preset,
        value: Some("scout".to_owned()),
        background: Some("#5aab6b".to_owned()),
        image: None,
        library: None,
    });

    let mut atlas = sample_captain("jam_cap_atlas", "Atlas", ThreadStatus::Working, true, 0, 1);
    atlas.project_id = Some("proj_atlas".to_owned());

    let mut crew_1 = sample_thread(
        "jam_crew_map",
        "Implement [4] Map topology flowchart",
        ThreadStatus::Working,
        Some(("jam_cap_falcon", "Falcon")),
        Some(conv_ask("ask_map", "Ship topology map?")),
    );
    crew_1.project_id = Some("proj_rexc".to_owned());
    crew_1.has_unreads = true;

    let mut crew_2 = sample_thread(
        "jam_crew_docs",
        "Update TUI architecture docs",
        ThreadStatus::Idle,
        Some(("jam_cap_falcon", "Falcon")),
        None,
    );
    crew_2.project_id = Some("proj_rexc".to_owned());

    let mut atlas_crew = sample_thread(
        "jam_crew_atlas",
        "Verify Atlas pipeline",
        ThreadStatus::Working,
        Some(("jam_cap_atlas", "Atlas")),
        None,
    );
    atlas_crew.project_id = Some("proj_atlas".to_owned());

    reduce(
        &mut state,
        MissionAction::SnapshotLoaded {
            captains: vec![falcon, scout, atlas],
            threads: vec![crew_1, crew_2, atlas_crew],
        },
    );

    let projects = vec![
        Project {
            id: "proj_rexc".to_owned(),
            name: "Rex Capy".to_owned(),
            description: None,
            code: "REXC".to_owned(),
            visibility: Visibility::Org,
            repos: vec![ProjectRepo {
                repo_full_name: "labcoder/capy-ai".to_owned(),
                base_branch: "main".to_owned(),
                mode: ProjectRepoMode::Primary,
            }],
            created_at: "2026-12-01T00:00:00Z".to_owned(),
            updated_at: "2026-12-10T00:00:00Z".to_owned(),
        },
        Project {
            id: "proj_atlas".to_owned(),
            name: "Atlas Core".to_owned(),
            description: None,
            code: "ATLS".to_owned(),
            visibility: Visibility::Org,
            repos: Vec::new(),
            created_at: "2026-12-01T00:00:00Z".to_owned(),
            updated_at: "2026-12-10T00:00:00Z".to_owned(),
        },
    ];
    reduce(
        &mut state,
        MissionAction::OverviewLoaded {
            projects,
            issue_states: Vec::new(),
            open_issues: Vec::new(),
            balance: UsageBalanceStatus::Forbidden,
        },
    );
    state
}

#[test]
#[allow(clippy::too_many_lines)]
fn map_view_switches_via_hotkey_slash_and_tab_click_and_renders_three_column_flowchart() {
    use capy_ai::tui::mission::state::filtered_mission_commands;
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

    let mut state = sample_map_fixture();

    // 1. Hotkey '4' switches cleanly to MissionView::Map.
    reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('4'), KeyModifiers::NONE)),
    );
    assert_eq!(state.view, MissionView::Map);

    let (wide, _) = render_text(&mut state, 140, 36);
    assert!(
        wide.contains("[4] Map"),
        "top bar must show [4] Map:
{wide}"
    );
    assert!(
        wide.contains("PROJECTS"),
        "missing Projects header:
{wide}"
    );
    assert!(
        wide.contains("CAPTAINS"),
        "missing Captains header:
{wide}"
    );
    assert!(
        wide.contains("CREW THREADS"),
        "missing Crew header:
{wide}"
    );
    assert!(
        wide.contains("REXC") && wide.contains("Rex Capy"),
        "missing Project card:
{wide}"
    );
    assert!(
        wide.contains("Falcon") && wide.contains("Scout"),
        "missing Captain cards:
{wide}"
    );
    assert!(
        wide.contains("Implement [4] Map"),
        "missing Crew thread card:
{wide}"
    );
    assert!(
        wide.contains('╭') && wide.contains('╰') && wide.contains('─') && wide.contains('▶'),
        "flowchart must render rounded cards and Unicode orthogonal connectors:
{wide}"
    );
    assert!(
        !wide.contains("All / Unassigned"),
        "All / Unassigned must not appear when all Captains match a project:
{wide}"
    );

    // 2. Command palette includes Topology Map entry with shortcut '4'.
    let cmds = filtered_mission_commands("topology map");
    assert_eq!(cmds.len(), 1);
    assert_eq!(cmds[0].shortcut(), "4");

    // 3. Click '[1] Captains & Chat' then click '[4] Map' tab back.
    let tab_cap = state.layout.tab_captains;
    let tab_topo = state.layout.tab_map;
    assert!(tab_topo.width >= 7, "tab_map hit rect must be populated");
    reduce(
        &mut state,
        MissionAction::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: tab_cap.x + 1,
            row: tab_cap.y,
            modifiers: KeyModifiers::NONE,
        }),
    );
    assert_eq!(state.view, MissionView::Captains);

    reduce(
        &mut state,
        MissionAction::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: tab_topo.x + 1,
            row: tab_topo.y,
            modifiers: KeyModifiers::NONE,
        }),
    );
    assert_eq!(state.view, MissionView::Map);

    // 4. '/map' slash command from Chat composer switches back to MissionView::Map.
    reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('1'), KeyModifiers::NONE)),
    );
    reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('i'), KeyModifiers::NONE)),
    );
    for ch in "/map".chars() {
        reduce(
            &mut state,
            MissionAction::Key(key(KeyCode::Char(ch), KeyModifiers::NONE)),
        );
    }
    reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert_eq!(state.view, MissionView::Map);
}

#[test]
fn map_keyboard_navigation_filters_downstream_columns_triggers_lazy_crew_and_opens_chat() {
    use capy_ai::tui::mission::map::MapColumn;

    let mut state = sample_map_fixture();
    reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('4'), KeyModifiers::NONE)),
    );
    assert_eq!(state.map.focused_col, MapColumn::Projects);
    assert_eq!(state.map.project_idx, 0);

    // Moving down in Projects switches to ATLS -> downstream Captains filter to Atlas and lazy-load crew!
    let fx_proj = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('j'), KeyModifiers::NONE)),
    );
    assert_eq!(state.map.project_idx, 1);
    assert!(
        fx_proj.contains(&MissionEffect::LoadCaptainCrew("jam_cap_atlas".to_owned())),
        "switching to a project with an unloaded Captain must trigger lazy LoadCaptainCrew"
    );
    let topo_atlas = state.map_topology();
    assert_eq!(topo_atlas.captains.len(), 1);
    assert_eq!(topo_atlas.captains[0].name, "Atlas");
    assert_eq!(topo_atlas.crew.len(), 1);
    assert_eq!(topo_atlas.crew[0].thread_id, "jam_crew_atlas");

    // Move back up to REXC, press Enter on Project -> advances focus to Captains column.
    reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('k'), KeyModifiers::NONE)),
    );
    reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert_eq!(state.map.focused_col, MapColumn::Captains);

    // Press 'd' on Captain card -> opens Digest inspector for Falcon.
    let fx_digest = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('d'), KeyModifiers::NONE)),
    );
    assert!(state.digest.open);
    assert_eq!(state.digest.captain_id.as_deref(), Some("jam_cap_falcon"));
    assert!(fx_digest.contains(&MissionEffect::LoadCaptainDigest(
        "jam_cap_falcon".to_owned()
    )));
    // Close digest with 'd' -> returns focus cleanly to Map Sidebar.
    reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('d'), KeyModifiers::NONE)),
    );
    assert!(!state.digest.open);
    assert_eq!(state.focus, MissionFocus::Sidebar);

    // Move right ('l') into Crew column, down ('j') to second crew thread, press Enter -> opens live Chat!
    reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('l'), KeyModifiers::NONE)),
    );
    assert_eq!(state.map.focused_col, MapColumn::Crew);
    reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('j'), KeyModifiers::NONE)),
    );
    assert_eq!(state.map.crew_idx, 1);
    let fx_open = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert_eq!(state.view, MissionView::Captains);
    assert_eq!(state.active_thread_id.as_deref(), Some("jam_crew_docs"));
    assert!(fx_open.contains(&MissionEffect::FocusThread("jam_crew_docs".to_owned())));

    // Switch back to Map, move left ('h') to Captains, press Enter on Falcon -> opens Captain chat!
    reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('4'), KeyModifiers::NONE)),
    );
    reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('h'), KeyModifiers::NONE)),
    );
    assert_eq!(state.map.focused_col, MapColumn::Captains);
    let fx_cap = reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert_eq!(state.view, MissionView::Captains);
    assert_eq!(state.active_thread_id.as_deref(), Some("jam_cap_falcon"));
    assert!(fx_cap.contains(&MissionEffect::FocusThread("jam_cap_falcon".to_owned())));
}

#[test]
#[allow(clippy::too_many_lines)]
fn map_mouse_click_hit_testing_and_wheel_scroll_select_and_open_cards() {
    use capy_ai::tui::mission::map::{MapColumn, MapNodeKind};
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

    let mut state = sample_map_fixture();
    reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('4'), KeyModifiers::NONE)),
    );
    let _ = render_text(&mut state, 140, 36);

    // 1. Single-click second Project card (ATLS) -> selects project 1.
    let proj_1 = state
        .layout
        .map_nodes
        .iter()
        .find(|n| matches!(n.kind, MapNodeKind::Project { index: 1 }))
        .expect("project 1 hit node")
        .rect;
    reduce(
        &mut state,
        MissionAction::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: proj_1.x + 2,
            row: proj_1.y + 1,
            modifiers: KeyModifiers::NONE,
        }),
    );
    assert_eq!(state.map.focused_col, MapColumn::Projects);
    assert_eq!(state.map.project_idx, 1);

    // Re-render and click Project 0 back.
    let _ = render_text(&mut state, 140, 36);
    let proj_0 = state
        .layout
        .map_nodes
        .iter()
        .find(|n| matches!(n.kind, MapNodeKind::Project { index: 0 }))
        .expect("project 0 hit node")
        .rect;
    reduce(
        &mut state,
        MissionAction::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: proj_0.x + 2,
            row: proj_0.y + 1,
            modifiers: KeyModifiers::NONE,
        }),
    );
    assert_eq!(state.map.project_idx, 0);

    // 2. Single-click Captain 1 (Scout) -> selects Scout and lazily requests crew load.
    let _ = render_text(&mut state, 140, 36);
    let scout_rect = state
        .layout
        .map_nodes
        .iter()
        .find(|n| matches!(n.kind, MapNodeKind::Captain { index: 1, .. }))
        .expect("captain 1 hit node")
        .rect;
    let fx_sel = reduce(
        &mut state,
        MissionAction::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: scout_rect.x + 2,
            row: scout_rect.y + 1,
            modifiers: KeyModifiers::NONE,
        }),
    );
    assert_eq!(state.view, MissionView::Map);
    assert_eq!(state.map.focused_col, MapColumn::Captains);
    assert_eq!(state.map.captain_idx, 1);
    assert!(fx_sel.contains(&MissionEffect::LoadCaptainCrew("jam_cap_scout".to_owned())));

    // Clicking already-selected Scout jumps straight into live Chat!
    let fx_open_cap = reduce(
        &mut state,
        MissionAction::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: scout_rect.x + 2,
            row: scout_rect.y + 1,
            modifiers: KeyModifiers::NONE,
        }),
    );
    assert_eq!(state.view, MissionView::Captains);
    assert_eq!(state.active_thread_id.as_deref(), Some("jam_cap_scout"));
    assert!(fx_open_cap.contains(&MissionEffect::FocusThread("jam_cap_scout".to_owned())));

    // 3. Return to Map, scroll wheel up on Captains column -> back to Falcon, click Crew card twice -> opens Crew chat!
    reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('4'), KeyModifiers::NONE)),
    );
    let _ = render_text(&mut state, 140, 36);
    let cap_col = state.layout.map_col_rects[1];
    reduce(
        &mut state,
        MissionAction::Mouse(MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: cap_col.x + 2,
            row: cap_col.y + 2,
            modifiers: KeyModifiers::NONE,
        }),
    );
    assert_eq!(state.map.captain_idx, 0);

    let _ = render_text(&mut state, 140, 36);
    let crew_0 = state
        .layout
        .map_nodes
        .iter()
        .find(|n| matches!(n.kind, MapNodeKind::Crew { index: 0, .. }))
        .expect("crew 0 hit node")
        .rect;
    reduce(
        &mut state,
        MissionAction::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: crew_0.x + 2,
            row: crew_0.y + 1,
            modifiers: KeyModifiers::NONE,
        }),
    );
    assert_eq!(state.view, MissionView::Map);
    assert_eq!(state.map.focused_col, MapColumn::Crew);

    let fx_open_crew = reduce(
        &mut state,
        MissionAction::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: crew_0.x + 2,
            row: crew_0.y + 1,
            modifiers: KeyModifiers::NONE,
        }),
    );
    assert_eq!(state.view, MissionView::Captains);
    assert_eq!(state.active_thread_id.as_deref(), Some("jam_crew_map"));
    assert!(fx_open_crew.contains(&MissionEffect::FocusThread("jam_crew_map".to_owned())));
}

#[test]
fn map_narrow_viewports_collapse_into_vertical_flow_without_panic() {
    let mut state = sample_map_fixture();
    reduce(
        &mut state,
        MissionAction::Key(key(KeyCode::Char('4'), KeyModifiers::NONE)),
    );

    let (narrow_50, _) = render_text(&mut state, 50, 18);
    assert!(
        narrow_50.contains("[4] Map"),
        "50x18:
{narrow_50}"
    );
    assert!(
        narrow_50.contains("REXC"),
        "50x18 missing project:
{narrow_50}"
    );
    assert!(
        narrow_50.contains("Falcon"),
        "50x18 missing captain:
{narrow_50}"
    );
    assert!(
        narrow_50.contains("Implement [4] Map"),
        "50x18 missing crew:
{narrow_50}"
    );
    assert!(
        !state.layout.map_nodes.is_empty(),
        "narrow mode must still populate clickable map_nodes"
    );

    // Ultra-narrow Rex iOS viewport 40x14 must render cleanly without panicking.
    let (narrow_40, _) = render_text(&mut state, 40, 14);
    assert!(
        narrow_40.contains("REXC"),
        "40x14:
{narrow_40}"
    );
    assert!(
        narrow_40.contains("Falcon"),
        "40x14:
{narrow_40}"
    );
}
