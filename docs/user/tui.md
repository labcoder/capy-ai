# `capy` TUI guide (`capy tui` & `capy attach`)

`capy` ships two full-featured interactive terminal UIs that share the same
monochrome craftsmanship, focus-modal keymap, safe paste attachments, and `1+1`
SSE stream budget:

- **`capy tui`** — full-screen Mission Control: Captains & expandable indented
  crew tree, live chat, Captain Digest inspector (`NOTES.md` / `DIGEST.md`),
  unified Needs-You Inbox, Snapshot Project Overview, and interactive Topology Map.
- **`capy attach <THREAD_ID>`** — compact single-thread live pane designed to
  sit in a split next to your editor (or full-screen on Rex iOS).

Both commands require an interactive TTY on stdin and stdout. Running them in a
pipe or combining them with `--json` / `--quiet` exits cleanly with code `2`
without entering raw mode.

---

## Launch: `capy` / `capy tui` (Mission Control)

```sh
capy                # launches `capy tui` on an interactive TTY (prints help in pipes / --json)
capy tui [OPTIONS]
```

| Flag | Purpose |
| --- | --- |
| `--project <CODE|ID>` | Scope Captains, crew tree, and Inbox to one project |
| `--captain <ID|NAME>` | Pre-select and expand a Captain by `jam_...` ID or unambiguous name |
| `--thread <ID>` | Pre-select and open a specific thread in live Chat |
| `--view <captains|inbox|overview|map>` | Start in View 1 (`captains`, default), View 2 (`inbox`), View 3 (`overview`), or View 4 (`map`) |
| `--reduced-motion` | Disable `tachyonfx` transitions and breathing rail (also honors `CAPY_REDUCED_MOTION=1`) |
| `--no-mouse` | Release SGR mouse capture on startup for native text selection |
| `--images <auto|kitty|halfblocks|dither|off>` | Inline image preview mode (also honors `CAPY_IMAGES`; `--no-osc` forces `halfblocks`/`off`) |
| `--compact` | Use compact spacing and full-width transcript layout (overrides `[ui] density`) |
| `--theme <auto|capy-warm|catppuccin|tokyo-night|charm-rose|mono>` | Color theme preset (overrides `[ui] theme`, keeps terminal backgrounds transparent) |
| `--no-splash` | Skip the startup Capy 8x8 Bayer Braille welcome splash (also honors `CAPY_NO_SPLASH=1` and `[ui] splash`) |
| `--no-osc` | Suppress OSC 7501 status, OSC 7577 resume, OSC 8 hyperlinks, and Kitty graphics |
| `--no-color` | Monochrome chrome (also honors `NO_COLOR=1` and `CLICOLOR=0`) |
| `--api-url <URL>` | Override API base URL (takes precedence over `CAPY_API_BASE_URL` and config) |
| `--timeout <SECS>` | Override per-read HTTP socket timeout (`>= 1` second) |

### View 1 — Captains & Chat + Indented Crew Tree (`1`)

- **Left rail:** lists Captains with their colored avatar badge (emoji or
  tinted `[X]` monogram from `avatar.background`), live status dot, crew
  count `(N)`, and non-double-counted attention badge `!K`, expandable into an
  indented crew tree
  (`▾`/`▸`, `├─`, `└─`) populated from `GET /threads` (`captain.jamId`) and lazy
  `GET /captains/{id}/crew` on expand, plus an expandable **Standalone Threads**
  group for threads without a Captain.
- **Right pane:** live single-thread chat reusing `capy attach`'s Markdown
  transcript, calm `<= 8 fps` breathing streaming rail (`▍` → `│`), collapsible
  tool-call pills (`t`), subagents drawer (`s`), multiline composer, delivery
  mode pill (`Alt+D` / `F2`), model picker (`Alt+M` / `F3`), and explicit
  attach-chip upload confirmation.
- **Captain Digest Inspector (`d`):** toggles a scrollable Markdown drawer
  rendering the selected Captain's avatar badge (and lazy `avatar.image`
  preview via Kitty / half-blocks / Bayer-dithered Braille when available) and
  `NOTES.md` / `DIGEST.md` via `GET /captains/{id}/digest` with a calm
  `150ms` `tachyonfx` ease-out fade
  (respecting `--reduced-motion` and terminal focus-out).
- **Bounded snapshot freshness:** Captain and thread lists refresh every 30s
  while the terminal is focused (and on demand with `r`), displaying
  `refreshed Xs ago` in the top bar. Switching threads is instant (`0ms`) and
  immediately cancels the previous thread's SSE stream.

### View 2 — Needs-You Inbox (`2`)

- Unified client-filtered queue across visible Captains, crew, and standalone
  threads where `needsYou == true`, showing Captain attribution, exact ask kind,
  and sanitized ask text.
- Handles every `ThreadAsk.kind` (`conversation`, `environment`, `mcp`,
  `credits`, `desktop`, `feedback`, `terminal`, and forward-compatible unknown
  kinds), tolerating nullable `text` and `causeKey`.
- **`conversation` asks:** press `i` to reply inline directly from the Inbox.
  After sending, the item displays **`Reply sent — refreshing…`** until a
  thread refetch confirms `needsYou == false`.
- **Non-conversation gates:** display the exact gate badge and sanitized text
  with a clickable OSC 8 `Open in capy.ai [o]` link and `o` browser fallback.
- Press `Enter` on any Inbox item to jump straight into View 1 live Chat for
  that thread.

### View 3 — Snapshot Project Overview (`3`)

- **Active Projects table:** lists accessible projects with deterministic-hue
  `[CODE]` pills, `NAME`, total snapshot threads, working threads, and
  attention count derived from `GET /projects` and the active snapshot's
  deduplicated thread tree.
- **Open Issues by State:** groups open issues (`GET /issues?status=open`)
  under organization workflow states (`GET /issue-states`), preserving workflow
  order and keeping scrollable navigation (`j`/`k`/`PgUp`/`PgDn`/`Home`/`G`).
- **Usage Balance summary:** displays the organization's spendable USD credit
  balance (`GET /usage/balance`), gracefully showing `unavailable (403)` when
  the API key lacks org-wide billing permission without failing the view.
- **Lazy & storm-free:** Overview endpoints fetch only when first entering
  View 3 (or launching with `--view overview`) and on explicit `r` refresh —
  never on background polling timers.

### View 4 — Interactive Topology Map (`4`)

- **3-column Project → Captain → Crew flowchart (`>= 80` cols):** renders
  rounded box cards with deterministic project hues, Captain `avatar.background`
  hex tinting, live status dots, crew counts, non-double-counted `!K` attention
  badges, credit/model pills, and smooth orthogonal Unicode edge connectors
  (`───┬──▶`, `├──▶`, `└──▶`) highlighting the active path on a transparent canvas.
- **Responsive narrow fallback (`< 80` cols):** collapses cleanly into a
  vertical indented `Project → Captain → Crew` flow tree down to `40x14`.
- **Keyboard & mouse:** navigate columns with `h`/`l` (or `←`/`→`), move
  nodes with `j`/`k` (or `↑`/`↓` / mouse wheel per column), inspect a
  Captain's Digest with `d`, click any card to focus it, or press `Enter`
  (or click an already-selected Captain/Crew card) to jump straight into
  View 1 live Chat.
- **Live & lazy:** strictly backed by live snapshot data, lazily loading
  projects (`GET /projects`) and focused Captain crew (`GET /captains/{id}/crew`)
  without background polling storms.

### Terminal protocols in `capy tui`

- **OSC 7501 (root-only):** emits a single root status summary across unique
  visible threads (total needs-you / working / failed / idle) without publishing
  child thread IDs, so concurrent `capy attach` panes never collide.
- **OSC 7577 (resume):** registers a safe, read-only resume command (`capy tui`
  plus `--project <P>` when scoped) signed with `SHA-256(body + ":" + $OSC7577_TOKEN)`
  and clears both OSC 7501 and OSC 7577 on intentional exit.

---

## Launch: `capy attach <THREAD_ID>`

```sh
capy attach <THREAD_ID> [--subagents] [--compact] [--theme <PRESET>] [--images <auto|kitty|halfblocks|dither|off>] [--reduced-motion] [--no-mouse] [--no-osc] [--no-color]
```

Opens a focused single-thread pane with full OSC 7501 root + bounded child
subagent reporting (up to 32 records) and read-only OSC 7577 resume.

---

## Focus-modal keybindings

Keys are routed strictly by active focus (`Sidebar`, `Transcript`, `Composer`,
`Subagents`, `Digest`, or `Modal`). While the **Composer** is focused (in chat
or Inbox inline reply), printable keys (`1`, `2`, `3`, `4`, `d`, `s`, `r`, `j`, `k`, `q`,
`b`, `o`, `Tab`) and Emacs editing chords (`Ctrl+D`, `Ctrl+K`, `Ctrl+A`,
`Ctrl+E`) stay literal inside the editor.

### Navigation (`Sidebar` / `Transcript` / `Subagents` / `Digest`)

| Key | Action |
| --- | --- |
| `1` / `2` / `3` / `4` | Switch between Captains & Chat (`1`), Needs-You Inbox (`2`), Project Overview (`3`), and Topology Map (`4`) (`capy tui`) |
| `j` / `k` / `↑` / `↓` | Move cursor in tree/inbox/subagents or scroll transcript/digest |
| `Space` / `←` / `→` | Expand or collapse Captain crew subtree or Standalone group (`capy tui`) |
| `Enter` | Open highlighted thread in live Chat (or focus selected subagent) |
| `b` / `Esc` | Return from Chat to Tree/List (`capy tui`), or close drawer/modal |
| `i` / `Tab` | Focus Composer (in View 1 Chat or View 2 `conversation` Inbox reply) |
| `d` | Toggle Captain Digest inspector drawer (`capy tui`) |
| `s` | Toggle Subagents drawer |
| `t` | Expand or collapse committed tool-call details |
| `g` | Cycle inline image preview mode (`auto` → `halfblocks` → `off`) |
| `PgUp` / `PgDn` / `Home` / `G` | Page scroll / jump top / follow bottom |
| `o` | Open the selected thread (`https://capy.ai/thread/<id>`) in your browser |
| `r` | Refresh snapshot, active thread, subagents, and open digest |
| `Ctrl+P` / `:` | Open Command Palette |
| `?` | Toggle keybindings help overlay |
| `Alt+X` | Toggle SGR mouse capture for native text copy |
| `q` / `Ctrl+C` | Exit cleanly (clears OSC 7501 and OSC 7577) |

### Composer (`Composer` focus)

| Key | Fallback | Action |
| --- | --- | --- |
| `Enter` | `Enter` | Send message (or confirm a pending paste attachment chip) |
| `Ctrl+J` | `\ + Enter` / `Shift+Enter` / `Alt+Enter` | Insert newline (trailing `\` + `Enter` strips `\` and adds a newline in any terminal) |
| `Alt+D` | `F2` | Cycle delivery mode (`steer` → `interrupt` → `queue`) |
| `/` | `/` | Open inline slash-command typeahead popup (single-line composer) |
| `Alt+M` | `F3` | Open live Model Picker (all available models + billing & fuzzy search) |
| `Alt+X` | `--no-mouse` | Toggle mouse capture |
| `Esc` | `Esc` | Dismiss slash popup, cancel attach chip, or leave Composer |

## Live Model Picker (`GET /models`)

Both `capy tui` and `capy attach` fetch `GET /models` asynchronously on startup (falling back cleanly to built-in defaults when offline):

- Open with `Alt+M`, `F3`, or `/model [query]`.
- Fuzzy-filter across both **model ID** and **display name**, with a scrollable viewport, active-model indicator (`●`), default marker, and billing route badge (`[Claude Sub]`, `[Codex plan]`, `[Capy API]`, etc.).
- Typing an unlisted string still lets you select a custom model ID.

## Inline `/` slash commands

When the chat composer is focused and its single-line input starts with `/`, a floating typeahead popup appears directly above the composer (automatically hiding any overlapping Kitty Graphics previews behind it):

- **Navigate & complete:** `↑` / `↓` (or `Ctrl+P` / `Ctrl+N`) moves the highlight; `Tab` completes the command (adding a trailing space if it takes arguments); `Enter` executes immediately and clears the composer; `Esc` dismisses the popup while staying in the composer (press `Esc` then `Enter` to send an unknown `/foo` literally, or start with `//`).

| Command | Action |
| --- | --- |
| `/model [query]` | Open Model Picker (pre-filtered when `query` is provided) |
| `/theme [auto\|capy-warm\|catppuccin\|tokyo-night\|charm-rose\|mono]` | Cycle or set color theme preset live |
| `/splash [on\|off]` | Open the indefinite Capy screensaver (or enable/disable) |
| `/compact` | Toggle `comfortable` / `compact` UI density |
| `/density [comfortable\|compact]` | Set or toggle UI density |
| `/images [auto\|kitty\|halfblocks\|dither\|off]` | Cycle or set inline image mode |
| `/delivery [steer\|interrupt\|queue]` | Cycle or set delivery mode |
| `/subagents` | Toggle Subagents drawer |
| `/tools` | Toggle expanded tool-call details |
| `/digest` | Toggle Captain Digest inspector (`capy tui`) |
| `/captains`, `/inbox`, `/overview`, `/map` | Switch Mission Control view (`capy tui`) |
| `/refresh` | Refresh thread / snapshot |
| `/interrupt` | Interrupt active run |
| `/open` | Open thread URL in browser |
| `/mouse` | Toggle SGR mouse capture |
| `/help` | Show keyboard & slash-command help |
| `/quit` *(alias `/exit`)* | Exit cleanly |

## Mouse clicks & wheel routing

Unless `--no-mouse` (or `Alt+X`) releases SGR mouse capture for native copy:

- **`capy tui`:** click top view tabs (`[1]`, `[2]`, `[3]`, `[4]`) to switch views; click Project / Captain / Crew cards in `[4] Map` to focus or open live Chat; click any sidebar Captain or crew thread row to open it immediately (click a Captain's `▸`/`▾` glyph or an already-selected Captain to toggle expand/collapse); click the lower-left Capy mascot (shown when vertical space allows) to open `https://capy.ai/threads`; click Inbox rows, inline reply box, Transcript, Composer, Subagents, or open Modal / Slash rows directly. On launch, only the single Captain with the most recent `last_activity_at` expands automatically (every other Captain and `Standalone Threads` start collapsed, and refreshes preserve manual toggles).
- **`capy attach` & `capy tui` transcript:** single-click `⧉ Copy` in any fenced code card header to copy the exact raw code block via OSC 52 + OS clipboard, click Markdown links to open them, click tool pills (`▸`/`▾`) to toggle details, or drag to copy text.
- **Wheel scrolling:** routes to whichever pane your cursor hovers over (Sidebar tree, Digest inspector, Inbox list, Subagents drawer, open Modal/Slash popup, Overview, or Transcript).

## Themes, Captain avatars & Bayer Braille dither

- **Theme presets (`--theme` / `/theme` / `capy config set ui.theme <preset>`):**
  choose `auto` *(default)*, `capy-warm`, `catppuccin`, `tokyo-night`,
  `charm-rose`, or `mono`. All presets preserve transparent terminal
  backgrounds (`Color::Reset`) so Rex's glass/wallpaper shows through cleanly.
- **Captain accent override:** when viewing a Captain with a hex
  `avatar.background`, its header badge and active indicator softly tint with
  that Captain's color (automatically disabled under `mono` or `--no-color`).
- **8x8 Bayer Braille splash, screensaver & empty-state backdrop:** `capy tui`
  displays a brief (~800ms, instant-dismiss on any key or click) Bayer-dithered
  welcome splash on interactive TTY startup (disable via `--no-splash`,
  `CAPY_NO_SPLASH=1`, or `capy config set ui.splash false`). Triggering
  `/splash` or Command Palette (**Bring up Capy splash**) in either `capy tui`
  or `capy attach` opens **indefinite interactive screensaver mode** with the
  Braille Capy logo and drifting multi-color splashes over the stationary 8x8
  Bayer fabric until you press any key or click (pausing on focus-out and
  freezing under `--reduced-motion`, strictly colorless under `mono` or
  `--no-color`). Empty states keep a calmer single-ink `<= 8 fps` breathing
  Braille fabric behind chat and inbox.
- **Dithered image fallback (`--images dither`):** renders inline images and
  Captain avatar URLs using 5-level hue-preserving 8x8 Bayer Braille dithering
  when Kitty Graphics are unavailable or `dither` mode is chosen.

## Density & visual layout

Both `capy tui` and `capy attach` use borderless structural chrome separated by
subtle hairlines, right-aligned `You` rounded bubbles for user turns, Captain
speaker headers (`● Falcon` tinted in the Captain's hex accent, falling back to
`● Capy` on standalone threads) with quiet right-aligned model/time metadata,
left-accented (`┆`) collapsible tool-call pill clusters, and Capy-web two-zone
syntax-highlighted code cards (including `markdown`/`md` highlighting and a
clickable `⧉ Copy` header button). In `capy tui`, visible Captains lazily
render 2×1 mini avatar thumbnails in the sidebar when `avatar.image` is set.

- **`comfortable` *(default)*:** full-width responsive chat layout (subtle
  2–3 col horizontal padding with no wasted centered margins), generous
  vertical breathing room between paragraphs, wrapped bullet items, and turns,
  deduplicated consecutive Captain/Assistant speaker headers across tool-call
  runs, and a responsive sidebar width (`28`/`32`/`36` cols).
- **`compact`:** tighter 1-row spacing and full-width utilization with 1-col
  margins. Pass `--compact`, persist `[ui] density = "compact"` via
  `capy config set ui.density compact`, or switch live from the Command
  Palette (`Ctrl+P` / `:` → **Toggle density (comfortable / compact)**).

## Delivery modes

Messages sent from either TUI always include an explicit `delivery` field and an
idempotent `clientKey`:

- **`steer`** *(default)* — guides the active run without aborting in-flight tool work.
- **`interrupt`** — interrupts the current turn and starts immediately on your message.
- **`queue`** — queues the message to run after the current turn settles.

## Safe paste attachments

Pasting or dragging a local file path **never uploads silently**:

1. Bracketed paste detects an existing regular file path (handling quoted or
   shell-escaped spaces) and adds an unconfirmed chip above the composer:
   `📎 screenshot.png (42 KB) [Enter confirm · Esc paste text]`.
2. Press `Enter` to confirm and upload via `POST /files` + presigned `PUT`, or
   press `Esc` to cancel the chip and insert the raw path as literal text.
3. Once uploaded (`✓ 📎 screenshot.png`), press `Enter` to send your message
   with the attachment.

## Narrow viewports (`< 80` cols / Rex iOS)

Below 80 columns (tested down to `40x14`), both TUIs adapt automatically:

- `capy tui` collapses its 2-column split into a clean single-column view
  (Tree/List OR active Chat, switching smoothly via `Enter` → Chat and
  `Esc`/`b` → List), stacks the Inbox list above the detail/reply box, and
  stacks View 3 Overview's projects and open-issues panels into one scrollable
  column.
- `capy attach` trims secondary header metadata and stacks the subagents drawer
  above the transcript.
- Below 60 columns, inline image attachments automatically switch from Kitty
  Graphics to crisp Unicode half-blocks (or compact attachment cards under 12
  inner columns).
- Terminal focus-out (`CSI ?1004`) pauses all `tachyonfx` motion and snapshot
  refresh timers, idling at **0 FPS** to preserve battery.

## Inline image thumbnail gallery & click-to-open Lightbox

Both `capy attach` and `capy tui` recognize `image/png`, `image/jpeg`,
`image/gif`, and `image/webp` attachments (by MIME type or filename
extension) and render them as uniform compact framed thumbnail cards (`22×7`
cells: rounded hairline frame, 4-row aspect-preserving preview, and 1-line
clipped `name · size` caption) packed side-by-side into neat horizontal rows:

- **Owner alignment:** attachments on your messages align flush-right beneath
  the `You` bubble; attachments on Captain / Assistant / tool messages align
  flush-left.
- **Click-to-open Lightbox:** click any image thumbnail card in `capy attach`
  or `capy tui` to open the centered full-screen Image Lightbox (~86% of the
  viewport, hiding background Kitty previews cleanly). Flip between images
  with `←` / `→`, `h` / `l`, mouse wheel, or clicking `< Prev` / `Next >`;
  press `o` to open the thread in your browser, or `Esc`, `q`, or click
  outside the frame to close.
- **Lazy & bounded:** only visible attachments in the active thread are fetched
  via presigned URLs (without `Authorization`), capped at **10 MiB** per file,
  decoded off the UI thread, and retained in a **16-entry LRU cache** with
  process-wide unique Kitty Graphics image IDs (so chat images, sidebar
  avatars, Digest avatars, and the Lightbox never collide).
- **Protocol selection:** `--images auto` (or `CAPY_IMAGES=auto`) uses Kitty
  Graphics (`U=1` Unicode placeholders) on Kitty, Ghostty, and Rex when
  `--no-osc` is inactive and viewport width is `>= 60` columns, and falls
  back cleanly to Unicode half-blocks elsewhere without mutating tmux settings.
- **Runtime toggle:** press `g` in any Navigation focus (or run **Cycle inline
  image mode** in the Command Palette) to cycle `auto` → `halfblocks` →
  `off`.
