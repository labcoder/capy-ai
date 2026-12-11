//! Lean TEA event loop, frame rendering, and side-effect dispatch for `capy attach`.

use std::io::{self, IsTerminal as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use capy_api::models::{ModelSelection, SendMessageRequest};
use capy_api::{CapyClient, ForwardPageParams, TranscriptPageParams};
use crossterm::event::Event;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::cmd::load_authenticated_client;
use crate::cmd::messages::{MAX_ULID_CURSOR, select_tail_cursor, upload_attachments};
use crate::exit::{CliError, ExitCode};
use crate::output::OutputConfig;
use crate::term::OscPolicy;
use crate::term::guard::{TerminalGuard, TerminalGuardOptions};
use crate::term::osc7501::{OwnershipMode, StatusTracker};
use crate::tui::AttachParams;
use crate::tui::images::{
    ImageConfig, ImageLoadRequest, ImageStatus, MAX_IMAGE_BYTES, decode_image_bytes,
};
use crate::tui::motion::MotionController;
use crate::tui::osc_backend::{Osc8Backend, SYNC_UPDATE_BEGIN, SYNC_UPDATE_END, flush_links};
use crate::tui::osc_sync::{
    clear_osc_on_exit, copy_to_clipboard, emit_osc7577_resume, open_external_url, sync_osc7501,
    write_raw_stdout,
};
use crate::tui::state::{AttachAction, AttachEffect, AttachState, reduce};
use crate::tui::stream_worker::{spawn_root_stream, spawn_subagent_stream};
use crate::tui::theme::Theme;
use crate::tui::widgets;

const INPUT_POLL_INTERVAL: Duration = Duration::from_millis(25);

/// Mutable runtime handles owned by the event loop and effect dispatcher.
struct RuntimeContext<'a> {
    client: &'a CapyClient,
    action_tx: &'a mpsc::UnboundedSender<AttachAction>,
    guard: &'a mut TerminalGuard,
    motion: &'a mut MotionController,
    status_tracker: &'a mut StatusTracker,
    osc_policy: OscPolicy,
    subagent_stream_task: &'a mut Option<JoinHandle<()>>,
}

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

    let (client, cfg) = load_authenticated_client()?;
    let density = if params.compact {
        crate::config::UiDensity::Compact
    } else {
        cfg.ui.density
    };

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

    let theme_preset = params.theme.unwrap_or(cfg.ui.theme);
    let theme = Theme::with_preset(out.color, out.caps.color, theme_preset);
    let mut motion = MotionController::new(reduced_motion);
    let mut status_tracker = StatusTracker::new(OwnershipMode::Attach, osc_policy);
    let image_config = ImageConfig::from_caps(out.caps, osc_policy);
    let mut state = AttachState::new(&canonical_id, params.subagents, !params.no_mouse)
        .with_image_settings(params.images, image_config)
        .with_density(density)
        .with_theme_preset(theme_preset)
        .with_reduced_motion(reduced_motion);

    let init_effects = reduce(
        &mut state,
        AttachAction::InitialLoaded {
            thread: Box::new(thread),
            messages: msg_page.items,
            subagents: sa_page.items,
            before_cursor: msg_page.before_cursor,
        },
    );

    let (action_tx, mut action_rx) = mpsc::unbounded_channel::<AttachAction>();
    let (term_tx, mut term_rx) = mpsc::unbounded_channel::<Event>();
    let input_stop = Arc::new(AtomicBool::new(false));
    let input_thread = spawn_input_reader(term_tx, Arc::clone(&input_stop));

    let models_client = client.clone();
    let models_tx = action_tx.clone();
    tokio::spawn(async move {
        if let Ok(resp) = models_client.list_models().await {
            let _ = models_tx.send(AttachAction::ModelsLoaded(resp));
        }
    });

    let root_stream_task = spawn_root_stream(
        client.clone(),
        canonical_id,
        initial_cursor,
        action_tx.clone(),
    );
    let mut subagent_stream_task: Option<JoinHandle<()>> = None;

    let mut ctx = RuntimeContext {
        client: &client,
        action_tx: &action_tx,
        guard: &mut guard,
        motion: &mut motion,
        status_tracker: &mut status_tracker,
        osc_policy,
        subagent_stream_task: &mut subagent_stream_task,
    };
    execute_effects(init_effects, &state, &mut ctx);

    let mut last_frame_at = Instant::now();
    let loop_result = run_event_loop(
        &mut terminal,
        &mut state,
        theme,
        &mut ctx,
        &mut action_rx,
        &mut term_rx,
        &mut last_frame_at,
    )
    .await;

    // Clean shutdown: stop input thread, cancel SSE workers, clear OSC 7501 & OSC 7577.
    input_stop.store(true, Ordering::Relaxed);
    root_stream_task.abort();
    if let Some(handle) = subagent_stream_task.take() {
        handle.abort();
    }
    clear_osc_on_exit(&mut status_tracker, osc_policy);

    drop(terminal);
    drop(guard);
    let _ = input_thread.join();

    loop_result?;
    Ok(ExitCode::Ok)
}

async fn run_event_loop(
    terminal: &mut Terminal<Osc8Backend<CrosstermBackend<io::Stdout>>>,
    state: &mut AttachState,
    theme: Theme,
    ctx: &mut RuntimeContext<'_>,
    action_rx: &mut mpsc::UnboundedReceiver<AttachAction>,
    term_rx: &mut mpsc::UnboundedReceiver<Event>,
    last_frame_at: &mut Instant,
) -> Result<(), CliError> {
    draw_frame(terminal, state, theme, ctx, last_frame_at)?;

    while !state.should_quit {
        ctx.motion.set_ambient_motion(state.has_ambient_backdrop());
        let tick_delay = ctx.motion.next_tick();
        let mut motion_ticked = false;

        tokio::select! {
            biased;
            maybe_ev = term_rx.recv() => {
                let Some(ev) = maybe_ev else { break; };
                handle_term_event(ev, state, ctx);
                while let Ok(ev) = term_rx.try_recv() {
                    handle_term_event(ev, state, ctx);
                }
            }
            maybe_action = action_rx.recv() => {
                let Some(act) = maybe_action else { break; };
                let effects = reduce(state, act);
                execute_effects(effects, state, ctx);
                while let Ok(act) = action_rx.try_recv() {
                    let effects = reduce(state, act);
                    execute_effects(effects, state, ctx);
                }
            }
            () = sleep_or_pending(tick_delay) => {
                let effects = reduce(state, AttachAction::Tick);
                execute_effects(effects, state, ctx);
                motion_ticked = true;
            }
        }

        ctx.motion.set_streaming(state.is_streaming());

        if state.should_quit {
            break;
        }
        if state.dirty || motion_ticked {
            draw_frame(terminal, state, theme, ctx, last_frame_at)?;
        }
    }

    Ok(())
}

fn handle_term_event(ev: Event, state: &mut AttachState, ctx: &mut RuntimeContext<'_>) {
    let action = match ev {
        Event::Key(key) => Some(AttachAction::Key(key)),
        Event::Paste(text) => Some(AttachAction::Paste(text)),
        Event::Mouse(mouse) => Some(AttachAction::Mouse(mouse)),
        Event::FocusGained => {
            ctx.motion.set_focused(true);
            Some(AttachAction::FocusChanged(true))
        }
        Event::FocusLost => {
            ctx.motion.set_focused(false);
            Some(AttachAction::FocusChanged(false))
        }
        Event::Resize(w, h) => Some(AttachAction::Resize(w, h)),
    };

    if let Some(action) = action {
        let effects = reduce(state, action);
        execute_effects(effects, state, ctx);
    }
}

fn draw_frame(
    terminal: &mut Terminal<Osc8Backend<CrosstermBackend<io::Stdout>>>,
    state: &mut AttachState,
    theme: Theme,
    ctx: &mut RuntimeContext<'_>,
    last_frame_at: &mut Instant,
) -> Result<(), CliError> {
    let now = Instant::now();
    let elapsed = now.saturating_duration_since(*last_frame_at);
    *last_frame_at = now;

    write_raw_stdout(SYNC_UPDATE_BEGIN);

    let osc_policy = terminal.backend().policy();
    let effective_theme = theme.with_selected_preset(state.theme_preset);
    let mut frame_regions = widgets::FrameRegions::default();
    {
        let completed = terminal
            .draw(|frame| {
                let regions = widgets::render(frame, state, effective_theme, ctx.motion);
                ctx.motion.apply(
                    elapsed,
                    frame.buffer_mut(),
                    &regions.motion,
                    &regions.excluded_rects,
                );
                frame_regions = regions;
            })
            .map_err(CliError::Io)?;

        let mut stdout = io::stdout();
        let _ = flush_links(
            osc_policy,
            &frame_regions.links,
            completed.buffer,
            &mut stdout,
        );
    }
    terminal
        .backend_mut()
        .set_links(frame_regions.links.clone());

    write_raw_stdout(SYNC_UPDATE_END);

    state.last_viewport_height = frame_regions.viewport_height;
    state.last_max_scroll = frame_regions.max_scroll;
    if state.follow {
        state.scroll_offset = 0;
    } else {
        state.scroll_offset = state.scroll_offset.min(state.last_max_scroll);
    }
    state.dirty = false;
    spawn_image_downloads(
        ctx.client,
        state,
        &frame_regions.image_requests,
        ctx.action_tx,
    );
    Ok(())
}

#[allow(clippy::cast_precision_loss)]
fn spawn_image_downloads(
    client: &CapyClient,
    state: &mut AttachState,
    requests: &[ImageLoadRequest],
    tx: &mpsc::UnboundedSender<AttachAction>,
) {
    for req in requests {
        if !matches!(state.image_cache.status(&req.file_id), ImageStatus::Idle) {
            continue;
        }
        if req.size_bytes.is_finite() && req.size_bytes > MAX_IMAGE_BYTES as f64 {
            state.image_cache.mark_too_large(req.file_id.clone());
            state.dirty = true;
            continue;
        }
        state.image_cache.mark_loading(req.file_id.clone());
        state.dirty = true;

        let client = client.clone();
        let thread_id = state.thread_id.clone();
        let file_id = req.file_id.clone();
        let tx = tx.clone();
        tokio::spawn(async move {
            match client
                .download_file(&thread_id, &file_id, MAX_IMAGE_BYTES)
                .await
            {
                Ok(bytes) => {
                    let decoded =
                        tokio::task::spawn_blocking(move || decode_image_bytes(&bytes)).await;
                    match decoded {
                        Ok(Ok(img)) => {
                            let _ = tx.send(AttachAction::ImageLoaded {
                                file_id,
                                image: Arc::new(img),
                            });
                        }
                        Ok(Err(error)) => {
                            let _ = tx.send(AttachAction::ImageFailed { file_id, error });
                        }
                        Err(join_err) => {
                            let _ = tx.send(AttachAction::ImageFailed {
                                file_id,
                                error: format!("decode task failed: {join_err}"),
                            });
                        }
                    }
                }
                Err(capy_api::ApiError::FileTooLarge { .. }) => {
                    let _ = tx.send(AttachAction::ImageTooLarge { file_id });
                }
                Err(err) => {
                    let _ = tx.send(AttachAction::ImageFailed {
                        file_id,
                        error: err.to_string(),
                    });
                }
            }
        });
    }
}

fn execute_effects(effects: Vec<AttachEffect>, state: &AttachState, ctx: &mut RuntimeContext<'_>) {
    for effect in effects {
        match effect {
            AttachEffect::SendMessage {
                text,
                files,
                delivery,
                model,
                client_key,
                was_conversation_ask,
            } => spawn_send_message(
                ctx.client.clone(),
                state.thread_id.clone(),
                ctx.action_tx.clone(),
                text,
                files,
                delivery,
                model,
                client_key,
                was_conversation_ask,
            ),
            AttachEffect::UploadFile { chip_id, path } => {
                spawn_upload_file(ctx.client.clone(), ctx.action_tx.clone(), chip_id, path);
            }
            AttachEffect::FocusSubagentStream(target) => {
                if let Some(handle) = ctx.subagent_stream_task.take() {
                    handle.abort();
                }
                if let Some(sa_id) = target {
                    *ctx.subagent_stream_task = Some(spawn_subagent_stream(
                        ctx.client.clone(),
                        sa_id,
                        ctx.action_tx.clone(),
                    ));
                }
            }
            AttachEffect::RefreshThread => {
                spawn_refresh(
                    ctx.client.clone(),
                    state.thread_id.clone(),
                    ctx.action_tx.clone(),
                    false,
                );
            }
            AttachEffect::RefreshAll => {
                spawn_refresh(
                    ctx.client.clone(),
                    state.thread_id.clone(),
                    ctx.action_tx.clone(),
                    true,
                );
            }
            AttachEffect::InterruptThread => {
                spawn_interrupt(
                    ctx.client.clone(),
                    state.thread_id.clone(),
                    ctx.action_tx.clone(),
                );
            }
            AttachEffect::SetMouseCapture(enabled) => {
                let _ = ctx.guard.set_mouse_capture(enabled);
            }
            AttachEffect::OpenUrl(url) => open_external_url(&url),
            AttachEffect::CopyToClipboard(text) => copy_to_clipboard(&text, ctx.osc_policy),
            AttachEffect::LoadOlderMessages { thread_id, before } => {
                spawn_load_older_messages(
                    ctx.client.clone(),
                    thread_id,
                    before,
                    ctx.action_tx.clone(),
                );
            }
            AttachEffect::TriggerModalMotion => ctx.motion.trigger_modal_open(),
            AttachEffect::TriggerDrawerMotion => ctx.motion.trigger_drawer_open(),
            AttachEffect::ClearModalMotion => ctx.motion.clear_modal_transitions(),
            AttachEffect::MissionSlash { .. } => {}
            AttachEffect::SyncOsc7501 => sync_osc7501(state, ctx.status_tracker),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_send_message(
    client: CapyClient,
    thread_id: String,
    tx: mpsc::UnboundedSender<AttachAction>,
    text: String,
    files: Vec<capy_api::models::MessageFile>,
    delivery: capy_api::models::DeliveryMode,
    model: Option<String>,
    client_key: String,
    was_conversation_ask: bool,
) {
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

fn spawn_upload_file(
    client: CapyClient,
    tx: mpsc::UnboundedSender<AttachAction>,
    chip_id: u64,
    path: std::path::PathBuf,
) {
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

fn spawn_refresh(
    client: CapyClient,
    thread_id: String,
    tx: mpsc::UnboundedSender<AttachAction>,
    include_subagents: bool,
) {
    tokio::spawn(async move {
        if let Ok(thread) = client.get_thread(&thread_id).await {
            let _ = tx.send(AttachAction::ThreadRefreshed(Box::new(thread)));
        }
        if include_subagents
            && let Ok(page) = client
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

fn spawn_load_older_messages(
    client: CapyClient,
    thread_id: String,
    before: String,
    tx: mpsc::UnboundedSender<AttachAction>,
) {
    tokio::spawn(async move {
        let params = TranscriptPageParams {
            after: None,
            before: Some(before),
            limit: Some(50),
        };
        match client.list_messages(&thread_id, &params).await {
            Ok(page) => {
                let _ = tx.send(AttachAction::OlderMessagesLoaded {
                    messages: page.items,
                    before_cursor: page.before_cursor,
                });
            }
            Err(err) => {
                let _ = tx.send(AttachAction::OlderMessagesFailed(err.to_string()));
            }
        }
    });
}

fn spawn_interrupt(client: CapyClient, thread_id: String, tx: mpsc::UnboundedSender<AttachAction>) {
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

pub(crate) fn spawn_input_reader(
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

pub(crate) async fn sleep_or_pending(delay: Option<Duration>) {
    match delay {
        Some(d) => tokio::time::sleep(d).await,
        None => std::future::pending::<()>().await,
    }
}
