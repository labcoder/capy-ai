# TUI Architecture (`capy attach`)

`capy attach` is built directly on `ratatui 0.30.2`, `crossterm 0.29`,
`ratatui-textarea 0.9.5`, `tui-markdown 0.3.13` (`default-features = false`,
avoiding `syntect`/`onig`/`two-face`), and `tachyonfx 0.25.3`
(`default-features = false, features = ["std-duration"]`).

The TUI uses `#![forbid(unsafe_code)]` and keeps all state transitions pure and
synchronous so every contract can be tested offline against Ratatui's
`TestBackend`.

## Module map

```
crates/capy-cli/src/tui/
  mod.rs          AttachParams + public module exports
  theme.rs        monochrome chrome, one semantic accent, transparent StyleSheet
  keymap.rs       pure Focus × KeyEvent -> KeyAction router (zero collisions)
  motion.rs       tachyonfx calm motion controller, <= 8 fps rail, FocusLost pause
  osc_backend.rs  Osc8Backend<B> post-render hyperlink stamper + DEC 2026 markers
  paste.rs        local file paste detection & explicit attach-chip confirmation
  modal.rs        Command Palette, Model Picker, and Help modal state machine
  state.rs        pure TEA AttachState / AttachAction / AttachEffect / reduce
  stream_worker.rs 1+1 SSE background workers with burst coalescing & 429 polling fallback
  osc_sync.rs     OSC 7501 status syncing, OSC 7577 resume/clear, external URL opener
  runner.rs       lean TEA event loop, frame rendering, and side-effect dispatch
  widgets/
    mod.rs        responsive layout (>= 80 cols split vs < 80 cols stacked)
    header.rs     1-line status bar (credits labeled as credits, badges)
    transcript.rs Markdown + streaming rail (▍) + tool pills + honest ask banner
    subagents.rs  collapsible drawer for root thread + child subagents
    composer.rs   ratatui-textarea + delivery pill + explicit paste attach chips
    modal.rs      Command Palette, Model Picker, and Help overlay
```

## TEA event loop

```mermaid
flowchart LR
    input[Input Thread<br/>crossterm poll] -->|Event| loop[Async Event Loop<br/>runner.rs]
    sse[Root SSE Worker<br/>+ <=1 Subagent SSE] -->|Coalesced Batch| loop
    timer[Motion Timer<br/>0 FPS when idle/unfocused] -->|Tick| loop
    loop -->|AttachAction| reduce[Pure reduce<br/>state.rs]
    reduce -->|AttachEffect| fx[Async Tasks &<br/>OSC 7501 / Guard]
    reduce -->|dirty| render[widgets::render +<br/>MotionController::apply]
    render -->|pure-text Buffer| term[Osc8Backend +<br/>DEC 2026 Sync Output]
```

- **Pure reducer:** `state::reduce` performs zero I/O and returns typed
  `AttachEffect` values (`SendMessage`, `UploadFile`, `FocusSubagentStream`,
  `RefreshThread`, `SetMouseCapture`, `OpenUrl`, `SyncOsc7501`).
- **Coalesced redraws:** SSE frames arriving within a 12ms burst window are
  batched into one `AttachAction::StreamFrames`. Pure `Heartbeat` frames never
  mark `state.dirty = true`.
- **Bounded scrollback:** Committed messages are capped at 2,000 per view and
  compacted safely once streaming previews settle.

## Focus-modal state machine

```mermaid
stateDiagram-v2
    [*] --> Transcript
    [*] --> Subagents: --subagents
    Transcript --> Composer: i / Tab / Paste
    Composer --> Transcript: Esc (no unconfirmed chip)
    Transcript --> Subagents: s
    Subagents --> Transcript: s / Esc / Enter
    Transcript --> Modal: Ctrl+P / : / ? / Alt+M
    Composer --> Modal: Alt+M / F3
    Subagents --> Modal: Ctrl+P / : / ? / Alt+M
    Modal --> Transcript: Esc / Enter (restores prev_focus)
    Modal --> Composer: Esc / Enter (restores prev_focus)
```

Key routing avoids every legacy terminal and Emacs editor collision:

- Never binds `Ctrl+M` (indistinguishable from Enter `0x0D` on legacy terminals).
- Never hijacks `Ctrl+D` or `Ctrl+K` in `Focus::Composer` (preserved for
  `ratatui-textarea` Emacs bindings).
- Ignores `KeyEventKind::Release` emitted under Kitty keyboard
  `REPORT_EVENT_TYPES`.

## 1+1 SSE stream budget and 429 fallback

- **Initial seed:** Fetches `GET /threads/{id}`, tail messages via
  `before = MAX_ULID_CURSOR` (never empty `before=`), and `GET /subagents`
  before entering raw mode so 401/404 failures exit cleanly without flashing the
  alternate screen. The SSE resume cursor skips non-ULID tool row IDs via
  `select_tail_cursor`.
- **Stream budget:** Holds **1 root thread SSE stream** plus **at most 1 focused
  subagent SSE stream** (`Option<JoinHandle<()>>`). Switching subagents or
  returning to root aborts the previous subagent task immediately.
- **Rate-limit fallback:** On `ApiError::RateLimited`, the worker switches to
  `StreamHealth::PollingFallback`, honors `Retry-After`, polls `get_thread` +
  incremental `list_messages(after)`, and resumes SSE once backoff elapses.

## Calm motion (`tachyonfx`) and Kitty Graphics U=1 safety

`MotionController` enforces Emil Kowalski's frequency discipline:

- **0ms instant** for navigation, scrolling, and focus changes.
- **`<= 8 fps` (`125ms` minimum tick)** breathing luminance sweep on the active
  streaming rail (`▍`), settling to static `│` when the turn finishes.
- **150ms ease-out** (`QuadOut` / `CubicOut`) dim-behind and entrance fade on
  modals and the subagents drawer, using foreground-only transforms so
  transparent terminal backgrounds stay intact.
- **0 FPS at rest:** `next_tick()` returns `None` whenever idle, unfocused
  (`Event::FocusLost` via `CSI ?1004`), or under `--reduced-motion` /
  `CAPY_REDUCED_MOTION=1`.
- **`excluded_rects` protection:** Every effect applies a `CellFilter::NoneOf`
  exclusion mask so future v2 Kitty Graphics `U=1` placeholder cells (which
  encode image IDs in foreground/underline color) are never modified. The
  breathing rail uses a leaf `fx::hsl_shift_fg` reversed directly on completion
  rather than `fx::ping_pong`, whose `filter()` in `tachyonfx 0.25.3` does not
  forward to its inner shader.

## Post-render `Osc8Backend<B>`

Ratatui `Buffer` cells hold only printable text so Unicode widths, wrapping, and
buffer diffing remain exact. Widgets register validated `LinkSpan`s during
render; after `terminal.draw`, `Osc8Backend` re-prints only those link cell
ranges wrapped in validated `ESC ] 8 ; ... ; <url> ST ... ESC ] 8 ; ; ST`
sequences inside DEC Mode 2026 synchronized output (`\x1b[?2026h` /
`\x1b[?2026l`). Disabled cleanly under `--no-osc`.
