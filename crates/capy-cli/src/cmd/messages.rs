//! Messaging, transcript listing, interrupt, and live SSE tailing.

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use capy_api::models::{
    Message, MessageFile, MessagePage, MessageSource, ModelSelection, SendMessageRequest,
    UploadFileSpec, validate_upload_specs,
};
use capy_api::stream::{
    EventStream, RunCompletion, RunPhase, StreamEvent, StreamFrame, StreamOptions,
    TranscriptReducer,
};
use capy_api::{CapyClient, TranscriptPageParams};

use crate::cli::{DeliveryArg, ReasoningArg};
use crate::exit::{CliError, ExitCode};
use crate::output::{OutputConfig, enum_label};
use crate::term::sanitize::sanitize_single_line;

/// Maximum valid 26-char Crockford Base32 ULID; `before=<MAX>` returns the newest page without HTTP 400.
pub(crate) const MAX_ULID_CURSOR: &str = "7ZZZZZZZZZZZZZZZZZZZZZZZZZ";

pub struct SendParams {
    pub thread_id: String,
    pub message: String,
    pub delivery: DeliveryArg,
    pub files: Vec<PathBuf>,
    pub model: Option<String>,
    pub reasoning: Option<ReasoningArg>,
    pub wait: bool,
}

pub async fn run_send(params: SendParams, out: OutputConfig) -> Result<ExitCode, CliError> {
    let (client, _) = super::load_authenticated_client()?;
    let uploaded_files = upload_attachments(&client, &params.files).await?;

    let mut req = SendMessageRequest::new(params.message);
    req.delivery = Some(params.delivery.to_api());
    if !uploaded_files.is_empty() {
        req.files = Some(uploaded_files);
    }
    req.model = params.model.map(|model_id| ModelSelection {
        model_id,
        reasoning_mode: params.reasoning.map(ReasoningArg::to_api),
        modes: None,
    });

    let receipt = client.send_message(&params.thread_id, &req).await?;

    if !params.wait {
        if out.is_json() {
            out.print_json(&receipt)?;
        } else if out.is_quiet() {
            out.print_ids([receipt.id.as_str()])?;
        } else {
            out.print_kv(&[
                ("id", receipt.id),
                ("deduped", receipt.deduped.to_string()),
                ("delivery", enum_label(&params.delivery.to_api())),
            ])?;
        }
        return Ok(ExitCode::Ok);
    }

    if out.is_tty() {
        eprintln!(
            "Sent {} ({}); waiting for run...",
            receipt.id,
            enum_label(&params.delivery.to_api())
        );
    }

    let (after, reducer) = if is_ulid_cursor(&receipt.id) {
        (Some(receipt.id.clone()), TranscriptReducer::new())
    } else {
        fetch_tail_cursor(&client, &params.thread_id).await?
    };

    tail_until_run(&client, &params.thread_id, after, false, reducer, out).await
}

pub async fn run_interrupt(thread_id: &str, out: OutputConfig) -> Result<ExitCode, CliError> {
    let (client, _) = super::load_authenticated_client()?;
    let receipt = client.interrupt_thread(thread_id).await?;
    if out.is_json() {
        out.print_json(&receipt)?;
    } else if out.is_quiet() {
        out.print_ids([receipt.id.as_str()])?;
    } else {
        out.print_kv(&[("id", receipt.id), ("deduped", receipt.deduped.to_string())])?;
    }
    Ok(ExitCode::Ok)
}

pub async fn run_messages(
    thread_id: &str,
    limit: Option<u32>,
    before: Option<String>,
    after: Option<String>,
    out: OutputConfig,
) -> Result<ExitCode, CliError> {
    let (client, _) = super::load_authenticated_client()?;
    let page = client
        .list_messages(
            thread_id,
            &TranscriptPageParams {
                after,
                before,
                limit,
            },
        )
        .await?;

    if out.is_json() {
        out.print_json(&page)?;
    } else if out.is_quiet() {
        out.print_ids(page.items.iter().map(|m| m.id.as_str()))?;
    } else if !out.is_tty() {
        let rows: Vec<Vec<String>> = page
            .items
            .iter()
            .map(|m| {
                vec![
                    m.id.clone(),
                    enum_label(&m.source),
                    m.created_at.clone(),
                    m.text.clone(),
                ]
            })
            .collect();
        out.print_table(&["ID", "SOURCE", "CREATED_AT", "TEXT"], &rows)?;
    } else if page.items.is_empty() {
        out.println_clean("(no messages)")?;
    } else {
        for msg in &page.items {
            println!("{}", format_tty_message(msg, out));
        }
    }

    Ok(ExitCode::Ok)
}

pub async fn run_tail(
    thread_id: &str,
    until_run: bool,
    subagents: bool,
    since: Option<String>,
    out: OutputConfig,
) -> Result<ExitCode, CliError> {
    let (client, _) = super::load_authenticated_client()?;

    let (initial_after, reducer) = if let Some(cursor) = since {
        (Some(cursor), TranscriptReducer::new())
    } else {
        fetch_tail_cursor(&client, thread_id).await?
    };

    if until_run {
        tail_until_run(&client, thread_id, initial_after, subagents, reducer, out).await
    } else {
        let stream = client
            .stream_thread(
                thread_id,
                StreamOptions {
                    after: initial_after,
                    until_run: false,
                    max_reconnects: None,
                },
            )
            .await?;
        drive_stream(stream, reducer, subagents, out).await?;
        Ok(ExitCode::Ok)
    }
}

/// Streams a thread with `until=run` until completion, mapping `NeedsYou` -> 10 and `Failed` -> 11.
pub(crate) async fn tail_until_run(
    client: &CapyClient,
    thread_id: &str,
    after: Option<String>,
    subagents: bool,
    reducer: TranscriptReducer,
    out: OutputConfig,
) -> Result<ExitCode, CliError> {
    let mut renderer = TailRenderer::new(reducer, subagents, out);
    let mut callback_err: Option<CliError> = None;

    let opts = StreamOptions {
        after,
        until_run: true,
        max_reconnects: None,
    };

    let res = tokio::select! {
        biased;
        _ = tokio::signal::ctrl_c() => {
            clear_tty_status_line(out);
            return Ok(ExitCode::Ok);
        }
        res = client.wait_for_run_completion_with(thread_id, opts, |frame| {
            if callback_err.is_none()
                && let Err(err) = renderer.on_frame(frame)
            {
                callback_err = Some(err);
            }
        }) => res,
    };

    renderer.finish();
    if let Some(err) = callback_err {
        return Err(err);
    }

    match res? {
        RunCompletion::Idle { .. } | RunCompletion::Archived { .. } => Ok(ExitCode::Ok),
        RunCompletion::NeedsYou { thread } => {
            let ask_hint = thread
                .ask
                .as_ref()
                .and_then(|a| a.text.as_deref())
                .map(sanitize_single_line)
                .filter(|s| !s.is_empty());
            match ask_hint {
                Some(text) => eprintln!("thread {} needs your input: {text}", thread.id),
                None => eprintln!("thread {} needs your input", thread.id),
            }
            Ok(ExitCode::NeedsYou)
        }
        RunCompletion::Failed { thread } => {
            eprintln!("thread {} run failed", thread.id);
            Ok(ExitCode::Failed)
        }
    }
}

/// Drives an open thread or subagent `EventStream` until done/error or Ctrl+C.
pub(crate) async fn drive_stream(
    mut stream: EventStream,
    reducer: TranscriptReducer,
    subagents: bool,
    out: OutputConfig,
) -> Result<(), CliError> {
    let mut renderer = TailRenderer::new(reducer, subagents, out);

    loop {
        tokio::select! {
            biased;
            _ = tokio::signal::ctrl_c() => {
                renderer.finish();
                return Ok(());
            }
            next = stream.next() => {
                match next {
                    Some(Ok(frame)) => {
                        renderer.on_frame(&frame)?;
                        if let StreamEvent::Error(err) = frame.event {
                            renderer.finish();
                            return Err(CliError::Api(err.into_api_error()));
                        }
                    }
                    Some(Err(err)) => {
                        renderer.finish();
                        return Err(CliError::Api(err));
                    }
                    None => {
                        renderer.finish();
                        return Ok(());
                    }
                }
            }
        }
    }
}

struct TailRenderer {
    reducer: TranscriptReducer,
    subagents: bool,
    out: OutputConfig,
    status_active: bool,
}

impl TailRenderer {
    const fn new(reducer: TranscriptReducer, subagents: bool, out: OutputConfig) -> Self {
        Self {
            reducer,
            subagents,
            out,
            status_active: false,
        }
    }

    fn on_frame(&mut self, frame: &StreamFrame) -> Result<(), CliError> {
        let prev_len = self.reducer.messages().len();
        self.reducer.apply_frame(frame);

        if self.out.is_json() {
            return self.out.print_ndjson(&frame.raw);
        }

        if self.out.is_quiet() {
            if self.reducer.messages().len() > prev_len
                && let Some(last) = self.reducer.messages().last()
            {
                return self.out.print_ids([last.id.as_str()]);
            }
            return Ok(());
        }

        if !self.out.is_tty() {
            match &frame.event {
                StreamEvent::Transcript(_) if self.reducer.messages().len() > prev_len => {
                    if let Some(msg) = self.reducer.messages().last() {
                        self.out.print_table(
                            &[],
                            &[vec![
                                msg.id.clone(),
                                enum_label(&msg.source),
                                msg.created_at.clone(),
                                msg.text.clone(),
                            ]],
                        )?;
                    }
                }
                StreamEvent::SubagentStatus(sa) if self.subagents => {
                    self.out.print_table(
                        &[],
                        &[vec![
                            "subagent".to_owned(),
                            sa.subagent_id.clone(),
                            sa.subagent_path.clone(),
                            enum_label(&sa.status),
                        ]],
                    )?;
                }
                _ => {}
            }
            return Ok(());
        }

        // TTY rendering: committed lines + clean \r status line.
        match &frame.event {
            StreamEvent::Transcript(_) if self.reducer.messages().len() > prev_len => {
                let line = self
                    .reducer
                    .messages()
                    .last()
                    .map(|msg| format_tty_message(msg, self.out));
                if let Some(line) = line {
                    self.clear_status();
                    println!("{line}");
                }
            }
            StreamEvent::SubagentStatus(sa) if self.subagents => {
                self.clear_status();
                println!(
                    "{}",
                    self.out.dim(&format!(
                        "[subagent {} ({})] {}",
                        sanitize_single_line(&sa.subagent_path),
                        sanitize_single_line(&sa.subagent_id),
                        enum_label(&sa.status)
                    ))
                );
            }
            StreamEvent::Assistant(a) => {
                let preview = self
                    .reducer
                    .assistant_preview(&a.call_id)
                    .map_or(a.text.as_str(), |p| p.text.as_str());
                self.draw_status(&format!("[assistant] {preview}"));
            }
            StreamEvent::ToolCall(tc) => {
                self.draw_status(&format!(
                    "[tool: {}] {}",
                    sanitize_single_line(&tc.name),
                    tc.text
                ));
            }
            StreamEvent::Status(st) => {
                self.draw_status(&format!("[status] {}", enum_label(&st.status)));
            }
            StreamEvent::Run(run) if run.phase == RunPhase::End => {
                self.clear_status();
            }
            StreamEvent::Done | StreamEvent::Error(_) => {
                self.clear_status();
            }
            _ => {}
        }

        Ok(())
    }

    fn draw_status(&mut self, raw: &str) {
        let cols = crossterm::terminal::size()
            .map_or(80_usize, |(w, _)| usize::from(w))
            .max(20);
        let clean = sanitize_single_line(raw);
        let clipped = tail_chars(&clean, cols.saturating_sub(1));
        let styled = self.out.dim(&clipped);
        let stdout = io::stdout();
        let mut handle = stdout.lock();
        let _ = write!(handle, "\r\x1b[2K{styled}");
        let _ = handle.flush();
        self.status_active = true;
    }

    fn clear_status(&mut self) {
        if self.status_active {
            clear_tty_status_line(self.out);
            self.status_active = false;
        }
    }

    fn finish(&mut self) {
        self.clear_status();
    }
}

fn clear_tty_status_line(out: OutputConfig) {
    if out.is_tty() {
        let stdout = io::stdout();
        let mut handle = stdout.lock();
        let _ = write!(handle, "\r\x1b[2K");
        let _ = handle.flush();
    }
}

fn tail_chars(input: &str, max_chars: usize) -> String {
    let count = input.chars().count();
    if count <= max_chars {
        return input.to_owned();
    }
    let skip = count.saturating_sub(max_chars.saturating_sub(3));
    let mut out = String::from("...");
    out.extend(input.chars().skip(skip));
    out
}

fn format_tty_message(msg: &Message, out: OutputConfig) -> String {
    let role = match msg.source {
        MessageSource::User => out.bold("[user]"),
        MessageSource::Assistant => out.green("[assistant]"),
        MessageSource::Tool => {
            let tool = msg.tool.as_deref().unwrap_or("tool");
            out.yellow(&format!("[tool: {}]", sanitize_single_line(tool)))
        }
        MessageSource::Unknown(ref s) => out.dim(&format!("[{}]", sanitize_single_line(s))),
    };

    let body = sanitize_multiline_message(&msg.text);
    if body.is_empty() && !msg.attachments.is_empty() {
        format!("{role} ({} attachment(s))", msg.attachments.len())
    } else if body.contains('\n') {
        format!("{role}\n{body}")
    } else {
        format!("{role} {body}")
    }
}

fn sanitize_multiline_message(input: &str) -> String {
    input
        .chars()
        .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
        .collect()
}

pub(crate) async fn upload_attachments(
    client: &CapyClient,
    paths: &[PathBuf],
) -> Result<Vec<MessageFile>, CliError> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }

    let mut specs = Vec::with_capacity(paths.len());
    let mut payloads = Vec::with_capacity(paths.len());

    for path in paths {
        let meta = tokio::fs::metadata(path).await?;
        if !meta.is_file() {
            return Err(CliError::Usage(format!(
                "attachment '{}' is not a regular file",
                path.display()
            )));
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| {
                CliError::Usage(format!(
                    "attachment '{}' has an invalid filename",
                    path.display()
                ))
            })?
            .to_owned();
        let bytes = tokio::fs::read(path).await?;
        let media_type = guess_media_type(path).to_owned();
        specs.push(UploadFileSpec {
            name,
            media_type: media_type.clone(),
            size_bytes: bytes.len() as u64,
        });
        payloads.push((media_type, bytes));
    }

    validate_upload_specs(&specs)?;

    let targets = client.request_file_uploads(&specs).await?;
    if targets.len() != specs.len() {
        return Err(CliError::Runtime(format!(
            "upload target count mismatch: expected {}, got {}",
            specs.len(),
            targets.len()
        )));
    }

    let mut message_files = Vec::with_capacity(targets.len());
    for ((spec, (media_type, bytes)), target) in specs.into_iter().zip(payloads).zip(targets) {
        client
            .upload_bytes_to_presigned_url(&target.url, &media_type, &bytes)
            .await?;
        message_files.push(MessageFile {
            file_id: target.file_id,
            name: spec.name,
        });
    }

    Ok(message_files)
}

fn guess_media_type(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("pdf") => "application/pdf",
        Some("json") => "application/json",
        Some("txt" | "log" | "rs" | "ts" | "js" | "py" | "sh" | "toml" | "yaml" | "yml") => {
            "text/plain; charset=utf-8"
        }
        Some("md" | "markdown") => "text/markdown; charset=utf-8",
        Some("csv") => "text/csv; charset=utf-8",
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("mp4") => "video/mp4",
        Some("mov") => "video/quicktime",
        Some("webm") => "video/webm",
        Some("zip") => "application/zip",
        _ => "application/octet-stream",
    }
}

async fn fetch_tail_cursor(
    client: &CapyClient,
    thread_id: &str,
) -> Result<(Option<String>, TranscriptReducer), CliError> {
    let page = client
        .list_messages(
            thread_id,
            &TranscriptPageParams {
                after: None,
                before: Some(MAX_ULID_CURSOR.to_owned()),
                limit: Some(20),
            },
        )
        .await?;
    let cursor = select_tail_cursor(&page);
    Ok((cursor, TranscriptReducer::with_messages(page.items)))
}

pub(crate) fn select_tail_cursor(page: &MessagePage) -> Option<String> {
    page.cursor
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| {
            page.items
                .iter()
                .rev()
                .find(|m| is_ulid_cursor(&m.id))
                .map(|m| m.id.clone())
        })
        .or_else(|| {
            page.before_cursor
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
        })
}

pub(crate) fn is_ulid_cursor(id: &str) -> bool {
    let bytes = id.as_bytes();
    bytes.len() == 26
        && matches!(bytes[0], b'0'..=b'7')
        && bytes.iter().all(|b| {
            matches!(
                b.to_ascii_uppercase(),
                b'0'..=b'9' | b'A'..=b'H' | b'J'..=b'K' | b'M'..=b'N' | b'P'..=b'T' | b'V'..=b'Z'
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: &str, source: MessageSource) -> Message {
        Message {
            id: id.to_owned(),
            source,
            tool: None,
            feedback_request: None,
            calls: Vec::new(),
            text: String::new(),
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

    #[test]
    fn recognizes_valid_crockford_ulid_cursors() {
        assert!(is_ulid_cursor(MAX_ULID_CURSOR));
        assert!(is_ulid_cursor("01M9F9H78TQES2FJA1GANWMGY8"));
        assert!(!is_ulid_cursor("call_abc123"));
        assert!(!is_ulid_cursor("toolu_01M9F9H78TQES2FJA1GANW"));
        assert!(!is_ulid_cursor("8ZZZZZZZZZZZZZZZZZZZZZZZZZ"));
        assert!(!is_ulid_cursor("01M9F9H78TQES2FJA1GANWMGYI"));
        assert!(!is_ulid_cursor("short"));
    }

    #[test]
    fn select_tail_cursor_prefers_page_cursor_then_last_ulid_then_before_cursor() {
        let with_tool_tail = MessagePage {
            items: vec![
                msg("01M9F900000000000000000001", MessageSource::User),
                msg("call_999", MessageSource::Tool),
                msg("toolu_888", MessageSource::Tool),
            ],
            cursor: None,
            before_cursor: Some("01M9F800000000000000000000".to_owned()),
        };
        assert_eq!(
            select_tail_cursor(&with_tool_tail).as_deref(),
            Some("01M9F900000000000000000001")
        );

        let with_explicit_cursor = MessagePage {
            cursor: Some("01M9FA00000000000000000002".to_owned()),
            ..with_tool_tail
        };
        assert_eq!(
            select_tail_cursor(&with_explicit_cursor).as_deref(),
            Some("01M9FA00000000000000000002")
        );

        let only_tool_rows = MessagePage {
            items: vec![msg("call_1", MessageSource::Tool)],
            cursor: None,
            before_cursor: Some("01M9F800000000000000000000".to_owned()),
        };
        assert_eq!(
            select_tail_cursor(&only_tool_rows).as_deref(),
            Some("01M9F800000000000000000000")
        );
    }
}
