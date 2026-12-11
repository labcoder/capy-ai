//! Lean TEA event loop, terminal guard, and OSC 7501/7577 lifecycle for `capy tui`.

use std::io::{self, IsTerminal as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use capy_api::CapyClient;
use capy_api::models::{Captain, Thread};
use crossterm::event::Event;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::cmd::load_authenticated_client;
use crate::config::{resolve_project_for_read, resolve_splash_enabled};
use crate::exit::{CliError, ExitCode};
use crate::output::OutputConfig;
use crate::term::OscPolicy;
use crate::term::guard::{TerminalGuard, TerminalGuardOptions};
use crate::term::osc7501::{OwnershipMode, StatusTracker};
use crate::tui::images::{
    ImageConfig, ImageLoadRequest, ImageStatus, MAX_IMAGE_BYTES, decode_image_bytes,
};
use crate::tui::mission::loader::{
    SNAPSHOT_REFRESH_INTERVAL, fetch_snapshot, spawn_crew_loader, spawn_digest_loader,
    spawn_focused_thread_worker, spawn_inbox_reply, spawn_interrupt, spawn_load_older_messages,
    spawn_overview_loader, spawn_refresh_thread, spawn_send_message, spawn_snapshot_refresh,
    spawn_subagent_worker, spawn_upload_file,
};
use crate::tui::mission::state::{
    MissionAction, MissionEffect, MissionState, NarrowPane, reduce, sync_chat_focus,
};
use crate::tui::mission::view;
use crate::tui::mission::{MissionParams, MissionView};
use crate::tui::motion::MotionController;
use crate::tui::osc_backend::{Osc8Backend, SYNC_UPDATE_BEGIN, SYNC_UPDATE_END, flush_links};
use crate::tui::osc_sync::{
    clear_osc_on_exit, copy_to_clipboard, emit_osc7577_tui_resume, open_external_url,
    sync_mission_osc7501, write_raw_stdout,
};
use crate::tui::runner::{sleep_or_pending, spawn_input_reader};
use crate::tui::theme::Theme;

const FRESHNESS_TICK_INTERVAL: Duration = Duration::from_secs(5);

struct MissionRuntime<'a> {
    client: &'a CapyClient,
    project_id: Option<String>,
    action_tx: &'a mpsc::UnboundedSender<MissionAction>,
    guard: &'a mut TerminalGuard,
    motion: &'a mut MotionController,
    status_tracker: &'a mut StatusTracker,
    osc_policy: OscPolicy,
    focused_thread_task: &'a mut Option<JoinHandle<()>>,
    subagent_stream_task: &'a mut Option<JoinHandle<()>>,
    last_snapshot_at: &'a mut Instant,
}

/// Runs full-screen `capy tui` Mission Control.
#[allow(clippy::too_many_lines)]
pub async fn run_mission(params: MissionParams, out: OutputConfig) -> Result<ExitCode, CliError> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(CliError::Usage(
            "capy tui requires an interactive terminal (TTY)".to_owned(),
        ));
    }
    if out.is_json() || out.is_quiet() {
        return Err(CliError::Usage(
            "capy tui cannot be used with --json or --quiet".to_owned(),
        ));
    }

    let (client, cfg) = load_authenticated_client()?;
    let density = if params.compact {
        crate::config::UiDensity::Compact
    } else {
        cfg.ui.density
    };
    let resolved_project = resolve_project_for_read(&client, params.project.as_deref()).await?;
    let project_id = resolved_project.as_ref().map(|p| p.id.clone());
    let project_label = resolved_project
        .as_ref()
        .map(|p| format!("{} · {}", p.code, p.name));
    let resume_project = resolved_project
        .as_ref()
        .map(|p| p.code.clone())
        .or_else(|| params.project.clone());

    // Preflight snapshot & optional --captain / --thread resolution before entering raw mode
    // so auth/not-found/ambiguous errors exit cleanly with their contract exit codes.
    let (captains, mut threads) = fetch_snapshot(&client, project_id.as_deref()).await?;
    let initial_captain_id = match params.captain.as_deref() {
        Some(sel) => Some(resolve_captain_in_snapshot(&client, &captains, sel).await?),
        None => None,
    };
    if let Some(ref tid) = params.thread
        && !captains.iter().any(|c| &c.id == tid)
        && !threads.iter().any(|t| &t.id == tid)
    {
        let fetched = client.get_thread(tid).await?;
        threads.insert(0, fetched);
    }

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

    emit_osc7577_tui_resume(
        resume_project.as_deref(),
        reduced_motion,
        params.no_mouse,
        osc_policy,
    );

    let backend = Osc8Backend::new(CrosstermBackend::new(io::stdout()), osc_policy);
    let mut terminal = Terminal::new(backend).map_err(CliError::Io)?;
    terminal.clear().map_err(CliError::Io)?;

    let theme_preset = params.theme.unwrap_or(cfg.ui.theme);
    let splash_enabled = resolve_splash_enabled(params.no_splash, cfg.ui.splash, true);
    let theme = Theme::with_preset(out.color, out.caps.color, theme_preset);
    let mut motion = MotionController::new(reduced_motion);
    let mut status_tracker = StatusTracker::new(OwnershipMode::Dashboard, osc_policy);
    let image_config = ImageConfig::from_caps(out.caps, osc_policy);
    let mut state = MissionState::new(params.view, project_label, !params.no_mouse)
        .with_image_settings(params.images, image_config)
        .with_density(density)
        .with_theme_preset(theme_preset)
        .with_splash(splash_enabled)
        .with_reduced_motion(reduced_motion);
    if let Ok(size) = terminal.size() {
        state.viewport_width = size.width;
    }

    let mut init_effects = reduce(
        &mut state,
        MissionAction::SnapshotLoaded { captains, threads },
    );
    seed_initial_selection(
        &mut state,
        initial_captain_id.as_deref(),
        params.thread.as_deref(),
        &mut init_effects,
    );

    let (action_tx, mut action_rx) = mpsc::unbounded_channel::<MissionAction>();
    let (term_tx, mut term_rx) = mpsc::unbounded_channel::<Event>();
    let input_stop = Arc::new(AtomicBool::new(false));
    let input_thread = spawn_input_reader(term_tx, Arc::clone(&input_stop));

    let mut focused_thread_task: Option<JoinHandle<()>> = None;
    let mut subagent_stream_task: Option<JoinHandle<()>> = None;
    let mut last_snapshot_at = Instant::now();

    let models_client = client.clone();
    let models_tx = action_tx.clone();
    tokio::spawn(async move {
        if let Ok(resp) = models_client.list_models().await {
            let _ = models_tx.send(MissionAction::ModelsLoaded(resp));
        }
    });

    let mut rt = MissionRuntime {
        client: &client,
        project_id,
        action_tx: &action_tx,
        guard: &mut guard,
        motion: &mut motion,
        status_tracker: &mut status_tracker,
        osc_policy,
        focused_thread_task: &mut focused_thread_task,
        subagent_stream_task: &mut subagent_stream_task,
        last_snapshot_at: &mut last_snapshot_at,
    };
    execute_effects(init_effects, &state, &mut rt);

    let mut last_frame_at = Instant::now();
    let loop_result = run_event_loop(
        &mut terminal,
        &mut state,
        theme,
        &mut rt,
        &mut action_rx,
        &mut term_rx,
        &mut last_frame_at,
    )
    .await;

    // Clean teardown: stop input thread, abort SSE workers, clear OSC 7501 & OSC 7577.
    input_stop.store(true, Ordering::Relaxed);
    if let Some(handle) = focused_thread_task.take() {
        handle.abort();
    }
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

async fn resolve_captain_in_snapshot(
    client: &CapyClient,
    captains: &[Captain],
    selector: &str,
) -> Result<String, CliError> {
    let sel = selector.trim();
    if sel.is_empty() {
        return Err(CliError::Usage(
            "captain selector cannot be empty".to_owned(),
        ));
    }
    if let Some(exact) = captains.iter().find(|c| c.id == sel) {
        return Ok(exact.id.clone());
    }
    let exact_name: Vec<&Captain> = captains.iter().filter(|c| c.name == sel).collect();
    if let [only] = exact_name.as_slice() {
        return Ok(only.id.clone());
    }
    if exact_name.len() > 1 {
        return Err(CliError::Usage(format!(
            "ambiguous captain name '{sel}'; pass an explicit jam_... ID"
        )));
    }
    let ci_name: Vec<&Captain> = captains
        .iter()
        .filter(|c| c.name.eq_ignore_ascii_case(sel))
        .collect();
    if let [only] = ci_name.as_slice() {
        return Ok(only.id.clone());
    }
    if ci_name.len() > 1 {
        return Err(CliError::Usage(format!(
            "ambiguous captain name '{sel}'; pass an explicit jam_... ID"
        )));
    }
    if sel.starts_with("jam_") {
        let cap = client.get_captain(sel).await?;
        return Ok(cap.id);
    }
    Err(CliError::NotFound(format!("captain '{sel}' not found")))
}

fn seed_initial_selection(
    state: &mut MissionState,
    captain_id: Option<&str>,
    thread_id: Option<&str>,
    effects: &mut Vec<MissionEffect>,
) {
    if matches!(state.view, MissionView::Overview | MissionView::Map)
        && state.overview.should_lazy_load()
    {
        state.overview.mark_loading();
        effects.push(MissionEffect::LoadOverview);
    }
    if state.view == MissionView::Map {
        state.sync_map_and_lazy_load(effects);
    }
    if let Some(cap_id) = captain_id {
        state.tree.expanded_captains.clear();
        if state.tree.expand_captain(cap_id) {
            effects.push(MissionEffect::LoadCaptainCrew(cap_id.to_owned()));
        }
        if thread_id.is_none() {
            state.tree.focus_thread_row(cap_id);
            state.activate_thread(cap_id, effects);
        }
    }

    if let Some(tid) = thread_id {
        if let Some(t) = state.tree.find_thread(tid)
            && let Some(cap) = t.captain.as_ref()
        {
            state.tree.expanded_captains.clear();
            if state.tree.expand_captain(&cap.jam_id) {
                effects.push(MissionEffect::LoadCaptainCrew(cap.jam_id.clone()));
            }
        }
        state.tree.focus_thread_row(tid);
        state.activate_thread(tid, effects);
        if state.view == MissionView::Captains {
            state.narrow_pane = NarrowPane::Chat;
        }
        return;
    }

    if state.active_thread_id.is_none() {
        if let Some(latest_cap) = state
            .tree
            .latest_activity_captain_id()
            .or_else(|| state.tree.captains.first().map(|c| c.id.clone()))
        {
            if state.tree.expand_captain(&latest_cap) {
                effects.push(MissionEffect::LoadCaptainCrew(latest_cap.clone()));
            }
            state.tree.focus_thread_row(&latest_cap);
            state.activate_thread(&latest_cap, effects);
        } else if let Some(first_thread) =
            state.tree.standalone.first().map(|t: &Thread| t.id.clone())
        {
            state.tree.focus_thread_row(&first_thread);
            state.activate_thread(&first_thread, effects);
        }
    }
}

async fn run_event_loop(
    terminal: &mut Terminal<Osc8Backend<CrosstermBackend<io::Stdout>>>,
    state: &mut MissionState,
    theme: Theme,
    rt: &mut MissionRuntime<'_>,
    action_rx: &mut mpsc::UnboundedReceiver<MissionAction>,
    term_rx: &mut mpsc::UnboundedReceiver<Event>,
    last_frame_at: &mut Instant,
) -> Result<(), CliError> {
    draw_frame(terminal, state, theme, rt, last_frame_at)?;

    while !state.should_quit {
        rt.motion.set_ambient_motion(state.has_ambient_backdrop());
        let motion_tick = rt.motion.next_tick();
        let splash_delay = if state.splash.active
            && state.splash.mode == crate::tui::dither::SplashMode::Startup
        {
            Some(Duration::from_millis(
                crate::tui::dither::SPLASH_DURATION_MS.saturating_sub(state.splash.elapsed_ms),
            ))
        } else {
            None
        };
        let snapshot_delay = if state.window_focused {
            let elapsed = rt.last_snapshot_at.elapsed();
            Some(SNAPSHOT_REFRESH_INTERVAL.saturating_sub(elapsed))
        } else {
            // Focus-out pauses all refresh timers cleanly.
            None
        };
        let freshness_delay = if state.window_focused && !rt.motion.is_reduced_motion() {
            Some(FRESHNESS_TICK_INTERVAL)
        } else {
            None
        };

        let mut motion_ticked = false;

        tokio::select! {
            biased;
            maybe_ev = term_rx.recv() => {
                let Some(ev) = maybe_ev else { break; };
                handle_term_event(ev, state, rt);
                while let Ok(ev) = term_rx.try_recv() {
                    handle_term_event(ev, state, rt);
                }
            }
            maybe_action = action_rx.recv() => {
                let Some(act) = maybe_action else { break; };
                apply_action(act, state, rt);
                while let Ok(act) = action_rx.try_recv() {
                    apply_action(act, state, rt);
                }
            }
            () = sleep_or_pending(motion_tick) => {
                let effects = reduce(state, MissionAction::Tick);
                execute_effects(effects, state, rt);
                motion_ticked = true;
            }
            () = sleep_or_pending(splash_delay) => {
                if state.splash.active
                    && state.splash.mode == crate::tui::dither::SplashMode::Startup
                {
                    state.splash.dismiss();
                    state.dirty = true;
                }
            }
            () = sleep_or_pending(snapshot_delay) => {
                if !state.refreshing_snapshot {
                    state.refreshing_snapshot = true;
                    state.dirty = true;
                    *rt.last_snapshot_at = Instant::now();
                    spawn_snapshot_refresh(
                        rt.client.clone(),
                        rt.project_id.clone(),
                        rt.action_tx.clone(),
                    );
                }
            }
            () = sleep_or_pending(freshness_delay) => {
                let secs = rt.last_snapshot_at.elapsed().as_secs();
                let effects = reduce(state, MissionAction::FreshnessUpdated(secs));
                execute_effects(effects, state, rt);
            }
        }

        rt.motion.set_streaming(state.is_streaming());

        if state.should_quit {
            break;
        }
        if state.dirty || motion_ticked {
            draw_frame(terminal, state, theme, rt, last_frame_at)?;
        }
    }

    Ok(())
}

fn apply_action(action: MissionAction, state: &mut MissionState, rt: &mut MissionRuntime<'_>) {
    if matches!(action, MissionAction::SnapshotLoaded { .. }) {
        *rt.last_snapshot_at = Instant::now();
    }
    let effects = reduce(state, action);
    execute_effects(effects, state, rt);
}

fn handle_term_event(ev: Event, state: &mut MissionState, rt: &mut MissionRuntime<'_>) {
    let action = match ev {
        Event::Key(key) => Some(MissionAction::Key(key)),
        Event::Paste(text) => Some(MissionAction::Paste(text)),
        Event::Mouse(mouse) => Some(MissionAction::Mouse(mouse)),
        Event::FocusGained => {
            rt.motion.set_focused(true);
            Some(MissionAction::FocusChanged(true))
        }
        Event::FocusLost => {
            rt.motion.set_focused(false);
            Some(MissionAction::FocusChanged(false))
        }
        Event::Resize(w, h) => Some(MissionAction::Resize(w, h)),
    };

    if let Some(act) = action {
        let effects = reduce(state, act);
        execute_effects(effects, state, rt);
    }
}

fn draw_frame(
    terminal: &mut Terminal<Osc8Backend<CrosstermBackend<io::Stdout>>>,
    state: &mut MissionState,
    theme: Theme,
    rt: &mut MissionRuntime<'_>,
    last_frame_at: &mut Instant,
) -> Result<(), CliError> {
    sync_chat_focus(state);
    let now = Instant::now();
    let elapsed = now.saturating_duration_since(*last_frame_at);
    *last_frame_at = now;

    write_raw_stdout(SYNC_UPDATE_BEGIN);

    let osc_policy = terminal.backend().policy();
    let effective_theme = theme.with_selected_preset(state.theme_preset);
    let mut frame_regions = view::MissionFrameRegions::default();
    {
        let completed = terminal
            .draw(|frame| {
                let regions = view::render(frame, state, effective_theme, rt.motion);
                rt.motion.apply(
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

    if let Some(chat) = &mut state.chat {
        chat.last_viewport_height = frame_regions.chat_viewport_height;
        chat.last_max_scroll = frame_regions.chat_max_scroll;
        if !chat.follow {
            chat.scroll_offset = chat.scroll_offset.min(chat.last_max_scroll);
        }
    }
    state.digest.last_viewport_height = frame_regions.digest_viewport_height;
    state.digest.last_max_scroll = frame_regions.digest_max_scroll;
    state.digest.scroll = state.digest.scroll.min(state.digest.last_max_scroll);
    state.overview.last_viewport_height = frame_regions.overview_viewport_height;
    state.overview.last_max_scroll = frame_regions.overview_max_scroll;
    state.overview.scroll = state.overview.scroll.min(state.overview.last_max_scroll);
    state.dirty = false;
    spawn_chat_image_downloads(
        rt.client,
        state,
        &frame_regions.image_requests,
        rt.action_tx,
    );
    for (key, url) in frame_regions.avatar_image_requests {
        spawn_avatar_image_download(rt.client, state, key, url, rt.action_tx);
    }
    Ok(())
}

fn spawn_avatar_image_download(
    client: &CapyClient,
    state: &mut MissionState,
    key: String,
    url: String,
    tx: &mpsc::UnboundedSender<MissionAction>,
) {
    if !matches!(state.avatar_cache.status(&key), ImageStatus::Idle) {
        return;
    }
    state.avatar_cache.mark_loading(key.clone());
    state.dirty = true;

    let client = client.clone();
    let tx = tx.clone();
    tokio::spawn(async move {
        // Never send Authorization headers to public/presigned avatar image URLs.
        match client.download_public_bytes(&url, MAX_IMAGE_BYTES).await {
            Ok(bytes) => {
                let decoded = tokio::task::spawn_blocking(move || decode_image_bytes(&bytes)).await;
                match decoded {
                    Ok(Ok(img)) => {
                        let _ = tx.send(MissionAction::AvatarImageLoaded {
                            key,
                            image: Arc::new(img),
                        });
                    }
                    Ok(Err(error)) => {
                        let _ = tx.send(MissionAction::AvatarImageFailed { key, error });
                    }
                    Err(join_err) => {
                        let _ = tx.send(MissionAction::AvatarImageFailed {
                            key,
                            error: format!("decode task failed: {join_err}"),
                        });
                    }
                }
            }
            Err(capy_api::ApiError::FileTooLarge { .. }) => {
                let _ = tx.send(MissionAction::AvatarImageTooLarge { key });
            }
            Err(err) => {
                let _ = tx.send(MissionAction::AvatarImageFailed {
                    key,
                    error: err.to_string(),
                });
            }
        }
    });
}

#[allow(clippy::cast_precision_loss)]
fn spawn_chat_image_downloads(
    client: &CapyClient,
    state: &mut MissionState,
    requests: &[ImageLoadRequest],
    tx: &mpsc::UnboundedSender<MissionAction>,
) {
    let Some(chat) = &mut state.chat else {
        return;
    };
    let thread_id = chat.thread_id.clone();

    for req in requests {
        if !matches!(chat.image_cache.status(&req.file_id), ImageStatus::Idle) {
            continue;
        }
        if req.size_bytes.is_finite() && req.size_bytes > MAX_IMAGE_BYTES as f64 {
            chat.image_cache.mark_too_large(req.file_id.clone());
            state.dirty = true;
            continue;
        }
        chat.image_cache.mark_loading(req.file_id.clone());
        state.dirty = true;

        let client = client.clone();
        let thread_id = thread_id.clone();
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
                            let _ = tx.send(MissionAction::ImageLoaded {
                                thread_id,
                                file_id,
                                image: Arc::new(img),
                            });
                        }
                        Ok(Err(error)) => {
                            let _ = tx.send(MissionAction::ImageFailed {
                                thread_id,
                                file_id,
                                error,
                            });
                        }
                        Err(join_err) => {
                            let _ = tx.send(MissionAction::ImageFailed {
                                thread_id,
                                file_id,
                                error: format!("decode task failed: {join_err}"),
                            });
                        }
                    }
                }
                Err(capy_api::ApiError::FileTooLarge { .. }) => {
                    let _ = tx.send(MissionAction::ImageTooLarge { thread_id, file_id });
                }
                Err(err) => {
                    let _ = tx.send(MissionAction::ImageFailed {
                        thread_id,
                        file_id,
                        error: err.to_string(),
                    });
                }
            }
        });
    }
}

#[allow(clippy::too_many_lines)]
fn execute_effects(effects: Vec<MissionEffect>, state: &MissionState, rt: &mut MissionRuntime<'_>) {
    for effect in effects {
        match effect {
            MissionEffect::RefreshSnapshot => {
                *rt.last_snapshot_at = Instant::now();
                spawn_snapshot_refresh(
                    rt.client.clone(),
                    rt.project_id.clone(),
                    rt.action_tx.clone(),
                );
            }
            MissionEffect::LoadCaptainCrew(captain_id) => {
                spawn_crew_loader(rt.client.clone(), captain_id, rt.action_tx.clone());
            }
            MissionEffect::LoadCaptainDigest(captain_id) => {
                spawn_digest_loader(rt.client.clone(), captain_id, rt.action_tx.clone());
            }
            MissionEffect::LoadOverview => {
                spawn_overview_loader(
                    rt.client.clone(),
                    rt.project_id.clone(),
                    rt.action_tx.clone(),
                );
            }
            MissionEffect::FocusThread(thread_id) => {
                // Strict 1+1 SSE budget: abort prior thread + subagent streams immediately.
                if let Some(prev) = rt.focused_thread_task.take() {
                    prev.abort();
                }
                if let Some(prev_sa) = rt.subagent_stream_task.take() {
                    prev_sa.abort();
                }
                *rt.focused_thread_task = Some(spawn_focused_thread_worker(
                    rt.client.clone(),
                    thread_id,
                    rt.action_tx.clone(),
                ));
            }
            MissionEffect::FocusSubagentStream {
                thread_id,
                subagent_id,
            } => {
                if let Some(prev_sa) = rt.subagent_stream_task.take() {
                    prev_sa.abort();
                }
                if let Some(sa_id) = subagent_id {
                    *rt.subagent_stream_task = Some(spawn_subagent_worker(
                        rt.client.clone(),
                        thread_id,
                        sa_id,
                        rt.action_tx.clone(),
                    ));
                }
            }
            MissionEffect::SendMessage {
                thread_id,
                text,
                files,
                delivery,
                model,
                client_key,
                was_conversation_ask,
            } => {
                spawn_send_message(
                    rt.client.clone(),
                    thread_id,
                    rt.action_tx.clone(),
                    text,
                    files,
                    delivery,
                    model,
                    client_key,
                    was_conversation_ask,
                );
            }
            MissionEffect::SendInboxReply {
                thread_id,
                text,
                delivery,
                client_key,
            } => {
                spawn_inbox_reply(
                    rt.client.clone(),
                    thread_id,
                    rt.action_tx.clone(),
                    text,
                    delivery,
                    client_key,
                );
            }
            MissionEffect::UploadFile {
                thread_id,
                chip_id,
                path,
            } => {
                spawn_upload_file(
                    rt.client.clone(),
                    thread_id,
                    rt.action_tx.clone(),
                    chip_id,
                    path,
                );
            }
            MissionEffect::RefreshThread(thread_id) => {
                spawn_refresh_thread(rt.client.clone(), thread_id, rt.action_tx.clone(), false);
            }
            MissionEffect::RefreshActiveAll(thread_id) => {
                spawn_refresh_thread(rt.client.clone(), thread_id, rt.action_tx.clone(), true);
            }
            MissionEffect::InterruptThread(thread_id) => {
                spawn_interrupt(rt.client.clone(), thread_id, rt.action_tx.clone());
            }
            MissionEffect::SetMouseCapture(enabled) => {
                let _ = rt.guard.set_mouse_capture(enabled);
            }
            MissionEffect::OpenUrl(url) => open_external_url(&url),
            MissionEffect::CopyToClipboard(text) => copy_to_clipboard(&text, rt.osc_policy),
            MissionEffect::LoadOlderMessages { thread_id, before } => {
                spawn_load_older_messages(
                    rt.client.clone(),
                    thread_id,
                    before,
                    rt.action_tx.clone(),
                );
            }
            MissionEffect::TriggerModalMotion => rt.motion.trigger_modal_open(),
            MissionEffect::TriggerDrawerMotion => rt.motion.trigger_drawer_open(),
            MissionEffect::ClearModalMotion => rt.motion.clear_modal_transitions(),
            MissionEffect::SyncOsc7501 => {
                let rec = state.summary().to_osc7501_record();
                sync_mission_osc7501(&rec, rt.status_tracker);
            }
        }
    }
}
