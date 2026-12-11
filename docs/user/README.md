# `capy` user guide

`capy` is an unofficial command-line client and terminal UI for Capy AI. It runs
wherever your terminal runs and talks to the Capy public API
(`https://api.capy.ai/api/v1`).

There are four ways to use it:

| Face | What it is |
| --- | --- |
| **Commands** | One-shot, scriptable operations: list threads, send a message, tail a stream. |
| **`capy attach <THREAD_ID>`** | A live pane for one thread: Markdown transcript, subagents drawer, composer, status line. |
| **`capy tui`** | Full-screen Mission Control: Captains and crew, chat, Inbox, Overview, and Map. Bare `capy` opens it on a TTY. |
| **`capy rex`** | Optional Rex integration: a managed Lua module, floating HUD, palette actions, and safe resume rules. |

Piped output is plain and stable (TSV or JSON), so `capy` composes with `jq`,
`fzf`, and scripts. `--json` emits one JSON document (NDJSON for streams);
`--quiet` emits canonical IDs only.

## Install

- **macOS / Linux / WSL:** `curl -fsSL https://raw.githubusercontent.com/labcoder/capy-ai/main/install.sh | sh`
- **Windows (PowerShell):** `irm https://raw.githubusercontent.com/labcoder/capy-ai/main/install.ps1 | iex`
- **Homebrew (macOS and Linux):** `brew install labcoder/tap/capy-ai`
- **npm (all platforms, zero postinstall scripts):** `npm install -g @capy-ai/cli`
- **Cargo (all platforms):** `cargo install capy-ai`
- **Direct binaries:** [GitHub Releases](https://github.com/labcoder/capy-ai/releases/latest)
  (`.tar.gz`, `.zip`, `install.sh`, `install.ps1`, and `SHA256SUMS.txt`)

## First run

```sh
capy auth login     # prompted; the key is stored in config.toml, never passed as an argument
capy doctor         # check config path, auth, terminal capabilities, and Rex availability
capy                # open Mission Control on an interactive terminal
```

You can also export `CAPY_API_KEY` instead of storing a key. API keys always
start with `capy_`.

## Where to go next

- [CLI reference](cli.md) — every command group, output modes, and exit codes.
- [TUI guide](tui.md) — Mission Control, `capy attach`, keybindings, mouse, slash commands, themes, and images.
- [Rex integration](rex.md) — `capy rex install|uninstall|status`, the HUD, palette actions, and resume rules.
- [Rust API](api.md) — using the `capy-api` crate from your own Rust programs.

## Platform and terminal compatibility

| Environment / terminal | Color and layout | Keyboard and focus | Links (`o`) and inline images |
| --- | --- | --- | --- |
| **macOS** (Ghostty, Kitty, WezTerm, Alacritty, Rex, Terminal.app) | TrueColor (256-color in Terminal.app) | Kitty flags pushed where supported, graceful fallback elsewhere | `open`; Kitty Graphics on Kitty / Ghostty / Rex, half-blocks elsewhere |
| **Linux** (Ghostty, Kitty, WezTerm, Alacritty, Rex) | TrueColor via `COLORTERM` / terminal env | Kitty flags pushed where supported, graceful fallback elsewhere | `xdg-open`; Kitty Graphics on Kitty / Ghostty / Rex, half-blocks elsewhere |
| **WSL** (Windows Terminal / WSLg) | TrueColor via `WT_SESSION` / `COLORTERM` | Works in Windows Terminal ConPTY | `wslview` → `rundll32.exe` (interop) → `xdg-open` (safe for `&` queries) |
| **Windows (native)** — Windows Terminal / PowerShell | TrueColor via `WT_SESSION` / `ConEmuANSI` / `TERM_PROGRAM` | Graceful no-op when Kitty keyboard is unsupported | `rundll32.exe url.dll,FileProtocolHandler` (no `cmd.exe` shell parsing) |
| **Windows (native)** — legacy `cmd.exe` / `conhost.exe` | Ansi16 / basic console | Degrades cleanly when Kitty, focus, or paste modes return `Unsupported` | `rundll32.exe url.dll,FileProtocolHandler`; half-blocks or text fallback |
| **tmux / SSH** | Preserves detected color depth | Optional modes degrade cleanly; pass `--no-osc` if needed | Half-block image previews inside tmux (Kitty graphics disabled) |

Configuration paths resolve in this order: `CAPY_CONFIG` →
`$XDG_CONFIG_HOME/capy/config.toml` → `~/.config/capy/config.toml` on Unix/WSL,
or `%APPDATA%\capy\config.toml` on native Windows.

## Getting help

```sh
capy --help
capy <COMMAND> --help
capy <COMMAND> <SUBCOMMAND> --help
```

Questions about Capy itself belong with [Capy AI](https://capy.ai); `capy` is a
community client and is not affiliated with Capy.
