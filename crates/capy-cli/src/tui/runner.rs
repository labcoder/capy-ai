//! Async TEA event loop, 1+1 SSE workers with 429 polling fallback, and OSC 7501/7577 lifecycle.

use std::io::{self, IsTerminal as _, Write as _};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use capy_api::models::{
    ModelSelection, SendMessageRequest, Subagent, SubagentStatus, Thread, ThreadAskKind,
    ThreadStatus,
};
use capy_api::stream::{StreamEvent, StreamFrame, StreamOptions};
use capy_api::{ApiError, CapyClient, ForwardPageParams, TranscriptPageParams};
use crossterm::event::{Event, MouseEventKind};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::cmd::load_authenticated_client;
use crate::cmd::messages::{
    MAX_ULID_CURSOR, is_ulid_cursor, select_tail_cursor, upload_attachments,
};
use crate::exit::{CliError, ExitCode};
use crate::output::OutputConfig;
use crate::term::guard::{TerminalGuard, TerminalGuardOptions};
use crate::term::osc7501::{
    BlockedKind, OwnershipMode, StatusId, StatusRecord, StatusState, StatusTracker,
};
use crate::term::osc7577::{self, ResumeCommand};
use crate::term::sanitize::{sanitize_single_line, validate_http_url};
use crate::tui::AttachParams;
use crate::tui::motion::MotionController;
use crate::tui::osc_backend::{Osc8Backend, SYNC_UPDATE_BEGIN, SYNC_UPDATE_END, flush_links};
use crate::tui::state::{AttachAction, AttachEffect, AttachState, StreamHealth, reduce};
use crate::tui::theme::Theme;
use crate::tui::widgets;

const COALESCE_WINDOW: Duration = Duration::from_millis(12);
const MAX_COALESCE_FRAMES: usize = 64;
const DEFAULT_POLL_FALLBACK: Duration = Duration::from_secs(5);
const INPUT_POLL_INTERVAL: Duration = Duration::from_millis(25);

/// Runs the interactive `capy attach <THREAD_ID>` live TUI pane.
#[allow(clippy::too_many_lines)]
pub async fn run_attach(params: AttachParams, out: OutputConfig) -> Result<ExitCode, CliError> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(CliError::Usage(
            "capy attach requires an interactive terminal (TTY)".to_owned(),
        ));
    }
    if out.is_json() || out.is_quiet() {
        return Err(CliError::Usage(
            "capy attach cannot be used with --json or --quiet".to_owned(),
        ));
    }

    let (client, _) = load_authenticated_client()?;

    // Validate thread existence and seed initial transcript/subagents before entering raw mode
    // so 401/404 errors exit cleanly with their contract exit codes and no screen flash.
    let msg_params = TranscriptPageParams {
        after: None,
        before: Some(MAX_ULID_CURSOR.to_owned()),
        limit: Some(50),
    };
    let sa_params = ForwardPageParams {
        after: None,
        limit: Some(100),
    };
    let (thread, msg_page, sa_page) = tokio::try_join!(
        client.get_thread(&params.thread_id),
        client.list_messages(&params.thread_id, &msg_params),
        client.list_subagents(&params.thread_id, &sa_params),
    )?;

    let canonical_id = thread.id.clone();
    let initial_cursor = select_tail_cursor(&msg_page);
    let reduced_motion = MotionController::resolve_reduced_motion(params.reduced_motion);
    let osc_policy = out.osc_policy;

    let mut guard = TerminalGuard::enter(TerminalGuardOptions {
        alternate_screen: true,
        mouse_capture: !params.no_mouse,
        bracketed_paste: true,
        focus_change: true,
        kitty_keyboard: true,
    })
    .map_err(|err| CliError::Runtime(err.to_string()))?;

    emit_osc7577_resume(&canonical_id, &params, reduced_motion, osc_policy);

    let backend = Osc8Backend::new(CrosstermBackend::new(io::stdout()), osc_policy);
    let mut terminal = Terminal::new(backend).map_err(CliError::Io)?;
    terminal.clear().map_err(CliError::Io)?;

    let theme = Theme::new(out.color, out.caps.color);
    let mut motion = MotionController::new(reduced_motion);
    let mut status_tracker = StatusTracker::new(OwnershipMode::Attach, osc_policy);
    let mut state = AttachState::new(&canonical_id, params.subagents, !params.no_mouse);

    let init_effects = reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(thread),
            messages: msg_page.items,
            subagents: sa_page.items,
        },
    );

    let (action_tx, mut action_rx) = mpsc::unbounded_channel::<AttachAction>();
    let (term_tx, mut term_rx) = mpsc::unbounded_channel::<Event>();
    let input_stop = Arc::new(AtomicBool::new(false));
    let input_thread = spawn_input_reader(term_tx, Arc::clone(&input_stop));

    let root_stream_task = spawn_root_stream(
        client.clone(),
        canonical_id.clone(),
        initial_cursor,
        action_tx.clone(),
    );
    let mut subagent_stream_task: Option<JoinHandle<()>> = None;

    execute_effects(
        init_effects,
        &state,
        &client,
        &action_tx,
        &mut guard,
        &mut motion,
        &mut status_tracker,
        &mut subagent_stream_task,
    );

    let mut last_frame_at = Instant::now();
    let loop_result = run_event_loop(
        &mut terminal,
        &mut state,
        theme,
        &mut motion,
        &client,
        &action_tx,
        &mut action_rx,
        &mut term_rx,
        &mut guard,
        &mut status_tracker,
        &mut subagent_stream_task,
        &mut last_frame_at,
    )
    .await;

    // Clean shutdown: stop input thread, cancel SSE workers, clear OSC 7501 & OSC 7577.
    input_stop.store(true, Ordering::Relaxed);
    root_stream_task.abort();
    if let Some(handle) = subagent_stream_task.take() {
        handle.abort();
    }

    if let Some(clear_7501) = status_tracker.clear_all() {
        write_raw_stdout(clear_7501.as_bytes());
    }
    if let Ok(Some(clear_7577)) = osc7577::encode_clear_from_env(osc_policy) {
        write_raw_stdout(clear_7577.as_bytes());
    }

    drop(terminal);
    drop(guard);
    let _ = input_thread.join();

    loop_result?;
    Ok(ExitCode::Ok)
}

#[allow(clippy::too_many_arguments)]
async fn run_event_loop(
    terminal: &mut Terminal<Osc8Backend<CrosstermBackend<io::Stdout>>>,
    state: &mut AttachState,
    theme: Theme,
    motion: &mut MotionController,
    client: &CapyClient,
    action_tx: &mpsc::UnboundedSender<AttachAction>,
    action_rx: &mut mpsc::UnboundedReceiver<AttachAction>,
    term_rx: &mut mpsc::UnboundedReceiver<Event>,
    guard: &mut TerminalGuard,
    status_tracker: &mut StatusTracker,
    subagent_stream_task: &mut Option<JoinHandle<()>>,
    last_frame_at: &mut Instant,
) -> Result<(), CliError> {
    draw_frame(terminal, state, theme, motion, last_frame_at)?;

    while !state.should_quit {
        let tick_delay = motion.next_tick();
        let mut motion_ticked = false;

        tokio::select! {
            biased;
            maybe_ev = term_rx.recv() => {
                let Some(ev) = maybe_ev else { break; };
                handle_term_event(
                    ev, state, client, action_tx, guard, motion, status_tracker, subagent_stream_task,
                );
                while let Ok(ev) = term_rx.try_recv() {
                    handle_term_event(
                        ev, state, client, action_tx, guard, motion, status_tracker, subagent_stream_task,
                    );
                }
            }
            maybe_action = action_rx.recv() => {
                let Some(act) = maybe_action else { break; };
                let effects = reduce(state, act);
                execute_effects(
                    effects, state, client, action_tx, guard, motion, status_tracker, subagent_stream_task,
                );
                while let Ok(act) = action_rx.try_recv() {
                    let effects = reduce(state, act);
                    execute_effects(
                        effects, state, client, action_tx, guard, motion, status_tracker, subagent_stream_task,
                    );
                }
            }
            () = sleep_or_pending(tick_delay) => {
                let effects = reduce(state, AttachAction::Tick);
                execute_effects(
                    effects, state, client, action_tx, guard, motion, status_tracker, subagent_stream_task,
                );
                motion_ticked = true;
            }
        }

        motion.set_streaming(state.is_streaming());

        if state.should_quit {
            break;
        }
        if state.dirty || motion_ticked {
            draw_frame(terminal, state, theme, motion, last_frame_at)?;
        }
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn handle_term_event(
    ev: Event,
    state: &mut AttachState,
    client: &CapyClient,
    action_tx: &mpsc::UnboundedSender<AttachAction>,
    guard: &mut TerminalGuard,
    motion: &mut MotionController,
    status_tracker: &mut StatusTracker,
    subagent_stream_task: &mut Option<JoinHandle<()>>,
) {
    let action = match ev {
        Event::Key(key) => Some(AttachAction::Key(key)),
        Event::Paste(text) => Some(AttachAction::Paste(text)),
        Event::Mouse(mouse) => match mouse.kind {
            MouseEventKind::ScrollUp => Some(AttachAction::MouseScrollUp(3)),
            MouseEventKind::ScrollDown => Some(AttachAction::MouseScrollDown(3)),
            _ => None,
        },
        Event::FocusGained => {
            motion.set_focused(true);
            Some(AttachAction::FocusChanged(true))
        }
        Event::FocusLost => {
            motion.set_focused(false);
            Some(AttachAction::FocusChanged(false))
        }
        Event::Resize(w, h) => Some(AttachAction::Resize(w, h)),
    };

    if let Some(action) = action {
        let effects = reduce(state, action);
        execute_effects(
            effects,
            state,
            client,
            action_tx,
            guard,
            motion,
            status_tracker,
            subagent_stream_task,
        );
    }
}

fn draw_frame(
    terminal: &mut Terminal<Osc8Backend<CrosstermBackend<io::Stdout>>>,
    state: &mut AttachState,
    theme: Theme,
    motion: &mut MotionController,
    last_frame_at: &mut Instant,
) -> Result<(), CliError> {
    let now = Instant::now();
    let elapsed = now.saturating_duration_since(*last_frame_at);
    *last_frame_at = now;

    write_raw_stdout(SYNC_UPDATE_BEGIN);

    let mut frame_regions = widgets::FrameRegions::default();
    terminal
        .draw(|frame| {
            let regions = widgets::render(frame, state, theme, motion);
            motion.apply(elapsed, frame.buffer_mut(), &regions.motion, &[]);
            frame_regions = regions;
        })
        .map_err(CliError::Io)?;

    let osc_policy = terminal.backend().policy();
    terminal
        .backend_mut()
        .set_links(frame_regions.links.clone());
    let mut stdout = io::stdout();
    let _ = flush_links(
        osc_policy,
        &frame_regions.links,
        terminal.current_buffer_mut(),
        &mut stdout,
    );

    write_raw_stdout(SYNC_UPDATE_END);

    state.last_viewport_height = frame_regions.viewport_height;
    state.last_max_scroll = frame_regions.max_scroll;
    if state.follow {
        state.scroll_offset = 0;
    } else {
        state.scroll_offset = state.scroll_offset.min(state.last_max_scroll);
    }
    state.dirty = false;
    Ok(())
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn execute_effects(
    effects: Vec<AttachEffect>,
    state: &AttachState,
    client: &CapyClient,
    action_tx: &mpsc::UnboundedSender<AttachAction>,
    guard: &mut TerminalGuard,
    motion: &mut MotionController,
    status_tracker: &mut StatusTracker,
    subagent_stream_task: &mut Option<JoinHandle<()>>,
) {
    for effect in effects {
        match effect {
            AttachEffect::SendMessage {
                text,
                files,
                delivery,
                model,
                client_key,
                was_conversation_ask,
            } => {
                let client = client.clone();
                let thread_id = state.thread_id.clone();
                let tx = action_tx.clone();
                tokio::spawn(async move {
                    let mut req = SendMessageRequest::new(text);
                    req.delivery = Some(delivery);
                    req.client_key = Some(client_key);
                    if !files.is_empty() {
                        req.files = Some(files);
                    }
                    req.model = model.map(|model_id| ModelSelection {
                        model_id,
                        reasoning_mode: None,
                        modes: None,
                    });
                    match client.send_message(&thread_id, &req).await {
                        Ok(receipt) => {
                            let _ = tx.send(AttachAction::MessageSent {
                                receipt_id: receipt.id,
                                deduped: receipt.deduped,
                                was_conversation_ask,
                            });
                        }
                        Err(err) => {
                            let _ = tx.send(AttachAction::MessageSendFailed(err.to_string()));
                        }
                    }
                });
            }
            AttachEffect::UploadFile { chip_id, path } => {
                let client = client.clone();
                let tx = action_tx.clone();
                tokio::spawn(async move {
                    match upload_attachments(&client, &[path]).await {
                        Ok(mut files) => {
                            if let Some(file) = files.pop() {
                                let _ = tx.send(AttachAction::ChipUploaded { chip_id, file });
                            } else {
                                let _ = tx.send(AttachAction::ChipUploadFailed {
                                    chip_id,
                                    error: "empty upload response".to_owned(),
                                });
                            }
                        }
                        Err(err) => {
                            let _ = tx.send(AttachAction::ChipUploadFailed {
                                chip_id,
                                error: err.to_string(),
                            });
                        }
                    }
                });
            }
            AttachEffect::FocusSubagentStream(target) => {
                if let Some(handle) = subagent_stream_task.take() {
                    handle.abort();
                }
                if let Some(sa_id) = target {
                    *subagent_stream_task = Some(spawn_subagent_stream(
                        client.clone(),
                        sa_id,
                        action_tx.clone(),
                    ));
                }
            }
            AttachEffect::RefreshThread => {
                let client = client.clone();
                let thread_id = state.thread_id.clone();
                let tx = action_tx.clone();
                tokio::spawn(async move {
                    if let Ok(thread) = client.get_thread(&thread_id).await {
                        let _ = tx.send(AttachAction::ThreadRefreshed(Box::new(thread)));
                    }
                });
            }
            AttachEffect::RefreshAll => {
                let client = client.clone();
                let thread_id = state.thread_id.clone();
                let tx = action_tx.clone();
                tokio::spawn(async move {
                    if let Ok(thread) = client.get_thread(&thread_id).await {
                        let _ = tx.send(AttachAction::ThreadRefreshed(Box::new(thread)));
                    }
                    if let Ok(page) = client
                        .list_subagents(
                            &thread_id,
                            &ForwardPageParams {
                                after: None,
                                limit: Some(100),
                            },
                        )
                        .await
                    {
                        let _ = tx.send(AttachAction::SubagentsRefreshed(page.items));
                    }
                });
            }
            AttachEffect::InterruptThread => {
                let client = client.clone();
                let thread_id = state.thread_id.clone();
                let tx = action_tx.clone();
                tokio::spawn(async move {
                    match client.interrupt_thread(&thread_id).await {
                        Ok(_) => {
                            let _ = tx.send(AttachAction::InterruptSent);
                        }
                        Err(err) => {
                            let _ = tx.send(AttachAction::InterruptFailed(err.to_string()));
                        }
                    }
                });
            }
            AttachEffect::SetMouseCapture(enabled) => {
                let _ = guard.set_mouse_capture(enabled);
            }
            AttachEffect::OpenUrl(url) => {
                open_external_url(&url);
            }
            AttachEffect::TriggerModalMotion => motion.trigger_modal_open(),
            AttachEffect::TriggerDrawerMotion => motion.trigger_drawer_open(),
            AttachEffect::ClearModalMotion => motion.clear_modal_transitions(),
            AttachEffect::SyncOsc7501 => sync_osc7501(state, status_tracker),
        }
    }
}

fn spawn_input_reader(
    tx: mpsc::UnboundedSender<Event>,
    stop: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            match crossterm::event::poll(INPUT_POLL_INTERVAL) {
                Ok(true) => match crossterm::event::read() {
                    Ok(ev) => {
                        if tx.send(ev).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                },
                Ok(false) => {}
                Err(_) => break,
            }
        }
    })
}

fn spawn_root_stream(
    client: CapyClient,
    thread_id: String,
    initial_cursor: Option<String>,
    tx: mpsc::UnboundedSender<AttachAction>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut cursor = initial_cursor;
        let mut backoff = Duration::from_secs(2);

        loop {
            let stream_res = client
                .stream_thread(
                    &thread_id,
                    StreamOptions {
                        after: cursor.clone(),
                        until_run: false,
                        max_reconnects: None,
                    },
                )
                .await;

            match stream_res {
                Ok(mut stream) => {
                    backoff = Duration::from_secs(2);
                    let _ = tx.send(AttachAction::StreamHealthChanged(StreamHealth::Live));

                    loop {
                        let first = stream.next().await;
                        match first {
                            Some(Ok(frame)) => {
                                if let Some(id) = frame.id() {
                                    cursor = Some(id.to_owned());
                                }
                                let mut batch = vec![frame];
                                let mut pending_err: Option<ApiError> = None;
                                let deadline = Instant::now() + COALESCE_WINDOW;
                                while batch.len() < MAX_COALESCE_FRAMES {
                                    let rem = deadline.saturating_duration_since(Instant::now());
                                    if rem.is_zero() {
                                        break;
                                    }
                                    match tokio::time::timeout(rem, stream.next()).await {
                                        Ok(Some(Ok(next_frame))) => {
                                            if let Some(id) = next_frame.id() {
                                                cursor = Some(id.to_owned());
                                            }
                                            batch.push(next_frame);
                                        }
                                        Ok(Some(Err(err))) => {
                                            pending_err = Some(err);
                                            break;
                                        }
                                        Ok(None) | Err(_) => break,
                                    }
                                }
                                if tx.send(AttachAction::StreamFrames(batch)).is_err() {
                                    return;
                                }
                                if let Some(err) = pending_err {
                                    handle_stream_error(
                                        &client,
                                        &thread_id,
                                        &mut cursor,
                                        &mut backoff,
                                        err,
                                        &tx,
                                    )
                                    .await;
                                    break;
                                }
                            }
                            Some(Err(err)) => {
                                handle_stream_error(
                                    &client,
                                    &thread_id,
                                    &mut cursor,
                                    &mut backoff,
                                    err,
                                    &tx,
                                )
                                .await;
                                break;
                            }
                            None => {
                                tokio::time::sleep(backoff).await;
                                break;
                            }
                        }
                    }
                }
                Err(err) => {
                    handle_stream_error(&client, &thread_id, &mut cursor, &mut backoff, err, &tx)
                        .await;
                }
            }
        }
    })
}

async fn handle_stream_error(
    client: &CapyClient,
    thread_id: &str,
    cursor: &mut Option<String>,
    backoff: &mut Duration,
    err: ApiError,
    tx: &mpsc::UnboundedSender<AttachAction>,
) {
    match err {
        ApiError::RateLimited { retry_after } => {
            let wait = retry_after
                .unwrap_or(DEFAULT_POLL_FALLBACK)
                .max(Duration::from_secs(2));
            let _ = tx.send(AttachAction::StreamHealthChanged(
                StreamHealth::PollingFallback {
                    reason: format!("rate limited (429), polling every {}s", wait.as_secs()),
                },
            ));
            tokio::time::sleep(wait).await;

            // Bounded polling fallback step while 429 holds.
            if let Ok(thread) = client.get_thread(thread_id).await {
                let _ = tx.send(AttachAction::ThreadRefreshed(Box::new(thread)));
            }
            if let Ok(page) = client
                .list_messages(
                    thread_id,
                    &TranscriptPageParams {
                        after: cursor.clone(),
                        before: cursor.is_none().then(|| MAX_ULID_CURSOR.to_owned()),
                        limit: Some(50),
                    },
                )
                .await
            {
                if let Some(next_cursor) = select_tail_cursor(&page) {
                    *cursor = Some(next_cursor);
                }
                let frames: Vec<StreamFrame> = page
                    .items
                    .into_iter()
                    .map(|msg| StreamFrame {
                        raw: capy_api::RawSseFrame {
                            event: "transcript".to_owned(),
                            id: Some(msg.id.clone()),
                            data: String::new(),
                        },
                        event: StreamEvent::Transcript(Box::new(msg)),
                    })
                    .collect();
                if !frames.is_empty() {
                    let _ = tx.send(AttachAction::StreamFrames(frames));
                }
            }
        }
        other => {
            let _ = tx.send(AttachAction::StreamHealthChanged(
                StreamHealth::Reconnecting {
                    message: other.to_string(),
                },
            ));
            tokio::time::sleep(*backoff).await;
            *backoff = (*backoff * 2).min(Duration::from_secs(15));
        }
    }
}

fn spawn_subagent_stream(
    client: CapyClient,
    subagent_id: String,
    tx: mpsc::UnboundedSender<AttachAction>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut cursor = match client
            .list_subagent_messages(
                &subagent_id,
                &ForwardPageParams {
                    after: None,
                    limit: Some(50),
                },
            )
            .await
        {
            Ok(page) => {
                let next = page
                    .cursor
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .or_else(|| {
                        page.items
                            .iter()
                            .rev()
                            .find(|m| is_ulid_cursor(&m.id))
                            .map(|m| m.id.clone())
                    });
                let _ = tx.send(AttachAction::SubagentLoaded {
                    subagent_id: subagent_id.clone(),
                    messages: page.items,
                });
                next
            }
            Err(_) => None,
        };

        let mut backoff = Duration::from_secs(2);
        loop {
            match client
                .stream_subagent(
                    &subagent_id,
                    StreamOptions {
                        after: cursor.clone(),
                        until_run: false,
                        max_reconnects: None,
                    },
                )
                .await
            {
                Ok(mut stream) => {
                    backoff = Duration::from_secs(2);
                    while let Some(item) = stream.next().await {
                        match item {
                            Ok(frame) => {
                                if let Some(id) = frame.id() {
                                    cursor = Some(id.to_owned());
                                }
                                if tx
                                    .send(AttachAction::SubagentStreamFrames {
                                        subagent_id: subagent_id.clone(),
                                        frames: vec![frame],
                                    })
                                    .is_err()
                                {
                                    return;
                                }
                            }
                            Err(ApiError::RateLimited { retry_after }) => {
                                tokio::time::sleep(retry_after.unwrap_or(DEFAULT_POLL_FALLBACK))
                                    .await;
                                break;
                            }
                            Err(_) => break,
                        }
                    }
                }
                Err(ApiError::RateLimited { retry_after }) => {
                    tokio::time::sleep(retry_after.unwrap_or(DEFAULT_POLL_FALLBACK)).await;
                }
                Err(_) => {
                    tokio::time::sleep(backoff).await;
                    backoff = (backoff * 2).min(Duration::from_secs(15));
                }
            }
        }
    })
}

async fn sleep_or_pending(delay: Option<Duration>) {
    match delay {
        Some(d) => tokio::time::sleep(d).await,
        None => std::future::pending::<()>().await,
    }
}

fn emit_osc7577_resume(
    canonical_id: &str,
    params: &AttachParams,
    reduced_motion: bool,
    policy: crate::term::OscPolicy,
) {
    let cmd = ResumeCommand::attach(canonical_id)
        .with_subagents(params.subagents)
        .with_ui_flags(reduced_motion, params.no_mouse, !policy.is_enabled());
    let cwd = std::env::current_dir()
        .ok()
        .and_then(|p| p.to_str().map(ToOwned::to_owned));
    if let Ok(Some(seq)) = osc7577::encode_resume_from_env(&cmd, cwd.as_deref(), policy) {
        write_raw_stdout(seq.as_bytes());
    }
}

fn sync_osc7501(state: &AttachState, tracker: &mut StatusTracker) {
    let Some(thread) = state.thread.as_ref() else {
        return;
    };
    let root = build_root_status_record(thread);
    let children: Vec<StatusRecord> = state
        .subagents
        .iter()
        .filter_map(build_subagent_status_record)
        .collect();

    if let Ok(sequences) = tracker.sync(&root, &children) {
        for seq in sequences {
            write_raw_stdout(seq.as_bytes());
        }
    }
}

fn build_root_status_record(thread: &Thread) -> StatusRecord {
    let (status_state, blocked_kind) = if thread.needs_you {
        let kind = match thread.ask.as_ref().map(|a| &a.kind) {
            Some(ThreadAskKind::Environment | ThreadAskKind::Mcp | ThreadAskKind::Credits) => {
                BlockedKind::Auth
            }
            Some(ThreadAskKind::Desktop | ThreadAskKind::Terminal) => BlockedKind::Permission,
            _ => BlockedKind::Question,
        };
        (StatusState::Blocked, Some(kind))
    } else {
        let st = match thread.status {
            ThreadStatus::Working | ThreadStatus::Waiting => StatusState::Working,
            ThreadStatus::Failed => StatusState::Error,
            ThreadStatus::Idle | ThreadStatus::Archived | ThreadStatus::Unknown(_) => {
                StatusState::Idle
            }
        };
        (st, None)
    };

    let mut rec = StatusRecord::root(status_state).with_app("capy");
    if let Some(kind) = blocked_kind {
        rec = rec.with_kind(kind);
    }
    if let Some(title) = thread.title.as_deref() {
        rec = rec.with_title(title);
    }
    if let Some(ask_text) = thread.ask.as_ref().and_then(|a| a.text.as_deref()) {
        // StatusTracker omits `msg` on Blocked records by default (privacy redaction).
        rec = rec.with_msg(ask_text);
    }
    rec
}

fn build_subagent_status_record(sa: &Subagent) -> Option<StatusRecord> {
    let sanitized_segments: Vec<String> = sa
        .subagent_path
        .split('.')
        .map(|seg| {
            seg.chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+'))
                .take(24)
                .collect::<String>()
        })
        .filter(|s| !s.is_empty())
        .collect();

    let raw_id = if sanitized_segments.is_empty() {
        format!("subagent/{}", sanitize_id_token(&sa.id))
    } else {
        format!("subagent/{}", sanitized_segments.join("/"))
    };
    let id = StatusId::parse(&raw_id).ok()?;
    let st = match sa.status {
        SubagentStatus::Working | SubagentStatus::Waiting => StatusState::Working,
        SubagentStatus::Done => StatusState::Done,
        SubagentStatus::Failed => StatusState::Error,
        SubagentStatus::Idle | SubagentStatus::Unknown(_) => StatusState::Idle,
    };

    let mut rec = StatusRecord::child(id, st).with_app("capy");
    if let Some(title) = sa.title.as_deref() {
        rec = rec.with_title(sanitize_single_line(title));
    }
    Some(rec)
}

fn sanitize_id_token(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        .take(32)
        .collect();
    if cleaned.is_empty() {
        "child".to_owned()
    } else {
        cleaned
    }
}

fn open_external_url(url: &str) {
    let Ok(valid) = validate_http_url(url) else {
        return;
    };

    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        c.arg(valid);
        c
    };

    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = Command::new("cmd");
        c.args(["/C", "start", "", valid]);
        c
    };

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(valid);
        c
    };

    let _ = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn write_raw_stdout(bytes: &[u8]) {
    let mut stdout = io::stdout();
    let _ = stdout.write_all(bytes);
    let _ = stdout.flush();
}
