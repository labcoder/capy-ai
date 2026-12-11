# Design principles

These are the rules behind the code, with the places that enforce them. When a
change fights one of them, the principle usually wins; when it should not, say
so in the pull request.

## Pure Rust, no C toolchains

Every dependency is chosen so `cargo install capy-ai` stays a plain `cc` build
on Linux, macOS, and Windows: no OpenSSL, no `pkg-config`, no cmake.

- `reqwest` uses `rustls-tls-native-roots` (rustls + ring), never `aws-lc-rs`.
- Crates with heavy defaults are pulled in with `default-features = false` and
  only the backends we support: `tui-markdown` avoids `syntect`/`onig`/
  `two-face`, and `ratatui-image` avoids `chafa-dyn`.
- The workspace keeps one `ratatui-core` version, so the TUI types never
  disagree across crates.

Why: a C toolchain in the graph breaks cross-compilation, inflates CI, and
turns a one-line install into a troubleshooting session. The cost is giving up
some optional features; the benefit is that the same source builds everywhere.

## Single-responsibility modules

One crate, module, or file owns one job, and the split happens before a file
gets bloated.

- `capy-api` owns the network, models, pagination, retries, and SSE. It never
  links a terminal crate, so it can be used from a script or a test without a
  TTY.
- `capy-cli` owns parsing, rendering, TUI, terminal protocols, and Rex file
  writes.
- `cmd/` has one module per command group; `tui/mission/` separates tree,
  digest, inbox, map, state, loader, view, and runner.
- The reducer is pure and synchronous; the runner performs effects. A widget
  never does I/O.

Why: the boundary is what makes the library reusable and the reducer testable.
The dependency arrow only ever points from the binary to the library.

## Critical tests only

Tests cover real contracts, not implementation details:

- parsers and framing: the SSE parser with split UTF-8, CRLF/LF, oversized
  buffers (`crates/capy-api/tests/sse_parser_and_reducer.rs`),
- reducers: tool-call settlement, dedup by message ID, subagent status,
- serialization: lenient models, `Unknown` enum fallbacks, `"Infinity"` usage
  floats (`models_and_auth.rs`),
- protocol encoding: OSC 7501/7577/8/52 bounds and sanitization
  (`term_protocols.rs`),
- TUI state machines: `TestBackend` renders and `reduce` transitions
  (`tui_attach.rs`, `tui_mission.rs`),
- the wire: a hand-rolled `TcpListener` stub server asserts method, path,
  headers, body, retry behavior, and presigned uploads (`http_client.rs`).

What we deliberately do not test: private helper functions in isolation,
pixel-exact rendering, or anything that would fail when a widget is reordered.
Such tests cost maintenance and catch nothing a user can feel.

Why: a test that mirrors the implementation has to change with it and proves
nothing. A test at a contract boundary catches the bugs users actually hit.

## Transparent backgrounds

Themes set the canvas to `Color::Reset` instead of painting a background, so
the terminal's own background, wallpaper, or glass shows through.

Why: a TUI that paints its own background looks wrong inside a terminal that
already has a designed background (Rex in particular). Transparent chrome
composes; opaque chrome fights.

## Calm, bounded motion

Motion is a signal, not decoration:

- `0 ms` for navigation, scrolling, view switches, and thread switches.
- `<= 8 fps` (`STREAM_RAIL_INTERVAL = 125 ms`) for the streaming rail.
- `150 ms` ease-out for drawers and modals.
- `0 fps` at rest and when the terminal reports focus-out; `--reduced-motion`
  turns everything off.

Why: a terminal redraw is expensive and motion that runs while nothing changes
is pure cost. The cap means a 60 Hz monitor and a 30 Hz one see the same calm
rhythm, and focus-out stops a background window from burning CPU.

## Graceful degradation

Capabilities are probed, never assumed, and every optional mode is a no-op when
the terminal says `Unsupported`:

- `TerminalCaps::detect` reads env vars and TTY state only; it never enters raw
  mode or writes a query.
- Kitty keyboard flags, focus reporting, bracketed paste, mouse capture, and
  graphics are pushed only when accepted, and restored in reverse order on
  exit or panic.
- `--no-osc`, `--no-color`, `NO_COLOR`, and piped output each disable exactly
  what they say.
- Non-Kitty terminals get half-block images or a text placeholder; tmux disables
  Kitty graphics rather than corrupting the pane.

Why: users run this in Ghostty, Terminal.app, Windows Terminal, conhost, tmux,
and over SSH. The app must look intentional in all of them, and must leave the
terminal exactly as it found it.

## Honest data

The UI shows what the API actually returned, and nothing else:

- No invented panels or placeholder numbers. Each Mission Control view is backed
  by a real endpoint (`GET /captains`, `GET /threads`, `GET /projects`,
  `GET /issues`, `GET /usage/balance`).
- A missing permission renders `unavailable (403)`, not a fake zero.
- Unknown server enum values are preserved as `Unknown(String)` and can be
  displayed raw; they are never silently mapped to a wrong known variant.
- Freshness is visible: `refreshed Xs ago`, and an ask's exact `kind` and
  sanitized text.
- Server-provided titles, ask text, and URLs are treated as untrusted and
  stripped of control characters before display.

Why: a terminal client is a window onto someone else's system. Showing a
plausible number that the API never sent is worse than showing nothing.

## Accessibility

- Color is never the only channel: labels, glyphs, and layout carry meaning.
- `--no-color`, `NO_COLOR`, and the `mono` theme are first-class.
- Every action is reachable from the keyboard; the mouse is optional
  (`--no-mouse`, `Alt+X`).
- Kitty flag 8 (`REPORT_ALL_KEYS_AS_ESCAPE_CODES`) is intentionally not pushed,
  so IME composition and dead keys keep working.
- Layouts reflow below 80 columns instead of clipping.
- OSC sequences are opt-out and never required to use the app.

Why: a terminal is the most heterogeneous UI target there is. If a feature only
works with a specific keyboard, color depth, or terminal, it is not finished.

## Performance budgets

- At most **two** SSE streams at once (focused thread + one expanded subagent).
- Snapshot refresh is exactly **two** HTTP calls, every **30 s**, paused on
  focus-out; crews and digests load lazily.
- Client-side filtering is bounded (up to 25 thread pages), not unbounded.
- Image bytes are cached in a bounded LRU; downloads are size-capped.
- The per-read timeout is 45 s with no total request timeout, so streams stay
  open but dead sockets fail.
- Release builds are size-optimized (`opt-level = "z"`, fat LTO, stripped,
  `panic = "abort"`).

Why: API rate limits and terminal throughput are the real constraints. A calm
app is one that opens the connections it needs and closes them when the user
looks away.
