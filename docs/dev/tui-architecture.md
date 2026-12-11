# TUI architecture (`capy attach` and `capy tui`)

Both UIs are built directly on `ratatui 0.30`, `crossterm 0.29`,
`ratatui-textarea 0.9`, `tui-markdown 0.3` (`default-features = false`,
avoiding `syntect`/`onig`/`two-face`), `ratatui-image 12`
(`default-features = false`, avoiding `chafa-dyn` and C/cmake dependencies), and
`tachyonfx 0.25` (`default-features = false`, `std-duration`).

The whole TUI layer compiles with `#![forbid(unsafe_code)]`, keeps a single
`ratatui-core` version in the dependency tree, and keeps every state transition
pure and synchronous so contracts are tested offline against Ratatui's
`TestBackend`.

## Module map

```
crates/capy-cli/src/tui/
  mod.rs             AttachParams, MissionParams, MissionView, public exports
  theme.rs           monochrome chrome, one semantic accent, transparent StyleSheet
  images.rs          ImageMode, non-mutating protocol picker, LRU ImageCache
  dither.rs          8x8 Bayer matrix, Braille rendering for the splash and avatars
  keymap.rs          capy attach: Focus x KeyEvent -> KeyAction
  motion.rs          tachyonfx controller, <= 8 fps rail, FocusLost pause
  osc_backend.rs     Osc8Backend<B> post-render hyperlink stamper + DEC 2026 markers
  osc_sync.rs        OSC 7501 / OSC 7577 emission, URL open
  paste.rs           local file paste detection and attach-chip confirmation
  selection.rs       rendered-viewport capture, text selection, OSC 52 copy
  slash.rs           slash-command parsing and completion metadata
  modal.rs           capy attach palette, model picker, and help state
  state.rs           pure TEA AttachState / AttachAction / AttachEffect / reduce
  stream_worker.rs   shared 1+1 SSE loop, burst coalescing, 429 polling fallback
  runner.rs          capy attach event loop, input reader, draw_frame
  widgets/
    mod.rs           shared responsive layout helpers (NARROW_BREAKPOINT = 80)
    header.rs        1-line thread status header (credits labeled as credits)
    transcript.rs    Markdown, streaming rail, tool pills, ask banner, link extraction
    subagents.rs     collapsible root + child subagent drawer
    composer.rs      ratatui-textarea, delivery pill, paste attach chips
    modal.rs         palette, model picker, help overlay
    code_block.rs    fenced code cards with copy affordance
    links.rs         link span extraction
  mission/           capy tui Mission Control (reuses AttachState and tui/widgets/*)
    mod.rs           MissionParams, MissionView, exports
    keymap.rs        MissionFocus x MissionView x KeyEvent router
    tree.rs          Captains, indented crew tree, non-double-counted badge math
    digest.rs        Captain NOTES.md / DIGEST.md inspector
    inbox.rs         Needs-You queue, every ThreadAskKind, inline reply
    overview.rs      View 3 snapshot (projects, open issues, usage balance)
    map.rs           View 4 Project -> Captain -> Crew flowchart and < 80 col tree
    modal.rs         palette, model picker, help state machine
    actions.rs       key, paste, mouse, and view/pane navigation handlers
    state.rs        pure TEA MissionState (embeds Option<AttachState>) + reduce
    loader.rs        bounded snapshot refresh, lazy crew/digest, 1+1 SSE coordination
    view.rs          >= 80 col split / < 80 col single-column layout + modals
    runner.rs        Mission Control event loop, FocusLost pause, root-only OSC 7501
```

## Render loop

`capy attach` and `capy tui` share the same shape:

1. Poll crossterm for input every **25 ms** (`INPUT_POLL_INTERVAL`), or park
   until a stream frame or timer arrives.
2. Translate input, stream frames, and ticks into `AttachAction` /
   `MissionAction` values.
3. Run the pure `reduce` function, which returns effects (`AttachEffect` /
   `MissionEffect`) instead of performing I/O.
4. Execute effects in the runner (spawn or abort a stream, send a message,
   open a URL, write OSC).
5. Draw **only when the state is dirty or a motion tick fired**, then stamp
   hyperlinks and flush inside DEC Mode 2026 synchronized output.

```mermaid
sequenceDiagram
    participant Term as Terminal (crossterm)
    participant Loop as Event loop (runner.rs)
    participant Reduce as reduce (state.rs)
    participant Fx as Effects (stream, OSC, clipboard)
    participant View as View (ratatui widgets)
    participant Back as Osc8Backend

    Term->>Loop: key / mouse / paste / resize / focus
    Loop->>Reduce: Action
    Reduce-->>Loop: new state + Vec<Effect>
    Loop->>Fx: execute effects
    Loop->>View: draw when state.dirty
    View-->>Back: Buffer with pure-text cells
    Back-->>Term: DEC 2026 sync + stamped OSC 8 links
```

One frame is a pure function of state plus a `RenderedViewport` snapshot.
Nothing in a widget performs network or filesystem I/O.

## State ownership

- `AttachState` owns everything for one thread: transcript and reducer, composer
  textarea, stream health, subagents, modal and slash state, image cache keys,
  selection, theme, density, and the dirty flag.
- `MissionState` owns the snapshot (Captains, grouped threads, loaded crew),
  the active view and focus, and `Option<AttachState>` for the focused chat. The
  embedded attach state is replaced on thread switch, which is why switching is
  instant and why stale SSE frames can be dropped by `thread_id`.
- `reduce` never calls the network, the clock, or the terminal. Effects are
  values: `SpawnStream`, `AbortStream`, `SendMessage`, `OpenUrl`,
  `CopyToClipboard`, `EmitOsc`, and friends. The runner is the only place that
  performs them, which is what makes the reducer testable without a terminal.
- The 30-second snapshot timer and the motion controller live in the runner, not
  in state; `FocusLost` (`CSI ?1004`) pauses both.

## Focus routing

Focus is an explicit enum, never inferred from the last key:

- `capy attach`: `Focus::{Sidebar, Transcript, Composer, Subagents, Digest, Modal}`.
- `capy tui`: the same set via `MissionFocus`, combined with the active
  `MissionView`, so a key can mean different things in View 1 and View 4.

`keymap.rs` is a pure `match` over `(focus, view, key)`. Rules that keep it
collision-free:

- `Ctrl+M` is never bound: legacy terminals send it as Enter (`0x0D`).
- `Ctrl+D` and `Ctrl+K` stay literal in the composer for Emacs editing.
- Printable keys are literal while the composer is focused.
- `KeyEventKind::Release` is ignored (Kitty `REPORT_EVENT_TYPES` sends releases).
- Modified keys fall back to unmodified bindings only where documented
  (`F2`/`F3` for `Alt+D`/`Alt+M`).

```mermaid
stateDiagram-v2
    [*] --> Sidebar: View 1 tree or View 2 inbox
    Sidebar --> Transcript: Enter / l
    Transcript --> Sidebar: b / h / Esc
    Transcript --> Composer: i / Tab / paste
    Sidebar --> Composer: i / Tab (inbox conversation ask)
    Composer --> Transcript: Esc (View 1, no pending chip)
    Composer --> Sidebar: Esc (View 2 inbox)
    Sidebar --> Digest: d
    Transcript --> Digest: d
    Digest --> Sidebar: d / Esc (list was active)
    Digest --> Transcript: d / Esc (chat was active)
    Transcript --> Subagents: s
    Subagents --> Transcript: s / Esc / Enter
    Sidebar --> Modal: Ctrl+P / : / ?
    Transcript --> Modal: Ctrl+P / : / ? / Alt+M
    Composer --> Modal: Alt+M / F3
    Modal --> Sidebar: Esc / Enter (restores previous focus)
    Modal --> Transcript: Esc / Enter (restores previous focus)
    Modal --> Composer: Esc / Enter (restores previous focus)
```

## SSE stream worker

`stream_worker::run_thread_stream_loop` is shared by both UIs and enforces the
**1+1 budget**:

- At most one stream for the focused thread, plus at most one for the selected
  subagent while its drawer row is expanded. Everything else refreshes from
  bounded snapshots.
- Assistant bursts are coalesced into batches tagged with `thread_id`, so a
  token flood becomes one redraw, and frames from an aborted stream are
  discarded deterministically.
- On `429`, the worker switches to `StreamHealth::PollingFallback`, honors
  `Retry-After`, polls `get_thread` plus incremental `list_messages(after)`,
  and resumes SSE after the backoff.
- Switching threads aborts the previous thread and subagent tasks before
  spawning the next stream; there is never a third stream.

## Transcript reduction

`capy_api::stream::TranscriptReducer` is the single transcript authority, shared
by the CLI and both TUIs. It is pure and synchronous:

- `transcript` frames are deduplicated by message ID and replace partial
  assistant previews.
- `assistant` chunks append to a preview keyed by `callId`.
- `tool_call` previews settle by `callId` when the committed transcript arrives.
- The SSE `id:` line is recorded for resume; subagent status frames update the
  drawer without touching the root transcript.
- `AttachState::active_reducer()` exposes the focused thread's reducer; the
  subagent drawer keeps its own.

Because the reducer holds no I/O, its contract is tested with raw SSE frames in
`crates/capy-api/tests/sse_parser_and_reducer.rs`.

## Image pipeline

```mermaid
flowchart LR
    attach["ThreadAttachment<br/>media_type + size"] --> pick{"select_image_protocol<br/>caps + OscPolicy + width"}
    pick -->|Kitty and >= 60 cols| kitty["Kitty graphics<br/>U=1"]
    pick -->|else| half["Half-blocks"]
    pick -->|off / no-osc| off["Text placeholder"]
    kitty --> cache["ImageCache<br/>bounded LRU"]
    half --> cache
    cache --> sliced["SlicedProtocol / SlicedImage<br/>partial vertical scroll"]
    sliced --> rects["visible image Rects<br/>excluded_rects"]
    rects --> motion["MotionController::apply<br/>CellFilter::NoneOf"]
    rects --> modal{"modal intersects?"}
    modal -->|yes| hide["hide the image"]
    modal -->|no| draw["draw placeholder cells"]
```

- `select_image_protocol` is non-mutating and reads cell size via
  `TIOCGWINSZ`; it never shells out to `tmux set -p allow-passthrough on`.
- Image bytes are size-capped and cached in a bounded LRU, so scrolling does
  not refetch.
- `excluded_rects` keeps `tachyonfx` effects from overwriting Kitty `U=1`
  placeholder cells.
- An occluding modal hides the image instead of letting `Clear` corrupt it or
  consume a first-frame transmit sequence.

## Motion

- `0 ms` for navigation, view switches, scrolling, and thread switches.
- `<= 8 fps` (`STREAM_RAIL_INTERVAL = 125 ms`) breathing luminance on the
  streaming rail (`▍`), settling to `│` when the turn ends.
- `150 ms` ease-out dim/entrance for modals, drawers, and the digest inspector.
- `0 fps` at rest and on focus-out: `MotionController::next_tick()` returns
  `None`, and the runner sleeps until input or a stream frame arrives.
- `--reduced-motion` / `CAPY_REDUCED_MOTION=1` disables every effect and freezes
  the splash.

## Hit-testing

Widgets record what they drew into an `AttachHitMap` (and the Mission
equivalent): view tabs, sidebar rows and expand glyphs, digest links, inbox rows
and the reply box, transcript tool pills and code-block copy buttons, subagent
rows, modal rows, and image rectangles. Mouse events are resolved against the
hit map from the last frame, so a click always maps to what the user actually
saw, even after a resize or scroll. Wheel events route to the pane under the
cursor. Text selection is handled separately: `selection::RenderedViewport`
captures the drawn `Buffer`, `extract_text` reads the selected cells, and
`apply_selection_highlight` paints the selection without mutating state.

## OSC ownership and hyperlinks

- `capy attach` uses `OwnershipMode::Attach` (root plus bounded child subagent
  records, capped at 32); `capy tui` uses `OwnershipMode::Dashboard` (root-only
  aggregate, never publishing child thread IDs).
- Both clear OSC 7501 and OSC 7577 on intentional exit.
- `Osc8Backend<B>` stamps validated `LinkSpan`s after `terminal.draw`, inside
  DEC 2026 synchronized output, so Ratatui buffer diffing stays exact and
  escape sequences never live in `Cell::symbol`.
