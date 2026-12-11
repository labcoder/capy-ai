# TUI guide: `capy tui` and `capy attach`

`capy` ships two interactive terminal UIs that share the same focus-modal keymap,
Markdown renderer, safe paste attachments, and `1+1` SSE stream budget:

- **`capy tui`** (Mission Control) is the full-screen view: Captains and an
  expandable indented crew tree, live chat, the Captain digest inspector, a
  unified Needs-You Inbox, a snapshot Project Overview, and an interactive
  topology Map.
- **`capy attach <THREAD_ID>`** is a compact single-thread live pane designed to
  sit in a split next to your editor, or full-screen on a phone-sized terminal.

Both require an interactive TTY on stdin and stdout. Running them in a pipe, or
combining them with `--json` / `--quiet`, exits with code `2` without entering
raw mode.

## Launching Mission Control

```sh
capy                # bare capy opens capy tui on an interactive TTY
capy tui [OPTIONS]
```

| Flag | Purpose |
| --- | --- |
| `--project <CODE\|ID>` | Scope Captains, the crew tree, and the Inbox to one project |
| `--captain <ID\|NAME>` | Pre-select and expand a Captain by `jam_...` ID or unambiguous name |
| `--thread <ID>` | Pre-select and open a specific thread in live Chat |
| `--view <captains\|inbox\|overview\|map>` | Start in View 1 (`captains`, default), View 2 (`inbox`), View 3 (`overview`), or View 4 (`map`) |
| `--reduced-motion` | Disable transitions and the breathing rail (also `CAPY_REDUCED_MOTION=1`) |
| `--no-mouse` | Start with SGR mouse capture released for native text selection |
| `--images <auto\|kitty\|halfblocks\|dither\|off>` | Inline image mode (also `CAPY_IMAGES`; `--no-osc` forces `halfblocks`/`off`) |
| `--compact` | Compact spacing and full-width transcript layout (overrides `[ui] density`) |
| `--theme <auto\|capy-warm\|catppuccin\|tokyo-night\|charm-rose\|mono>` | Theme preset (overrides `[ui] theme`) |
| `--no-splash` | Skip the startup splash (also `CAPY_NO_SPLASH=1` and `[ui] splash`) |
| `--no-osc` | Suppress OSC 7501 status, OSC 7577 resume, OSC 8 links, and Kitty graphics |
| `--no-color` | Monochrome chrome (also `NO_COLOR=1` and `CLICOLOR=0`) |
| `--api-url <URL>` | Override the API base URL |
| `--timeout <SECS>` | Override the per-read HTTP socket timeout |

### View 1: Captains & Chat with the crew tree (`1`)

- **Left rail:** Captains with their avatar badge (emoji or tinted monogram from
  `avatar.background`), live status dot, crew count `(N)`, and a
  non-double-counted attention badge `!K`. Expand a Captain into an indented
  crew tree (`▾`/`▸`, `├─`, `└─`) populated from `GET /threads`
  (`captain.jamId`) and a lazy `GET /captains/{id}/crew` on expand. A
  **Standalone Threads** group holds threads without a Captain.
- **Right pane:** live single-thread chat reusing `capy attach`'s Markdown
  transcript, a calm `<= 8 fps` breathing streaming rail (`▍` → `│`),
  collapsible tool-call pills (`t`), a subagents drawer (`s`), a multiline
  composer, a delivery-mode pill (`Alt+D` / `F2`), a model picker
  (`Alt+M` / `F3`), and explicit attach-chip upload confirmation.
- **Captain digest inspector (`d`):** a scrollable Markdown drawer with the
  Captain's avatar badge (and lazy `avatar.image` preview when the terminal
  supports it) plus `NOTES.md` / `DIGEST.md` from `GET /captains/{id}/digest`,
  faded in with a `150ms` ease-out that respects `--reduced-motion` and
  terminal focus-out.
- **Bounded freshness:** Captain and thread lists refresh every 30s while the
  terminal is focused (and on demand with `r`), showing `refreshed Xs ago` in the
  top bar. Switching threads is instant and immediately cancels the previous
  thread's SSE stream.

### View 2: Needs-You Inbox (`2`)

- A unified, client-filtered queue across visible Captains, crew, and
  standalone threads where `needsYou == true`, with Captain attribution, the
  exact ask kind, and sanitized ask text.
- Handles every `ThreadAsk.kind` (`conversation`, `environment`, `mcp`,
  `credits`, `desktop`, `feedback`, `terminal`, and forward-compatible unknown
  kinds), tolerating nullable `text` and `causeKey`.
- **`conversation` asks:** press `i` to reply inline. After sending, the item
  shows **`Reply sent - refreshing…`** until a thread refetch confirms
  `needsYou == false`.
- **Other gates:** the exact gate badge and sanitized text, with a clickable
  OSC 8 `Open in capy.ai [o]` link and an `o` browser fallback.
- `Enter` on any item jumps to View 1 live Chat for that thread.

### View 3: Snapshot Project Overview (`3`)

- **Active Projects table:** accessible projects with deterministic-hue
  `[CODE]` pills, `NAME`, total snapshot threads, working threads, and attention
  counts derived from `GET /projects` and the deduplicated thread tree.
- **Open Issues by State:** open issues (`GET /issues?status=open`) grouped
  under organization workflow states (`GET /issue-states`), preserving workflow
  order with `j`/`k`/`PgUp`/`PgDn`/`Home`/`G` navigation.
- **Usage Balance summary:** the organization's spendable USD credit balance
  (`GET /usage/balance`), showing `unavailable (403)` when the key lacks
  org-wide billing permission without failing the view.
- **Lazy and storm-free:** Overview endpoints fetch only on first entry (or
  `--view overview`) and explicit `r` refresh, never on background timers.

### View 4: Interactive Topology Map (`4`)

- **Project → Captain → Crew flowchart (`>= 80` columns):** rounded box cards
  with deterministic project hues, Captain `avatar.background` tinting, live
  status dots, crew counts, non-double-counted `!K` attention badges,
  credit/model pills, and orthogonal Unicode edge connectors (`───┬──▶`,
  `├──▶`, `└──▶`) on a transparent canvas.
- **Narrow fallback (`< 80` columns):** collapses into a vertical indented
  `Project → Captain → Crew` flow tree.
- **Keyboard and mouse:** move between columns with `h`/`l` (or `←`/`→`), move
  within a column with `j`/`k` (or `↑`/`↓` / wheel), inspect a Captain's digest
  with `d`, click a card to focus it, and press `Enter` (or click an
  already-selected Captain/Crew card) to jump into View 1 live Chat.
- **Live and lazy:** backed by snapshot data, loading projects
  (`GET /projects`) and the focused Captain's crew
  (`GET /captains/{id}/crew`) on demand.

### Terminal protocols in `capy tui`

- **OSC 7501 (root-only):** one root status summary across unique visible
  threads (needs-you / working / failed / idle) without publishing child thread
  IDs, so concurrent `capy attach` panes never collide.
- **OSC 7577 (resume):** a safe, read-only resume command (`capy tui`, plus
  `--project <P>` when scoped) signed with `SHA-256(body + ":" + $OSC7577_TOKEN)`;
  both protocols are cleared on intentional exit.

## Launching `capy attach`

```sh
capy attach <THREAD_ID> [--subagents] [--compact] [--theme <PRESET>] \
  [--images <auto|kitty|halfblocks|dither|off>] [--reduced-motion] [--no-mouse] \
  [--no-osc] [--no-color]
```

A focused single-thread pane with full OSC 7501 root plus bounded child
subagent reporting (up to 32 records) and read-only OSC 7577 resume.
`--subagents` starts with the drawer expanded.

## Focus model and keybindings

Keys are routed strictly by active focus: `Sidebar`, `Transcript`, `Composer`,
`Subagents`, `Digest`, or `Modal`. While the **Composer** is focused,
printable keys (`1`, `2`, `3`, `4`, `d`, `s`, `r`, `j`, `k`, `q`, `b`, `o`, `Tab`)
and the Emacs chords `Ctrl+D`, `Ctrl+K`, `Ctrl+A`, `Ctrl+E` stay literal inside
the editor.

### Navigation (Sidebar, Transcript, Subagents, Digest)

| Key | Action |
| --- | --- |
| `1` / `2` / `3` / `4` | Switch views: Captains & Chat, Inbox, Overview, Map (`capy tui`) |
| `j` / `k` / `↑` / `↓` | Move the cursor, or scroll the transcript/digest |
| `Space` / `←` / `→` | Expand or collapse a Captain subtree or the Standalone group (`capy tui`) |
| `Enter` | Open the highlighted thread in Chat, or focus the selected subagent |
| `b` / `Esc` | Back from Chat to the tree, or close a drawer or modal |
| `i` / `Tab` | Focus the composer (View 1 Chat, or a `conversation` ask in the Inbox) |
| `d` | Toggle the Captain digest inspector (`capy tui`) |
| `s` | Toggle the subagents drawer |
| `t` | Expand or collapse committed tool-call details |
| `g` | Cycle inline image mode (`auto` → `halfblocks` → `off`) |
| `PgUp` / `PgDn` / `Home` / `G` | Page scroll / jump to top / follow the bottom |
| `o` | Open the selected thread (`https://capy.ai/thread/<id>`) in the browser |
| `r` | Refresh the snapshot, active thread, subagents, and open digest |
| `Ctrl+P` / `:` | Open the Command Palette |
| `?` | Toggle the keybinding help overlay |
| `Alt+X` | Toggle SGR mouse capture for native text copy |
| `q` / `Ctrl+C` | Exit cleanly (clears OSC 7501 and OSC 7577) |

### Composer

| Key | Fallback | Action |
| --- | --- | --- |
| `Enter` | `Enter` | Send the message, or confirm a pending paste chip |
| `Ctrl+J` | `\` + `Enter`, `Shift+Enter`, `Alt+Enter` | Insert a newline (a trailing `\` is stripped) |
| `Alt+D` | `F2` | Cycle delivery mode: `steer` → `interrupt` → `queue` |
| `/` | `/` | Open the inline slash-command typeahead |
| `Alt+M` | `F3` | Open the live model picker |
| `Alt+X` | `--no-mouse` | Toggle mouse capture |
| `Esc` | `Esc` | Dismiss the slash popup or attach chip, or leave the composer |

### Map view (`capy tui`, View 4)

| Key | Action |
| --- | --- |
| `h` / `l` or `←` / `→` | Move between Project, Captain, and Crew columns |
| `j` / `k` or `↑` / `↓` | Move within the focused column |
| `Tab` | Move right |
| `d` | Inspect the focused Captain's digest |
| `Enter` | Open the selected Captain or crew thread in Chat |

### Command Palette and model picker

- `Ctrl+P` or `:` opens the Command Palette in either UI: a fuzzy-filtered list
  of every action (switch view, focus composer, toggle digest/subagents/tool
  calls, cycle delivery, switch model, cycle theme, bring up the splash, toggle
  density or image mode, toggle mouse capture, open the thread in capy.ai,
  refresh, interrupt, show help, quit). `↑`/`↓` move, `Enter` runs, `Esc`
  closes.
- `Alt+M`, `F3`, or `/model [query]` opens the Model Picker. It fetches
  `GET /models` on startup (falling back to built-in defaults when offline),
  fuzzy-filters across model ID and display name, marks the active model (`●`)
  and default, shows billing route badges (`[Claude Sub]`, `[Codex plan]`,
  `[Capy API]`, …), and lets you select an unlisted custom model ID.

## Slash commands

When the chat composer is focused and its single-line input starts with `/`, a
floating typeahead appears above the composer (hiding any overlapping image
previews behind it).

- `↑` / `↓` (or `Ctrl+P` / `Ctrl+N`) move the highlight; `Tab` completes the
  command (adding a trailing space when it takes arguments); `Enter` executes
  and clears the composer; `Esc` dismisses the popup while staying in the
  composer (press `Esc` then `Enter` to send an unknown `/foo` literally, or
  start with `//`).

| Command | Action |
| --- | --- |
| `/model [query]` | Open the model picker, pre-filtered |
| `/theme [preset]` | Cycle or set the color theme |
| `/splash [on\|off]` | Open the screensaver, or enable/disable the startup splash |
| `/compact` | Toggle `comfortable` / `compact` density |
| `/density [comfortable\|compact]` | Set or toggle density |
| `/images [mode]` | Cycle or set inline image mode |
| `/delivery [mode]` | Cycle or set delivery mode |
| `/subagents` | Toggle the subagents drawer |
| `/tools` | Toggle expanded tool-call details |
| `/digest` | Toggle the Captain digest inspector (`capy tui`) |
| `/captains`, `/inbox`, `/overview`, `/map` | Switch Mission Control views (`capy tui`) |
| `/refresh` | Refresh the thread or snapshot |
| `/interrupt` | Interrupt the active run |
| `/open` | Open the thread URL in the browser |
| `/mouse` | Toggle mouse capture |
| `/help` | Show keyboard and slash-command help |
| `/quit` (alias `/exit`) | Exit cleanly |

## Mouse

Unless `--no-mouse` (or `Alt+X`) releases capture:

- **`capy tui`:** click the top view tabs (`[1]`–`[4]`) to switch views; click
  Project/Captain/Crew cards in Map to focus or open Chat; click a sidebar
  Captain or thread row to open it (click a `▸`/`▾` glyph or an already-selected
  Captain to toggle expansion); click the lower-left Capy mascot (when space
  allows) to open `https://capy.ai/threads`; click Inbox rows, the inline reply
  box, transcript, composer, subagents drawer, or any open modal row. On
  launch, only the Captain with the most recent `last_activity_at` expands
  automatically; refreshes preserve manual toggles.
- **Transcript (both UIs):** click `⧉ Copy` in a fenced code card header to copy
  the raw block via OSC 52 plus the OS clipboard, click Markdown links to open
  them, click tool pills (`▸`/`▾`) to toggle details, or drag to copy text.
- **Wheel:** scrolls whichever pane the cursor hovers over (sidebar tree, digest,
  Inbox list, subagents drawer, open modal, Overview, Map, or transcript).

## Themes, avatars, and the splash

- **Theme presets** (`--theme`, `/theme`, `capy config set ui.theme`): `auto`
  (default), `capy-warm`, `catppuccin`, `tokyo-night`, `charm-rose`, `mono`. All
  keep the terminal background transparent (`Color::Reset`) so a terminal
  wallpaper or glass effect shows through.
- **Captain accent:** a Captain's hex `avatar.background` softly tints its
  header badge and active indicator (disabled under `mono` or `--no-color`).
- **Bayer-Braille splash and screensaver:** `capy tui` shows a brief (~800ms,
  any key dismisses) dithered welcome splash on TTY startup. `/splash` or the
  Command Palette opens an indefinite screensaver with the Braille Capy logo and
  drifting colors over a stationary 8x8 Bayer fabric, until any key or click
  (pausing on focus-out, frozen under `--reduced-motion`, colorless under
  `mono`). Empty states keep a calmer single-ink `<= 8 fps` breathing fabric.

## Images and density

- **Image modes:** `auto` picks Kitty graphics when the terminal supports it and
  the viewport is at least 60 columns (half-blocks otherwise), `kitty` and
  `halfblocks` force a protocol, `dither` renders Braille/Bayer previews, and
  `off` disables previews. `--no-osc` always suppresses Kitty escapes.
- **Density:** `comfortable` (default) uses roomy spacing; `compact` tightens
  rows and uses a full-width transcript. Set it with `--compact`, `/density`,
  `/compact`, or `capy config set ui.density`.

## Narrow terminals

Mission Control switches to a single-column layout below 80 columns
(`NARROW_BREAKPOINT`): View 1 alternates between the list and chat panes
(`Enter`/`l` opens Chat, `b`/`h`/`Esc` returns), the Inbox stacks its list and
detail panes, the Overview stacks its sections, and the Map becomes a vertical
indented tree. `capy attach` is already a single-column pane, so it simply
uses the full width for the transcript and composer.

## Terminal support

`capy` degrades gracefully: Kitty keyboard flags, focus reporting, bracketed
paste, and graphics are pushed only when the terminal accepts them, and are
always restored on exit or panic. See [Terminal protocols](../dev/protocols.md)
for the wire formats and the platform matrix in the
[user guide](README.md#platform-and-terminal-compatibility).
