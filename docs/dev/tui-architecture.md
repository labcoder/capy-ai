# TUI Architecture (`capy attach` & `capy tui`)

Both `capy attach` and `capy tui` (Mission Control) are built directly on
`ratatui 0.30.2`, `crossterm 0.29`, `ratatui-textarea 0.9.5`,
`tui-markdown 0.3.13` (`default-features = false`, avoiding
`syntect`/`onig`/`two-face`), `ratatui-image 12.0.0`
(`default-features = false, features = ["crossterm"]`, avoiding `chafa-dyn`
and C/cmake dependencies), and `tachyonfx 0.25.3`
(`default-features = false, features = ["std-duration"]`).

The entire TUI layer compiles with `#![forbid(unsafe_code)]`, maintains a single
`ratatui-core` version across the dependency tree, and keeps every state
transition pure and synchronous so all contracts are tested offline against
Ratatui's `TestBackend`.

## Module map

```
crates/capy-cli/src/tui/
  mod.rs             AttachParams, MissionParams, MissionView + public exports
  theme.rs           monochrome chrome, one semantic accent, transparent StyleSheet
  images.rs          ImageMode, non-mutating protocol picker, 16-entry LRU ImageCache
  keymap.rs          capy attach Focus × KeyEvent -> KeyAction router
  motion.rs          tachyonfx calm motion controller, <= 8 fps rail, FocusLost pause
  osc_backend.rs     Osc8Backend<B> post-render hyperlink stamper + DEC 2026 markers
  paste.rs           local file paste detection & explicit attach-chip confirmation
  modal.rs           capy attach Command Palette, Model Picker, and Help state
  state.rs           pure TEA AttachState / AttachAction / AttachEffect / reduce
  stream_worker.rs   shared 1+1 SSE loop with burst coalescing & 429 polling fallback
  osc_sync.rs        OSC 7501 (Attach & Dashboard root-only), OSC 7577 resume/clear, URL open
  runner.rs          capy attach TEA event loop + shared input reader & sleep helpers
  widgets/
    mod.rs           shared responsive chat layout helpers
    header.rs        1-line thread status header (credits labeled as credits)
    transcript.rs    Markdown + streaming rail (▍) + tool pills + honest ask banner + link extraction
    subagents.rs     collapsible drawer for root thread + child subagents
    composer.rs      ratatui-textarea + delivery pill + explicit paste attach chips
    modal.rs         Command Palette, Model Picker, and Help overlay
  mission/           capy tui Mission Control (reuses AttachState & tui/widgets/*)
    mod.rs           MissionParams, MissionView + exports
    keymap.rs        strict MissionFocus × MissionView × KeyEvent router
    tree.rs          Captains + expandable indented Crew Tree + non-double-counted badge math
    digest.rs        Captain NOTES.md / DIGEST.md inspector (tui-markdown + scroll + OSC 8)
    inbox.rs         Needs-You Inbox queue, all ThreadAskKind gates, inline reply composer
    overview.rs      View 3 Snapshot Project Overview (projects, open issues, usage balance)
    map.rs           View 4 interactive Project -> Captain -> Crew topology flowchart & <80 col tree
    modal.rs         Mission Command Palette, Model Picker, and Help state machine
    actions.rs       synchronous key, paste, mouse, and view/pane navigation handlers
    state.rs         pure TEA MissionState (embeds Option<AttachState>) + reduce()
    loader.rs        bounded 2-call snapshot refresh, lazy crew/digest, 1+1 SSE coordination
    view.rs          responsive >=80 col split / <80 col single-column layout + modals
    runner.rs        Mission Control TEA event loop, FocusLost timer pause, root-only OSC 7501
```

## `capy tui` Mission Control architecture

```mermaid
flowchart LR
    input[Input Thread<br/>crossterm poll] -->|Event| loop[Mission Event Loop<br/>mission/runner.rs]
    snap[Bounded Snapshot Timer<br/>30s focused / paused on FocusLost] -->|2 GETs: captains + threads| loop
    sse[Single Focused Thread SSE<br/>+ <=1 Expanded Subagent SSE] -->|Coalesced Batch<br/>tagged with thread_id| loop
    motion_t[Motion Timer<br/>0 FPS idle / unfocused] -->|Tick| loop
    loop -->|MissionAction| reduce[Pure reduce<br/>mission/state.rs]
    reduce -->|embeds| attach[AttachState<br/>tui/state.rs]
    reduce -->|MissionEffect| fx[loader.rs Workers<br/>abort prev SSE on switch]
    reduce -->|MissionSummary| osc[Root-Only OSC 7501<br/>OwnershipMode::Dashboard]
    reduce -->|dirty| render[mission/view.rs +<br/>reused tui/widgets/* +<br/>MotionController::apply]
    render -->|pure-text Buffer| term[Osc8Backend +<br/>DEC 2026 Sync Output]
```

## Focus-modal & narrow-viewport state machine (`capy tui`)

```mermaid
stateDiagram-v2
    [*] --> Sidebar: View 1 Tree or View 2 Inbox
    Sidebar --> Transcript: Enter / l (on <80 col: List -> Chat)
    Transcript --> Sidebar: b / h / Esc (on <80 col: Chat -> List)
    Transcript --> Composer: i / Tab / Paste
    Sidebar --> Composer: i / Tab (Inbox conversation ask)
    Composer --> Transcript: Esc (View 1, no unconfirmed chip)
    Composer --> Sidebar: Esc (View 2 Inbox)
    Sidebar --> Digest: d (Captain / crew row)
    Transcript --> Digest: d (active Captain / crew)
    Digest --> Sidebar: d / Esc (when returning to List)
    Digest --> Transcript: d / Esc (when Chat active)
    Transcript --> Subagents: s
    Subagents --> Transcript: s / Esc / Enter
    Sidebar --> Modal: Ctrl+P / : / ?
    Transcript --> Modal: Ctrl+P / : / ? / Alt+M
    Composer --> Modal: Alt+M / F3
    Modal --> Sidebar: Esc / Enter (restores prev_focus)
    Modal --> Transcript: Esc / Enter (restores prev_focus)
    Modal --> Composer: Esc / Enter (restores prev_focus)
```

Key routing avoids every legacy terminal and Emacs editor collision:

- Never binds `Ctrl+M` (indistinguishable from Enter `0x0D` on legacy terminals).
- Never hijacks `Ctrl+D` or `Ctrl+K` in `Composer` focus (preserved for
  `ratatui-textarea` Emacs bindings).
- Printable keys (`1`, `2`, `d`, `s`, `r`, `j`, `k`, `q`, `b`, `o`, `Tab`) are
  strictly literal inside `Composer` focus.
- Ignores `KeyEventKind::Release` emitted under Kitty keyboard
  `REPORT_EVENT_TYPES`.

## 1+1 SSE budget, snapshot discipline & badge math

- **Zero N+1 snapshot refresh:** `loader::fetch_snapshot` executes exactly 2
  HTTP calls (`GET /captains` + `GET /threads`), client-filtering captains by
  `--project` when set and grouping threads via `Thread.captain.jam_id`.
  `GET /captains/{id}/crew` and `GET /captains/{id}/digest` load lazily on
  expand (`Space`/`→`) or digest inspect (`d`).
- **Instant 0ms thread switch & strict 1+1 SSE budget:** Switching threads
  immediately replaces `MissionState.chat` with a cached preview (`AttachState::from_thread_preview`),
  aborts the prior `focused_thread_task` and `subagent_stream_task` handles, and
  spawns at most 1 new thread SSE worker. Every SSE action carries `thread_id`
  so stale frames from an aborted stream are dropped deterministically.
- **429 polling fallback:** Shared `stream_worker::run_thread_stream_loop`
  switches to `StreamHealth::PollingFallback`, honors `Retry-After`, polls
  `get_thread` + incremental `list_messages(after)`, and resumes SSE after
  backoff.
- **No `crewNeedsYou` double-counting:** `tree::captain_badges` computes
  authoritative crew attention directly from loaded crew once `crew_loaded` is
  true, and otherwise combines `captain.crew_needs_you` with discovered crew via
  `max` (never `+`). `CrewTree::all_visible_threads` deduplicates by `thread.id`
  so Captain threads present in `GET /threads` are counted once across the Inbox
  and root-only OSC 7501 summary.

## Calm motion (`tachyonfx`), OSC 7501/7577 & Kitty Graphics U=1 safety

- **0ms instant** for tree/inbox navigation, view switching, scrolling, and
  thread switches.
- **`<= 8 fps` (`125ms` minimum tick)** breathing luminance sweep on the active
  streaming rail (`▍`), settling to static `│` when the turn finishes.
- **150ms ease-out** (`QuadOut` / `CubicOut`) dim-behind and entrance fade on
  modals, the subagents drawer, and the Captain digest inspector.
- **0 FPS at rest and on focus-out:** `Event::FocusLost` (`CSI ?1004`) pauses
  both `MotionController` (`next_tick() == None`) and the 30s snapshot refresh
  timer. `--reduced-motion` / `CAPY_REDUCED_MOTION=1` disables all motion.
- **Kitty Graphics `U=1` + `tachyonfx` `excluded_rects` boundary:**
  - `images::select_image_protocol` derives the active protocol (`Kitty`,
    `Halfblocks`, or `Off`) from `TerminalCaps`, `OscPolicy`, and
    viewport width (`>= 60` cols for Kitty; `--no-osc` always suppresses
    Kitty escapes), reading cell dimensions via `TIOCGWINSZ` without querying
    stdio or calling `ratatui_image::picker::Picker` constructors that shell
    out to `tmux set -p allow-passthrough on`.
  - `widgets::transcript` renders images via `SlicedProtocol` /
    `SlicedImage` so partial vertical scrolling works cleanly, collects
    every visible image `Rect` into `excluded_rects`, and passes
    `&excluded_rects` into `MotionController::apply`, which builds a
    `CellFilter::NoneOf` mask so `tachyonfx` effects (backdrop dim,
    drawers, streaming rail) never overwrite Kitty `U=1` foreground/diacritic
    cells.
  - When an active modal (`CommandPalette`, `ModelPicker`, `Help`)
    intersects an image `Rect`, the occluded image is hidden cleanly so
    `Clear`/overlay rendering never corrupts Kitty placeholders or consumes a
    first-frame `a=T,U=1` transmit sequence.
- **OSC 7501 ownership:** `capy attach` uses `OwnershipMode::Attach` (root +
  bounded child subagents capped at 32); `capy tui` uses
  `OwnershipMode::Dashboard` (root-only aggregate summary, never publishing
  child thread IDs). Both clear OSC 7501 and OSC 7577 on intentional exit.
- **Post-render `Osc8Backend<B>`:** Ratatui `Buffer` cells hold only pure
  printable text; validated `LinkSpan`s are stamped after `terminal.draw` inside
  DEC Mode 2026 synchronized output (`\x1b[?2026h` / `\x1b[?2026l`).
