# `capy` user guide

`capy` is an unofficial command-line client for Capy AI. It runs wherever your
terminal runs and talks to the Capy public API (`https://api.capy.ai/api/v1`).

> **Status: v1 CLI, `capy attach`, and `capy rex` installer implemented.** Auth,
> configuration, diagnostics, projects, captains/crew, threads, messaging,
> attachments, subagents, live SSE tailing, `capy attach`, and `capy rex`
> (offline-verified; live Rex Mac/iOS check pending) are implemented.
> `capy tui` (v2) remains *planned*.

## Install

- **macOS / Linux / WSL:** `curl -fsSL https://raw.githubusercontent.com/labcoder/capy-ai/main/install.sh | sh`
- **Windows (PowerShell):** `irm https://raw.githubusercontent.com/labcoder/capy-ai/main/install.ps1 | iex`
- **Homebrew (macOS & Linux):** `brew install labcoder/tap/capy-ai`
- **npm (all platforms, zero postinstall scripts):** `npm install -g @capy-ai/cli`
- **Cargo (all platforms):** `cargo install capy-ai`
- **Direct binaries:** [GitHub Releases](https://github.com/labcoder/capy-ai/releases/latest) (`.tar.gz`, `.zip`, and `SHA256SUMS.txt`)

## How it works

`capy` has three faces, all optional:

| Face | What it is |
| --- | --- |
| **Commands** | One-shot, scriptable operations: list threads, send a message, tail a stream. |
| **`capy attach`** | A live pane for one thread: scrolling Markdown transcript, subagents drawer, composer, status line. |
| **`capy tui`** *(planned, v2)* | A full-screen Mission Control view of captains, crews, and your inbox. |

Plus an optional integration:

| Integration | What it is |
| --- | --- |
| **`capy rex`** | One-command install of Lua actions, HUD shortcut, and safe resume rules into Rex ([superlogical.com/rex](https://www.superlogical.com/rex)). |

Piped output is plain and stable (TSV or JSON) so `capy` composes with `jq`,
`fzf`, and scripts. `--json` emits one JSON document; `--quiet` emits canonical
IDs only.

## Command groups

See the full [CLI reference](cli.md) for flags, piping, JSON/TSV formats, and exit codes.

### Auth and configuration

```sh
capy auth login          # store an API key (never passed on the command line)
capy auth status
capy auth logout
capy config path | show | set <KEY> <VALUE>
capy doctor              # check auth, config, and terminal capabilities
```

The API key comes from `CAPY_API_KEY` or `~/.config/capy/config.toml`, written
with owner-only permissions.

### Projects, captains, crews

```sh
capy projects ls
capy captains ls --project REXC
capy captains crew ls <CAPTAIN>
```

### Threads and messages

```sh
capy threads ls --needs-you
capy threads show <THREAD_ID>
capy threads new "Title" --project REXC
capy send <THREAD_ID> "message"
capy messages <THREAD_ID>
capy tail <THREAD_ID>          # stream a thread live
capy subagents ls <THREAD_ID>
```

### `capy attach` — the live pane

```sh
capy attach <THREAD_ID> [--subagents] [--no-mouse] [--reduced-motion]
```

Opens a single-thread pane: Markdown transcript above, multiline composer below,
and subagent drawer on demand. It holds at most one thread SSE stream plus one
focused subagent stream, falling back to polling under rate limiting. See the
[live TUI guide](tui.md) for keybindings, delivery modes, and paste confirmation.

### `capy tui` — Mission Control *(planned, v2)*

```sh
capy tui [--view captains|inbox|issues|projects]
```

A full-screen view of your captains, their crews, and the asks that need you.

### `capy rex` — terminal integration

```sh
capy rex install         # managed capy.lua + init.lua setup block for Rex
capy rex uninstall
capy rex status
```

Optional (`capy` works in any terminal without it); live Rex Mac/iOS
verification is pending. See the [Rex integration guide](rex.md) for shortcuts,
`setup()` options, remote Rex Server `--print`, and `rex terminfo setup`.

## Platform & Terminal Compatibility

| Environment / Terminal | Color & Layout | Keyboard & Focus | External Links (`o`) & Inline Images |
| --- | --- | --- | --- |
| **macOS** (Ghostty, Kitty, WezTerm, Alacritty, Rex, Terminal.app) | TrueColor (256-color in Terminal.app) | Kitty flags pushed where supported; graceful fallback elsewhere | `open`; Kitty Graphics on Kitty / Ghostty / Rex, half-blocks elsewhere |
| **Linux** (Ghostty, Kitty, WezTerm, Alacritty, Rex) | TrueColor via `COLORTERM` / terminal env | Kitty flags pushed where supported; graceful fallback elsewhere | `xdg-open`; Kitty Graphics on Kitty / Ghostty / Rex, half-blocks elsewhere |
| **WSL** (Windows Terminal / WSLg) | TrueColor via `WT_SESSION` / `COLORTERM` | Works in Windows Terminal ConPTY | `wslview` → `rundll32.exe` (interop) → `xdg-open` (safe for `&` queries) |
| **Windows (native)** — Windows Terminal / PowerShell | TrueColor via `WT_SESSION` / `ConEmuANSI` / `TERM_PROGRAM` | Graceful no-op when Kitty keyboard is unsupported | `rundll32.exe url.dll,FileProtocolHandler` (no `cmd.exe` shell parsing) |
| **Windows (native)** — legacy `cmd.exe` / `conhost.exe` | Ansi16 / basic console | Degrades cleanly when Kitty/focus/paste modes return `Unsupported` | `rundll32.exe url.dll,FileProtocolHandler`; half-blocks / text fallback |
| **tmux / SSH** | Preserves detected color depth | Optional modes degrade cleanly; pass `--no-osc` if needed | Half-block image previews inside tmux (`kitty_graphics` disabled) |

Config paths resolve via `CAPY_CONFIG` → `XDG_CONFIG_HOME/capy/config.toml` → `~/.config/capy/config.toml` (Unix/WSL) or `%APPDATA%\capy\config.toml` (native Windows).

## Getting help

```sh
capy --help
capy <COMMAND> --help
```

Questions about Capy itself belong with [Capy AI](https://capy.ai); `capy` is a
community client and is not affiliated with Capy.
