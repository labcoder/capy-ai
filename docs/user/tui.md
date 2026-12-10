# `capy attach` live TUI guide

`capy attach <THREAD_ID>` opens a single-thread live terminal workspace designed
to sit cleanly in a split next to your editor (or full-screen on Rex iOS).

## Launch

```sh
capy attach <THREAD_ID> [OPTIONS]
```

| Flag | Purpose |
| --- | --- |
| `--subagents` | Start with the subagents drawer expanded |
| `--reduced-motion` | Disable `tachyonfx` transitions and the breathing streaming rail (also honors `CAPY_REDUCED_MOTION=1`) |
| `--no-mouse` | Start with SGR mouse capture released for native terminal text selection |
| `--no-osc` | Suppress OSC 7501 status, OSC 7577 resume, and OSC 8 hyperlinks |
| `--no-color` | Monochrome chrome (also honors `NO_COLOR=1` and `CLICOLOR=0`) |

`capy attach` requires an interactive TTY on both stdin and stdout. Running it in
a pipe or combining it with `--json` / `--quiet` exits cleanly with code `2`
without entering raw mode.

## Focus-modal keybindings

Keys are routed strictly by the active focus pane (`Transcript`, `Composer`,
`Subagents`, or `Modal`). While the **Composer** is focused, printable keys
(`j`, `k`, `q`, `1-5`, `Tab`) and Emacs editing chords (`Ctrl+D`, `Ctrl+K`,
`Ctrl+A`, `Ctrl+E`) stay literal inside the editor.

### Navigation (`Transcript` / `Subagents`)

| Key | Action |
| --- | --- |
| `i` / `Tab` | Focus Composer |
| `j` / `k` / `↑` / `↓` | Scroll transcript (disables auto-follow and shows `[↓ Follow]`) |
| `PgUp` / `PgDn` / `Space` | Page scroll |
| `g` / `Home` | Jump to top |
| `G` / `End` | Jump to bottom and re-enable auto-follow |
| `s` | Toggle Subagents drawer |
| `t` | Expand or collapse committed tool-call details |
| `o` | Open the thread URL (`https://capy.ai/thread/<id>`) in your browser |
| `r` | Refresh thread metadata and subagents |
| `Ctrl+P` / `:` | Open Command Palette |
| `?` | Toggle keybindings help overlay |
| `Alt+X` | Toggle SGR mouse capture for native text copy |
| `q` / `Ctrl+C` | Exit cleanly (clears OSC 7501 and OSC 7577) |

Inside the **Subagents** drawer, use `j` / `k` (or `↑` / `↓`) and press `Enter`
to focus the root thread or a single subagent's live stream. Press `Esc` in the
transcript to return to the root thread.

### Composer (`Composer` focus)

| Key | Fallback | Action |
| --- | --- | --- |
| `Enter` | `Enter` | Send message (or confirm a pending paste attachment chip) |
| `Shift+Enter` | `Alt+Enter` / `Ctrl+J` | Insert newline |
| `Alt+D` | `F2` | Cycle delivery mode (`steer` → `interrupt` → `queue`) |
| `Alt+M` | `F3` | Open Model Picker (filter known models or type a custom model ID) |
| `Alt+X` | `--no-mouse` | Toggle mouse capture |
| `Esc` | `Esc` | Cancel pending attachment chip (pasting raw path text), or return to Transcript |

## Delivery modes

Messages sent from the composer always send an explicit `delivery` field and an
idempotent `clientKey`:

- **`steer`** *(default)* — guides the active run without aborting in-flight tool work.
- **`interrupt`** — interrupts the current turn and starts immediately on your message.
- **`queue`** — queues the message to run after the current turn settles.

Cycle modes at any time with `Alt+D` or `F2`. The active mode is shown in the
composer border (`[steer]`, `[interrupt]`, `[queue]`).

## Safe paste attachments

Pasting or dragging a local file path into `capy attach` **never uploads
silently**:

1. Bracketed paste detects an existing regular file path (handling quoted or
   shell-escaped spaces) and adds an unconfirmed chip above the composer:
   `📎 screenshot.png (42 KB) [Enter confirm · Esc paste text]`.
2. Press `Enter` to confirm and upload via `POST /files` + presigned `PUT`, or
   press `Esc` to cancel the chip and insert the raw path as literal text.
3. Once uploaded (`✓ 📎 screenshot.png`), press `Enter` to send your message
   with the attachment.

## Honest ask banners

When a thread reports `needsYou: true`:

- **`conversation` asks** let you reply directly from the composer. After
  sending, the banner displays `Reply sent — refreshing…` until a thread refetch
  confirms `needsYou == false`.
- **Non-conversation gates** (`environment`, `mcp`, `credits`, `desktop`,
  `feedback`, `terminal`, and future unknown kinds) display the sanitized gate
  badge and text alongside a clickable OSC 8 link and `o` shortcut to open the
  thread in `capy.ai`.

## Narrow viewports (Rex iOS)

Below 80 columns, `capy attach` automatically adapts:

- The header keeps the status dot, title, credits (`X.XX credits`), subagent
  count, and active badges while trimming secondary chrome.
- The subagents drawer stacks vertically above the transcript instead of
  splitting horizontally, keeping Markdown lines readable.
- All motion timers pause automatically when the terminal loses focus
  (`CSI ?1004`), idling at **0 FPS** to save battery.
