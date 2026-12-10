# Terminal Protocols & Runtime Guards

`capy` isolates all escape-sequence encoding, sanitization, capability probing, and
raw-mode teardown inside `crates/capy-cli/src/term/` (`#![forbid(unsafe_code)]`).
Every OSC emitter honors `OscPolicy` (`--no-osc`) and returns `None` in piped /
non-TTY mode.

## Capability Probing (`caps.rs`)

`TerminalCaps::detect` inspects `std::io::stdout().is_terminal()` and environment
variables (`NO_COLOR`, `CLICOLOR`, `COLORTERM`, `TERM`, `WT_SESSION`, `ConEmuANSI`,
`TERM_PROGRAM`, `WEZTERM_EXECUTABLE`, `GHOSTTY_RESOURCES_DIR`, `KITTY_WINDOW_ID`,
`REX_SESSION`, `OSC7577_TOKEN`) without hardcoding `$TERM == "xterm-rex"`, entering
raw mode, or writing terminal queries. When stdout is not a TTY, every capability
resolves to disabled / `ColorSupport::None`.

## Untrusted Input Sanitization (`sanitize.rs`)

Server-provided thread titles, ask prompts, and URLs are treated as untrusted input:

- `strip_control_chars` removes all C0 (`0x00..=0x1F`), DEL (`0x7F`), and C1
  (`0x80..=0x9F`) control characters (`ESC`, `BEL`, C1 `ST`, newlines).
- `sanitize_single_line` collapses newlines/tabs into single spaces and strips
  remaining control characters before Base64 encoding.
- `validate_http_url` rejects control characters and whitespace *before* parsing, then
  allowlists `https://` and `http://` URLs with a non-empty host (rejecting
  `file://`, `javascript:`, and `data:`).

## OSC 7501 — Program Status Protocol (`osc7501.rs`)

Wire syntax:

```text
ESC ] 7501 ; pair(:pair)* ESC \
```

- **Hierarchical `id` bounds:** `1..=8` slash-separated segments of
  `[A-Za-z0-9_.+-]{1,32}`, max `128` bytes total.
- **Record cap:** `StatusTracker` enforces a hard cap of **32** active records per
  terminal (root + up to 31 child records).
- **Ownership modes:** `OwnershipMode::Attach` emits root + child subagent records;
  `OwnershipMode::Dashboard` emits the root summary only.
- **Change-only diffing & stale cleanup:** identical records emit nothing; dropped
  children emit `ESC ] 7501 ; state=clear:id=<child> ESC \` (skipping redundant
  descendant clears when an ancestor is cleared).
- **Privacy default:** `StatusState::Blocked` omits `msg=..` unless
  `with_include_ask_text(true)` is explicitly enabled.

## OSC 7577 — Program Resume Protocol (`osc7577.rs`)

Wire syntax:

```text
ESC ] 7577 ; pid=<pid>:time=<unix_secs>:argv=<b64>,<b64>,...[:cwd=<b64>]:mac=<hex> ESC \
```

- **Token gating:** emitted only when `OSC7577_TOKEN` is present and non-empty (silent
  no-op otherwise).
- **MAC calculation:** `mac` is the **last** pair and uses **plain SHA-256**
  lowercase hex of `body + ":" + token` (never HMAC).
- **Safe read-only commands:** `ResumeCommand` only constructs `capy attach <id>` or
  `capy tui`, encoding each `argv` element separately in Base64 and rejecting API
  keys (`capy_...`) or relative program paths.
- **Intentional exit:** `encode_clear` emits `pid=<pid>:time=<ts>:clear=1:mac=<hex>`.

## OSC 8 — Hyperlinks & Post-Render Spans (`osc8.rs`)

- Opening: `ESC ] 8 ; [id=<sanitized_id>] ; <url> ESC \` (enforcing
  `validate_http_url` even when `--no-osc` is active).
- Closing: `ESC ] 8 ; ; ESC \`.
- `LinkSpan { x, y, width, url, id }` keeps escape sequences out of Ratatui
  `Cell::symbol` so width calculation and buffer diffing stay exact; T2.2's
  `Backend` wrapper emits open/close sequences around cell spans during flush.

## OSC 52 — Write-Only Clipboard (`osc52.rs`)

Emits `ESC ] 52 ; c ; <base64> ESC \` with a default 64 KiB raw payload cap
(`DEFAULT_MAX_BYTES`). Clipboard read queries (`?`) are never emitted.

## Kitty Keyboard Flags, Focus-Out, and `TerminalGuard` (`guard.rs`)

- **Kitty keyboard flags:** pushes
  `DISAMBIGUATE_ESCAPE_CODES | REPORT_EVENT_TYPES | REPORT_ALTERNATE_KEYS`.
  **Flag 8 (`REPORT_ALL_KEYS_AS_ESCAPE_CODES`) is intentionally excluded** so IME
  composition and dead keys continue working normally.
- **Focus-out reporting:** enables `CSI ?1004 h` (`EnableFocusChange`) so the TUI
  pauses animations and timers when unfocused, and restores `CSI ?1004 l` on exit.
- **Legacy / non-Kitty console fallback:** `TerminalGuard::enter` treats
  `Unsupported` or failed optional mode pushes (`PushKeyboardEnhancementFlags`,
  `EnableFocusChange`, `EnableBracketedPaste`) as graceful no-ops and tracks
  `keyboard_enhanced` (and each enabled flag) so teardown only emits matching
  pop/disable sequences.
- **Panic-safe teardown:** `TerminalGuard::enter` installs an idempotent,
  chain-preserving panic hook before enabling raw mode, alternate screen, SGR mouse,
  bracketed paste, focus-out, and Kitty keyboard modes. Both normal `Drop` and panics
  restore modes in reverse order before the panic message prints.

```mermaid
sequenceDiagram
    participant App as capy TUI
    participant Guard as TerminalGuard
    participant Hook as Panic Hook (Once)
    participant Term as Terminal (stdout)

    App->>Guard: enter(TerminalGuardOptions)
    Guard->>Hook: install chain-preserving hook
    Guard->>Term: enable_raw_mode + alt screen + SGR mouse + paste + ?1004h + Kitty flags
    Note over App,Term: Event loop runs (pauses animations on FocusLost)
    alt Normal exit (Drop)
        App->>Guard: drop(guard)
        Guard->>Term: pop Kitty + ?1004l + ?2004l + mouse off + leave alt + disable_raw_mode
    else Panic unwind
        App--xHook: panic!(...)
        Hook->>Term: pop Kitty + ?1004l + ?2004l + mouse off + leave alt + disable_raw_mode
        Hook->>App: invoke previous panic hook on restored terminal
    end
```
